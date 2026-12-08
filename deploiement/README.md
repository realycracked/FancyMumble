# Déploiement du serveur vocal (mumble-server officiel + pont Discord)
Tout est expliqué pas à pas dans **[GUIDE-HEBERGEMENT.md](GUIDE-HEBERGEMENT.md)**. Starling : `plus-tard-starling/`.
Avant la première fois : `cp .env.exemple .env`, puis remplis `.env` (ne le publie jamais).
Les 5 commandes utiles (à lancer dans ce dossier) :

```sh
docker compose up -d                                   # démarrer ou appliquer un changement
docker compose logs -f mumble-server                   # suivre le journal (Ctrl+C pour sortir)
docker compose logs pont-discord | grep -i empreinte   # empreinte à recopier dans .env
./sauvegarde.sh                                        # sauvegarder à chaud (tous les jours via cron)
./restauration.sh --derniere                           # restaurer la dernière sauvegarde
```

Ne jamais faire `docker compose down -v` : cela efface la base (comptes, salons, certificat du serveur).
Sans le dossier `pont-discord/` : `docker compose up -d mumble-server`.
