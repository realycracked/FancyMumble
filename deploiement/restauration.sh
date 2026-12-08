#!/usr/bin/env bash
# Restauration du serveur vocal Starling à partir d'une archive de sauvegarde.
#
# ATTENTION : les données actuelles du serveur sont REMPLACÉES par celles de
# l'archive. Par sécurité, l'état actuel est d'abord copié dans une archive
# « avant-restauration-... » rangée au même endroit que les sauvegardes.
#
# Usage :
#   ./restauration.sh --derniere                  restaurer la sauvegarde la plus récente
#   ./restauration.sh chemin/vers/archive.tar.gz  restaurer une archive précise
#   ./restauration.sh --simulation --derniere     montrer ce qui serait fait, sans rien toucher
#   ./restauration.sh --oui --derniere            ne pas demander de confirmation
#
# Sur une machine neuve (déménagement du serveur) : installe Docker, copie le
# dossier deploiement/ avec son fichier .env, copie l'archive, puis lance ce
# script. Le certificat du serveur revient avec l'archive : les clients ne
# voient aucune alerte, ils doivent seulement utiliser la nouvelle adresse.
#
# Réglage possible (variable d'environnement) :
#   DOSSIER_SAUVEGARDES   où sont les archives (défaut : ~/sauvegardes-starling)
set -euo pipefail
umask 077

PATH="${PATH:-/usr/bin:/bin}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export PATH

ICI="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
DOSSIER_SAUVEGARDES="${DOSSIER_SAUVEGARDES:-${HOME:?la variable HOME est vide}/sauvegardes-starling}"
SERVICE="starling"
DONNEES="/var/lib/starling"
SIMULATION=0
SANS_QUESTION=0
DERNIERE=0
ARCHIVE=""
PARTIEL=""
ARRETE=0

dire()  { printf '%s  %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*"; }
echec() { dire "ERREUR : $*" >&2; exit 1; }

compose() { docker compose --project-directory "$ICI" -f "$ICI/docker-compose.yml" "$@"; }

lancer() {
    if (( SIMULATION )); then
        local affichage="$*"
        # « compose » est notre raccourci pour « docker compose » sur ce dossier.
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
        dire "La restauration ne s'est PAS terminée. Le serveur est peut-être arrêté : vérifie avec « docker compose ps »." >&2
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
    ARCHIVE="$(find "$DOSSIER_SAUVEGARDES" -maxdepth 1 -type f -name 'starling-*.tar.gz' | sort | tail -n 1)"
    [[ -n $ARCHIVE ]] || echec "aucune archive starling-*.tar.gz dans $DOSSIER_SAUVEGARDES"
fi
[[ -n $ARCHIVE ]] || echec "indique une archive, ou --derniere (essaie --aide)."
[[ -f $ARCHIVE && -r $ARCHIVE ]] || echec "archive introuvable ou illisible : $ARCHIVE"
[[ -f $ICI/docker-compose.yml ]] || echec "docker-compose.yml introuvable dans $ICI"
if (( ! SIMULATION )); then
    command -v docker >/dev/null 2>&1 || echec "la commande « docker » est introuvable."
    [[ -f $ICI/.env ]] || echec "fichier .env introuvable dans $ICI"
fi

# --- L'archive est-elle saine ? ----------------------------------------------
contenu="$(tar -tzf "$ARCHIVE")" || echec "l'archive est illisible ou abîmée : $ARCHIVE"
# Une archive faite par sauvegarde.sh ne contient que des chemins « ./... ».
# On refuse tout le reste (chemin absolu, retour en arrière avec « .. »).
if grep -qv -- '^\./' <<< "$contenu" || grep -q -- '\(^\|/\)\.\.\(/\|$\)' <<< "$contenu"; then
    echec "l'archive contient des chemins inattendus : ce n'est pas une sauvegarde faite par sauvegarde.sh."
fi
grep -qx -- './cert.pem' <<< "$contenu" || echec "cert.pem (certificat du serveur) manque dans l'archive."
grep -qx -- './key.pem'  <<< "$contenu" || echec "key.pem (clé du serveur) manque dans l'archive."
grep -q  -- '^\./[^/]*\.db$' <<< "$contenu" || echec "aucune base de données (.db) dans l'archive."

if (( SIMULATION )); then
    dire "MODE SIMULATION : rien ne sera modifié."
fi
dire "Archive choisie : $ARCHIVE"
dire "Elle contient $(grep -c -- '^\./[^/]*\.db$' <<< "$contenu") base(s) de données, le certificat et la clé du serveur."

# --- Confirmation ------------------------------------------------------------
if (( ! SIMULATION && ! SANS_QUESTION )); then
    printf '\nLes données actuelles du serveur vont être REMPLACÉES par cette archive.\n'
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

# --- 2. Copie de sécurité de l'état actuel -----------------------------------
SECOURS="$DOSSIER_SAUVEGARDES/avant-restauration-$(date '+%Y-%m-%d_%H%M%S').tar.gz"
dire "Copie de sécurité de l'état actuel vers $SECOURS"
lancer mkdir -p -- "$DOSSIER_SAUVEGARDES"
if (( SIMULATION )); then
    printf '   [simulation] docker compose run --rm -T --no-deps --entrypoint tar %s -C %s --exclude=./run -czf - .  >  %s\n' \
        "$SERVICE" "$DONNEES" "$SECOURS"
else
    PARTIEL="$SECOURS.partiel"
    compose run --rm -T --no-deps --entrypoint tar "$SERVICE" \
        -C "$DONNEES" --exclude=./run -czf - . < /dev/null > "$PARTIEL"
    tar -tzf "$PARTIEL" > /dev/null || echec "la copie de sécurité est illisible : restauration abandonnée, rien n'a été remplacé."
    mv -- "$PARTIEL" "$SECOURS"
    PARTIEL=""
fi

# --- 3. Vider le volume, puis y déposer le contenu de l'archive --------------
dire "Remplacement des données..."
if (( SIMULATION )); then
    printf '   [simulation] docker compose run --rm -T --no-deps --entrypoint bash %s -c "find %s -mindepth 1 -delete"\n' \
        "$SERVICE" "$DONNEES"
    printf '   [simulation] docker compose run --rm -T --no-deps --entrypoint tar %s -C %s -xzpf -  <  %s\n' \
        "$SERVICE" "$DONNEES" "$ARCHIVE"
else
    compose run --rm -T --no-deps --entrypoint bash "$SERVICE" \
        -c "find '$DONNEES' -mindepth 1 -delete" < /dev/null
    compose run --rm -T --no-deps --entrypoint tar "$SERVICE" \
        -C "$DONNEES" -xzpf - < "$ARCHIVE"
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

dire "Restauration terminée. Vérifie avec : docker compose ps   puis connecte-toi avec ton client."
dire "Si quelque chose ne va pas, l'état d'avant est dans : $SECOURS"
