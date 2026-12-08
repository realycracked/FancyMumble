#!/usr/bin/env bash
# Restauration du serveur vocal (mumble-server) à partir d'une archive faite
# par sauvegarde.sh.
#
# ATTENTION : la base actuelle du serveur (comptes, salons, droits, certificat)
# est REMPLACÉE par celle de l'archive. Par sécurité, la base actuelle est
# d'abord copiée dans une archive « avant-restauration-... » rangée au même
# endroit que les sauvegardes.
#
# Usage :
#   ./restauration.sh --derniere                  restaurer la sauvegarde la plus récente
#   ./restauration.sh chemin/vers/archive.tar.gz  restaurer une archive précise
#   ./restauration.sh --simulation --derniere     montrer ce qui serait fait, sans rien toucher
#   ./restauration.sh --oui --derniere            ne pas demander de confirmation
#
# Sur une machine neuve (déménagement du serveur) : installe Docker, copie le
# dossier deploiement/ avec son fichier .env, copie l'archive, puis lance ce
# script. Le certificat du serveur revient avec la base : les clients ne
# voient aucune alerte, ils doivent seulement utiliser la nouvelle adresse.
#
# Réglage possible (variable d'environnement) :
#   DOSSIER_SAUVEGARDES   où sont les archives (défaut : ~/sauvegardes-mumble)
set -euo pipefail
umask 077

PATH="${PATH:-/usr/bin:/bin}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export PATH

ICI="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
DOSSIER_SAUVEGARDES="${DOSSIER_SAUVEGARDES:-${HOME:?la variable HOME est vide}/sauvegardes-mumble}"
SERVICE="mumble-server"
SIMULATION=0
SANS_QUESTION=0
DERNIERE=0
ARCHIVE=""
PARTIEL=""
ARRETE=0

# Copie de sécurité de la base actuelle, faite dans un conteneur jetable (le
# serveur est arrêté à ce moment-là). Rien à copier sur une machine neuve.
# (heredoc entre apostrophes : les $ sont pour le bash du conteneur, pas celui-ci)
COPIE_DE_SECURITE="$(cat <<'FIN'
set -euo pipefail
base=/data/mumble-server.sqlite
if [[ ! -f $base ]]; then exit 0; fi
copie="$(mktemp -d)"
trap "rm -rf -- \"$copie\"" EXIT
sqlite3 -cmd ".timeout 20000" "$base" ".backup $copie/mumble-server.sqlite"
tar -C "$copie" -czf - mumble-server.sqlite
FIN
)"

# Remplacement de la base : on extrait d'abord à côté, on vérifie, et
# seulement ensuite on remplace. Une archive abîmée ne détruit donc rien.
# L'image fait tourner le serveur sous l'identifiant 10000 (README de l'image).
REMPLACEMENT="$(cat <<'FIN'
set -euo pipefail
cd /data
rm -rf .restauration
mkdir .restauration
tar -xzf - -C .restauration mumble-server.sqlite
etat="$(sqlite3 .restauration/mumble-server.sqlite "PRAGMA integrity_check;")"
[[ $etat == ok ]] || { echo "la base de l'archive est abîmée : $etat" >&2; rm -rf .restauration; exit 4; }
rm -f mumble-server.sqlite-wal mumble-server.sqlite-shm mumble-server.sqlite-journal
mv -f .restauration/mumble-server.sqlite mumble-server.sqlite
rmdir .restauration
chown 10000:10000 mumble-server.sqlite
FIN
)"

dire()  { printf '%s  %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*"; }
echec() { dire "ERREUR : $*" >&2; exit 1; }

compose() { docker compose --project-directory "$ICI" -f "$ICI/docker-compose.yml" "$@"; }

lancer() {
    if (( SIMULATION )); then
        local affichage="$*"
        [[ $1 == compose ]] && affichage="docker $affichage"
        printf '   [simulation] %s\n' "$affichage"
    else
        "$@"
    fi
}

nettoyer() {
    local code=$?
    trap - EXIT
    if [[ -n $PARTIEL && -e $PARTIEL ]]; then
        rm -f -- "$PARTIEL"
    fi
    if (( code != 0 && ARRETE )); then
        dire "La restauration ne s'est PAS terminée et le serveur est arrêté. Relance-le avec « docker compose up -d »." >&2
    fi
    exit "$code"
}
trap nettoyer EXIT

for argument in "$@"; do
    case "$argument" in
        --simulation) SIMULATION=1 ;;
        --oui)        SANS_QUESTION=1 ;;
        --derniere)   DERNIERE=1 ;;
        -h|--aide|--help)
            # Affiche l'en-tête de ce fichier (les lignes de commentaire du début).
            awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "${BASH_SOURCE[0]}"
            exit 0
            ;;
        -*) echec "option inconnue : $argument (essaie --aide)" ;;
        *)
            [[ -z $ARCHIVE ]] || echec "une seule archive à la fois."
            ARCHIVE="$argument"
            ;;
    esac
done

