#!/usr/bin/env bash
# Sauvegarde du serveur vocal Starling.
#
# Ce qui est sauvegardé : TOUT le volume de données de Starling, c'est-à-dire
#   - les bases SQLite (un fichier .db par service : comptes, salons, droits,
#     bannissements, historique du chat...),
#   - le certificat et la clé du serveur (cert.pem, key.pem) : c'est l'identité
#     du serveur pour tous les clients,
#   - les clés internes (*.key) et les fichiers partagés (dossier files/).
#
# Comment : le serveur est arrêté quelques secondes, le temps de la copie, puis
# relancé. Copier une base SQLite pendant qu'elle travaille peut donner une
# copie abîmée ; à l'arrêt, la copie est sûre.
#
# Résultat : une archive datée, starling-AAAA-MM-JJ_HHMMSS.tar.gz, dans
# ~/sauvegardes-starling. Les archives de plus de 14 jours sont effacées.
#
# Usage :
#   ./sauvegarde.sh               faire une sauvegarde maintenant
#   ./sauvegarde.sh --simulation  montrer ce qui serait fait, sans rien toucher
#
# Tous les jours à 5 h du matin (ligne à ajouter avec « crontab -e »,
# en adaptant le chemin) :
#   0 5 * * * /home/ubuntu/fancy-mumble/deploiement/sauvegarde.sh >> /home/ubuntu/sauvegarde-starling.log 2>&1
#
# Réglages possibles (variables d'environnement) :
#   DOSSIER_SAUVEGARDES   où ranger les archives (défaut : ~/sauvegardes-starling)
#   JOURS_GARDES          nombre de jours gardés (défaut : 14)
set -euo pipefail
umask 077

# cron fournit un PATH très court : on ajoute les dossiers habituels.
PATH="${PATH:-/usr/bin:/bin}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export PATH

ICI="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
DOSSIER_SAUVEGARDES="${DOSSIER_SAUVEGARDES:-${HOME:?la variable HOME est vide}/sauvegardes-starling}"
JOURS_GARDES="${JOURS_GARDES:-14}"
SERVICE="starling"
DONNEES="/var/lib/starling"
SIMULATION=0
PARTIEL=""
A_REDEMARRER=0

dire()  { printf '%s  %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*"; }
echec() { dire "ERREUR : $*" >&2; exit 1; }

# Docker Compose, toujours sur CE dossier (pour trouver docker-compose.yml et .env).
compose() { docker compose --project-directory "$ICI" -f "$ICI/docker-compose.yml" "$@"; }

# Exécute une commande, ou l'affiche seulement en mode simulation.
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

# Appelé à la sortie, quoi qu'il arrive : on ne laisse jamais le serveur éteint
# ni un morceau d'archive traîner.
nettoyer() {
    local code=$?
    trap - EXIT
    if [[ -n $PARTIEL && -e $PARTIEL ]]; then
        rm -f -- "$PARTIEL"
    fi
    if (( A_REDEMARRER )); then
        dire "Redémarrage du serveur après un problème..."
        compose start "$SERVICE" || dire "ATTENTION : le serveur n'a pas redémarré. Lance : docker compose up -d" >&2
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
ARCHIVE="$DOSSIER_SAUVEGARDES/starling-$HORODATAGE.tar.gz"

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

# 1. Arrêter le serveur s'il tourne (on le relancera juste après la copie).
EN_MARCHE=1
if (( ! SIMULATION )); then
    if [[ -z "$(compose ps --status running --quiet "$SERVICE")" ]]; then
        EN_MARCHE=0
    fi
fi
if (( EN_MARCHE )); then
    dire "Arrêt du serveur (quelques secondes de coupure)..."
    if (( ! SIMULATION )); then
        A_REDEMARRER=1
    fi
    lancer compose stop "$SERVICE"
else
    dire "Le serveur était déjà arrêté : il ne sera pas relancé."
fi

# 2. Copier le volume. « tar » tourne dans un conteneur jetable qui monte le
#    même volume ; l'archive sort par la sortie standard, donc elle est écrite
#    ici, sur la machine, avec nos droits. Le dossier run/ (des « sockets »
#    temporaires) est laissé de côté.
dire "Copie des données..."
if (( SIMULATION )); then
    printf '   [simulation] docker compose run --rm -T --no-deps --entrypoint tar %s -C %s --exclude=./run -czf - .  >  %s\n' \
        "$SERVICE" "$DONNEES" "$ARCHIVE"
else
    PARTIEL="$ARCHIVE.partiel"
    compose run --rm -T --no-deps --entrypoint tar "$SERVICE" \
        -C "$DONNEES" --exclude=./run -czf - . < /dev/null > "$PARTIEL"
fi

# 3. Relancer le serveur tout de suite : la vérification peut attendre.
if (( EN_MARCHE )); then
    dire "Redémarrage du serveur..."
    lancer compose start "$SERVICE"
    A_REDEMARRER=0
fi

# 4. Vérifier que l'archive se relit et contient l'essentiel.
if (( ! SIMULATION )); then
    [[ -s $PARTIEL ]] || echec "l'archive est vide."
    contenu="$(tar -tzf "$PARTIEL")" || echec "l'archive est illisible."
    grep -qx -- './cert.pem' <<< "$contenu" || echec "cert.pem (certificat du serveur) manque dans l'archive."
    grep -qx -- './key.pem'  <<< "$contenu" || echec "key.pem (clé du serveur) manque dans l'archive."
    grep -q  -- '^\./[^/]*\.db$' <<< "$contenu" || echec "aucune base de données (.db) dans l'archive."
    mv -- "$PARTIEL" "$ARCHIVE"
    PARTIEL=""
    dire "Archive vérifiée : $(du -h -- "$ARCHIVE" | cut -f1), $(grep -c -- '^\./[^/]*\.db$' <<< "$contenu") base(s) de données, certificat et clé présents."
fi

# 5. Rotation : on efface les archives quotidiennes de plus de JOURS_GARDES jours.
#    (Seulement après une sauvegarde réussie : on ne se retrouve jamais sans rien.)
dire "Rotation : on garde $JOURS_GARDES jours."
if [[ -d $DOSSIER_SAUVEGARDES ]]; then
    if (( SIMULATION )); then
        find "$DOSSIER_SAUVEGARDES" -maxdepth 1 -type f -name 'starling-*.tar.gz' \
            -mtime "+$(( JOURS_GARDES - 1 ))" -printf '   [simulation] serait effacée : %p\n'
    else
        find "$DOSSIER_SAUVEGARDES" -maxdepth 1 -type f -name 'starling-*.tar.gz' \
            -mtime "+$(( JOURS_GARDES - 1 ))" -printf '   effacée : %p\n' -delete
    fi
fi

dire "Terminé."
