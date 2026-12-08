#!/usr/bin/env bash
# Point d'entrée du conteneur Starling (appelé par docker-compose.yml).
#
# Pourquoi ce script existe : Starling ne sait pas lire le mot de passe du
# serveur dans une variable d'environnement. Pour ne garder aucun secret dans
# un fichier versionné, on part du modèle `starling.toml` et on y met le mot de
# passe venu de `.env`. Le fichier final est écrit en mémoire (tmpfs) : il
# disparaît à l'arrêt du conteneur.
#
# Ce script tourne DANS le conteneur. Inutile de le lancer à la main.
set -euo pipefail
umask 077

MODELE="${STARLING_MODELE:-/etc/starling/starling.toml.modele}"
SORTIE="${STARLING_CONFIG_FINALE:-/run/starling-config/starling.toml}"
MARQUEUR='@@MOT_DE_PASSE_SERVEUR@@'

echec() {
    printf 'demarrage.sh : %s\n' "$*" >&2
    exit 1
}

mot_de_passe="${MOT_DE_PASSE_SERVEUR:-}"

# Pas de mot de passe = pas de serveur. Un serveur sans mot de passe serait
# ouvert à tout Internet.
if [[ ${#mot_de_passe} -lt 10 ]]; then
    echec "MOT_DE_PASSE_SERVEUR est vide ou trop court (10 caractères minimum). Corrige le fichier .env."
fi
# Jeu de caractères volontairement simple : aucun risque de mauvaise lecture
# par Docker (.env) ni par le format TOML, et facile à dicter à un pote.
if [[ ! $mot_de_passe =~ ^[A-Za-z0-9_.+=@:,-]+$ ]]; then
    echec "MOT_DE_PASSE_SERVEUR ne doit contenir que des lettres sans accent, des chiffres et _ . + = @ : , - (pas d'espace ni de guillemet)."
fi

[[ -r $MODELE ]] || echec "modèle de configuration introuvable : $MODELE"
contenu="$(<"$MODELE")"

# Le marqueur doit apparaître exactement une fois dans le modèle.
[[ $contenu == *"$MARQUEUR"* ]] || echec "le marqueur du mot de passe est absent de $MODELE : je refuse de démarrer un serveur sans mot de passe."
avant="${contenu%%"$MARQUEUR"*}"
apres="${contenu#*"$MARQUEUR"}"
[[ $apres != *"$MARQUEUR"* ]] || echec "le marqueur du mot de passe apparaît plusieurs fois dans $MODELE."

mkdir -p -- "$(dirname -- "$SORTIE")"
printf '%s%s%s\n' "$avant" "$mot_de_passe" "$apres" > "$SORTIE"

# Starling n'a pas besoin de la variable : on ne la lui transmet pas.
unset MOT_DE_PASSE_SERVEUR mot_de_passe contenu avant apres

# « exec » : Starling remplace ce script et reçoit directement le signal
# d'arrêt de Docker, ce qui lui laisse le temps de fermer proprement.
exec starling "$@"
