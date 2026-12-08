# Déploiement du serveur vocal (Starling + pont Discord)

Tout est expliqué pas à pas dans **[GUIDE-HEBERGEMENT.md](GUIDE-HEBERGEMENT.md)**.
Avant la première fois : `cp .env.exemple .env`, puis remplis `.env` (ne le publie jamais).
Les 5 commandes utiles (à lancer dans ce dossier) :

```sh
docker compose up -d                                   # démarrer ou appliquer un changement
docker compose logs -f starling                        # suivre le journal (Ctrl+C pour sortir)
docker compose logs starling | grep -i superuser       # mot de passe admin du 1er démarrage
./sauvegarde.sh                                        # sauvegarder (tous les jours via cron)
./restauration.sh --derniere                           # restaurer la dernière sauvegarde
```

Ne jamais faire `docker compose down -v` : cela efface les comptes et le certificat du serveur.
