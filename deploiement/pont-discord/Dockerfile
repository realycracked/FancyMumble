# Image du pont Mumble → Discord. Aucune dépendance Python : seulement la bibliothèque standard.
FROM python:3.12-alpine

# openssl : sert une seule fois, à créer le certificat du bot au premier démarrage.
# Utilisateur « pont » sans privilèges ; /data lui appartient (certificat persistant).
RUN apk add --no-cache openssl \
    && openssl version \
    && adduser -D -u 10001 pont \
    && mkdir /data \
    && chown pont:pont /data

WORKDIR /app
COPY pont_discord/ ./pont_discord/

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    DOSSIER_DONNEES=/data \
    FICHIER_SANTE=/tmp/pont-discord.sante

USER pont
VOLUME /data

# En bonne santé = le programme a donné signe de vie depuis moins d'une minute
# (il touche ce fichier toutes les 10 secondes environ, connecté à Mumble ou non).
HEALTHCHECK --interval=60s --timeout=5s --start-period=30s --retries=3 \
    CMD python -c "import os,sys,time; sys.exit(time.time() - os.path.getmtime(os.environ['FICHIER_SANTE']) > 60)"

CMD ["python", "-m", "pont_discord"]
