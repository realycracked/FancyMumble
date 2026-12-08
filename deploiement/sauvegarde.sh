#!/usr/bin/env bash
# Sauvegarde du serveur vocal (mumble-server, l'image officielle de Mumble).
#
# Ce qui est sauvegardé : la base SQLite du serveur, /data/mumble-server.sqlite.
# Elle contient TOUT ce qui compte : comptes enregistrés, salons, droits (ACL),
# bannissements, réglages changés depuis le client, ET le certificat + la clé
# du serveur (son identité pour tous les clients).
#
# Comment : copie « à chaud » avec la commande .backup de SQLite, faite à
# l'intérieur du conteneur (l'image contient l'outil sqlite3). Le serveur
# continue de tourner : personne n'est déconnecté. La copie est ensuite
# vérifiée (intégrité de la base, présence du certificat et de la clé).
#
# Résultat : une archive datée, mumble-AAAA-MM-JJ_HHMMSS.tar.gz, dans
# ~/sauvegardes-mumble. Les archives de plus de 14 jours sont effacées.
#
# Usage :
#   ./sauvegarde.sh               faire une sauvegarde maintenant
#   ./sauvegarde.sh --simulation  montrer ce qui serait fait, sans rien toucher
#
# Tous les jours à 5 h du matin (ligne à ajouter avec « crontab -e »,
# en adaptant le chemin) :
#   0 5 * * * /home/ubuntu/fancy-mumble/deploiement/sauvegarde.sh >> /home/ubuntu/sauvegarde-mumble.log 2>&1
#
# Réglages possibles (variables d'environnement) :
#   DOSSIER_SAUVEGARDES   où ranger les archives (défaut : ~/sauvegardes-mumble)
#   JOURS_GARDES          nombre de jours gardés (défaut : 14)
set -euo pipefail
umask 077

# cron fournit un PATH très court : on ajoute les dossiers habituels.
PATH="${PATH:-/usr/bin:/bin}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export PATH

ICI="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
DOSSIER_SAUVEGARDES="${DOSSIER_SAUVEGARDES:-${HOME:?la variable HOME est vide}/sauvegardes-mumble}"
JOURS_GARDES="${JOURS_GARDES:-14}"
SERVICE="mumble-server"
SIMULATION=0
PARTIEL=""

# Ce qui tourne DANS le conteneur : copie à chaud, vérification, puis l'archive
# sort par la sortie standard (elle est donc écrite ici, sur la machine).
# (heredoc entre apostrophes : les $ sont pour le bash du conteneur, pas celui-ci)
COPIE_DANS_LE_CONTENEUR="$(cat <<'FIN'

set -euo pipefail
base=/data/mumble-server.sqlite
[[ -f $base ]] || { echo "base introuvable : $base (le serveur a-t-il déjà démarré une fois ?)" >&2; exit 3; }
copie="$(mktemp -d)"
trap "rm -rf -- \"$copie\"" EXIT
sqlite3 -cmd ".timeout 20000" "$base" ".backup $copie/mumble-server.sqlite"
etat="$(sqlite3 "$copie/mumble-server.sqlite" "PRAGMA integrity_check;")"
[[ $etat == ok ]] || { echo "la copie de la base est abîmée : $etat" >&2; exit 4; }
n="$(sqlite3 "$copie/mumble-server.sqlite" "SELECT count(*) FROM config WHERE key IN ('certificate', 'key');")"
[[ $n -ge 2 ]] || { echo "le certificat ou la clé du serveur manque dans la base" >&2; exit 5; }
tar -C "$copie" -czf - mumble-server.sqlite
FIN
)"

dire()  { printf '%s  %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*"; }
echec() { dire "ERREUR : $*" >&2; exit 1; }

# Docker Compose, toujours sur CE dossier (pour trouver docker-compose.yml et .env).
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

# Appelé à la sortie, quoi qu'il arrive : on ne laisse jamais traîner un morceau d'archive.
nettoyer() {
    local code=$?
    trap - EXIT
    if [[ -n $PARTIEL && -e $PARTIEL ]]; then
        rm -f -- "$PARTIEL"
    fi
    exit "$code"
}
trap nettoyer EXIT

for argument in "$@"; do
    case "$argument" in
        --simulation) SIMULATION=1 ;;
        -h|--aide|--help)
            # Affiche l'en-tête de ce fichier (les lignes de commentaire du début).
            awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "${BASH_SOURCE[0]}"
            exit 0
            ;;
        *) echec "option inconnue : $argument (essaie --aide)" ;;
    esac