# --- Quelle archive ? --------------------------------------------------------
if (( DERNIERE )); then
    [[ -z $ARCHIVE ]] || echec "donne soit --derniere, soit un fichier, pas les deux."
    [[ -d $DOSSIER_SAUVEGARDES ]] || echec "dossier de sauvegardes introuvable : $DOSSIER_SAUVEGARDES"
    # Les noms contiennent la date : le dernier dans l'ordre alphabétique est le plus récent.
    ARCHIVE="$(find "$DOSSIER_SAUVEGARDES" -maxdepth 1 -type f -name 'mumble-*.tar.gz' | sort | tail -n 1)"
    [[ -n $ARCHIVE ]] || echec "aucune archive mumble-*.tar.gz dans $DOSSIER_SAUVEGARDES"
fi
[[ -n $ARCHIVE ]] || echec "indique une archive, ou --derniere (essaie --aide)."
[[ -f $ARCHIVE && -r $ARCHIVE ]] || echec "archive introuvable ou illisible : $ARCHIVE"
[[ -f $ICI/docker-compose.yml ]] || echec "docker-compose.yml introuvable dans $ICI"
if (( ! SIMULATION )); then
    command -v docker >/dev/null 2>&1 || echec "la commande « docker » est introuvable."
    [[ -f $ICI/.env ]] || echec "fichier .env introuvable dans $ICI"
fi

# --- L'archive est-elle une sauvegarde de sauvegarde.sh ? --------------------
# Elle doit contenir exactement un fichier : mumble-server.sqlite. Tout le reste
# (autre fichier, chemin absolu, « .. ») est refusé.
contenu="$(tar -tzf "$ARCHIVE")" || echec "l'archive est illisible ou abîmée : $ARCHIVE"
[[ $contenu == "mumble-server.sqlite" ]] || echec "ce n'est pas une sauvegarde faite par sauvegarde.sh (contenu inattendu)."

if (( SIMULATION )); then
    dire "MODE SIMULATION : rien ne sera modifié."
fi
dire "Archive choisie : $ARCHIVE"

# --- Confirmation ------------------------------------------------------------
if (( ! SIMULATION && ! SANS_QUESTION )); then
    printf '\nLa base actuelle du serveur va être REMPLACÉE par cette archive.\n'
    printf 'Tape OUI (en majuscules) pour continuer : '
    reponse=""
    read -r reponse || true
    [[ $reponse == "OUI" ]] || echec "restauration annulée (rien n'a été modifié)."
fi

# --- 1. Noter ce qui tourne, puis tout arrêter -------------------------------
SERVICES_EN_MARCHE=""
if (( ! SIMULATION )); then
    SERVICES_EN_MARCHE="$(compose ps --status running --services || true)"
fi
dire "Arrêt des conteneurs..."
(( SIMULATION )) || ARRETE=1
lancer compose stop

# --- 2. Copie de sécurité de la base actuelle --------------------------------
SECOURS="$DOSSIER_SAUVEGARDES/avant-restauration-$(date '+%Y-%m-%d_%H%M%S').tar.gz"
lancer mkdir -p -- "$DOSSIER_SAUVEGARDES"
if (( SIMULATION )); then
    printf '   [simulation] docker compose run --rm -T --no-deps --entrypoint bash %s -c "...copie .backup de la base actuelle..."  >  %s\n' \
        "$SERVICE" "$SECOURS"
else
    PARTIEL="$SECOURS.partiel"
    compose run --rm -T --no-deps --entrypoint bash "$SERVICE" -c "$COPIE_DE_SECURITE" < /dev/null > "$PARTIEL"
    if [[ -s $PARTIEL ]]; then
        tar -tzf "$PARTIEL" > /dev/null || echec "la copie de sécurité est illisible : restauration abandonnée, rien n'a été remplacé."
        mv -- "$PARTIEL" "$SECOURS"
        dire "Copie de sécurité de la base actuelle : $SECOURS"
    else
        rm -f -- "$PARTIEL"
        SECOURS=""
        dire "Pas de base actuelle (machine neuve) : pas de copie de sécurité."
    fi
    PARTIEL=""
fi

# --- 3. Remplacer la base -----------------------------------------------------
dire "Remplacement de la base..."
if (( SIMULATION )); then
    printf '   [simulation] docker compose run --rm -T --no-deps --entrypoint bash %s -c "...extraction, vérification, remplacement..."  <  %s\n' \
        "$SERVICE" "$ARCHIVE"
else
    compose run --rm -T --no-deps --entrypoint bash "$SERVICE" -c "$REMPLACEMENT" < "$ARCHIVE"
fi

# --- 4. Relancer --------------------------------------------------------------
dire "Redémarrage..."
if [[ -n $SERVICES_EN_MARCHE ]]; then
    # On relance exactement ce qui tournait avant.
    # shellcheck disable=SC2086  # un nom de service par mot, c'est voulu
    lancer compose start $SERVICES_EN_MARCHE
else
    # Rien ne tournait (machine neuve, par exemple) : on démarre le serveur vocal.
    lancer compose up -d "$SERVICE"
    dire "Pour lancer aussi le pont Discord : docker compose up -d"
fi
ARRETE=0

dire "Restauration terminée. Vérifie avec : docker compose ps   puis connecte-toi avec ton client."
if [[ -n $SECOURS ]]; then
    dire "Si quelque chose ne va pas, l'ancienne base est dans : $SECOURS"
fi