done

[[ $JOURS_GARDES =~ ^[0-9]+$ && $JOURS_GARDES -ge 1 ]] || echec "JOURS_GARDES doit être un nombre entier d'au moins 1."
[[ -f $ICI/docker-compose.yml ]] || echec "docker-compose.yml introuvable dans $ICI"
if (( ! SIMULATION )); then
    command -v docker >/dev/null 2>&1 || echec "la commande « docker » est introuvable."
    [[ -f $ICI/.env ]] || echec "fichier .env introuvable dans $ICI"
fi

HORODATAGE="$(date '+%Y-%m-%d_%H%M%S')"
ARCHIVE="$DOSSIER_SAUVEGARDES/mumble-$HORODATAGE.tar.gz"

if (( SIMULATION )); then
    dire "MODE SIMULATION : rien ne sera modifié."
fi
dire "Sauvegarde vers $ARCHIVE"

lancer mkdir -p -- "$DOSSIER_SAUVEGARDES"

if (( ! SIMULATION )); then
    # Une seule sauvegarde à la fois.
    exec 9>"$DOSSIER_SAUVEGARDES/.verrou"
    flock -n 9 || echec "une autre sauvegarde est déjà en cours."
fi

# 1. Copie de la base. Serveur en marche : dans son conteneur (« exec »).
#    Serveur arrêté : dans un conteneur jetable qui monte le même volume (« run »).
EN_MARCHE=1
if (( ! SIMULATION )) && [[ -z "$(compose ps --status running --quiet "$SERVICE")" ]]; then
    EN_MARCHE=0
fi
if (( EN_MARCHE )); then
    dire "Copie à chaud de la base (le serveur continue de tourner)..."
    commande=(compose exec -T "$SERVICE" bash -c "$COPIE_DANS_LE_CONTENEUR")
    resume="docker compose exec -T $SERVICE bash -c ..."
else
    dire "Le serveur est arrêté : copie de la base depuis un conteneur jetable..."
    commande=(compose run --rm -T --no-deps --entrypoint bash "$SERVICE" -c "$COPIE_DANS_LE_CONTENEUR")
    resume="docker compose run --rm -T --no-deps --entrypoint bash $SERVICE -c ..."
fi
if (( SIMULATION )); then
    printf '   [simulation] %s (copie .backup de SQLite + vérification)  >  %s\n' "$resume" "$ARCHIVE"
else
    PARTIEL="$ARCHIVE.partiel"
    "${commande[@]}" < /dev/null > "$PARTIEL" \
        || echec "la copie de la base a échoué (voir le message juste au-dessus). Rien n'a été effacé."
fi

# 2. Vérifier l'archive depuis la machine : elle se relit et contient la base.
if (( ! SIMULATION )); then
    [[ -s $PARTIEL ]] || echec "l'archive est vide."
    contenu="$(tar -tzf "$PARTIEL")" || echec "l'archive est illisible."
    [[ $contenu == "mumble-server.sqlite" ]] || echec "contenu inattendu dans l'archive : $contenu"
    mv -- "$PARTIEL" "$ARCHIVE"
    PARTIEL=""
    dire "Archive vérifiée : $(du -h -- "$ARCHIVE" | cut -f1), base intègre, certificat et clé présents."
fi

# 3. Rotation : on efface les archives quotidiennes de plus de JOURS_GARDES jours.
#    (Seulement après une sauvegarde réussie : on ne se retrouve jamais sans rien.)
dire "Rotation : on garde $JOURS_GARDES jours."
if [[ -d $DOSSIER_SAUVEGARDES ]]; then
    if (( SIMULATION )); then
        find "$DOSSIER_SAUVEGARDES" -maxdepth 1 -type f -name 'mumble-*.tar.gz' \
            -mtime "+$(( JOURS_GARDES - 1 ))" -printf '   [simulation] serait effacée : %p\n'
    else
        find "$DOSSIER_SAUVEGARDES" -maxdepth 1 -type f -name 'mumble-*.tar.gz' \
            -mtime "+$(( JOURS_GARDES - 1 ))" -printf '   effacée : %p\n' -delete
    fi
fi

dire "Terminé."
