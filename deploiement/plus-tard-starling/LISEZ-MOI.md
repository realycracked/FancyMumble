# Starling : mis de côté pour la V1

Ce dossier contient la configuration préparée pour **Starling**, le serveur
Mumble en Rust de l'équipe Fancy Mumble. Elle n'est **pas utilisée** pour la
V1 : on utilise le serveur Mumble **officiel** (`mumble-server` 1.5), installé
par le dossier parent.

## Pourquoi

La documentation de Starling dit elle-même que le client Fancy Mumble et
Starling ne parlent pas encore le même langage pour les fonctions propres à
Fancy :

* les deux utilisent le même découpage des messages, mais pas le même format
  interne. Tant que l'étape de migration **« M2c »** (le client adopte le format
  de Starling) n'est pas terminée, le trafic Fancy entre les deux « se corrompt
  ou disparaît, message par message », sans rien dans les journaux
  (`docs/PROTOCOL-COMPATIBILITY.md:184-190` du dépôt Fancy-Mumble/starling) ;
* l'état de M2c dans Starling : préparation faite, « le codec est le reste »
  (`docs/PROTOCOL-MIGRATION.md:157`) ;
* côté client, la branche `develop` n'a fait M2c qu'en partie, et **rien n'est
  publié** (constat du 8 décembre 2026).

À l'inverse, le client Fancy est conçu pour fonctionner avec un serveur Mumble
ordinaire (`docs/PROTOCOL-COMPATIBILITY.md:135-138` et `:301-304`).

## Quand y revenir

Quand une **version publiée** du client Fancy Mumble aura terminé M2c (à
vérifier dans ses notes de version) **et** qu'une image Starling publiée le
prendra en charge. Il faudra alors :

1. relire `GUIDE-HEBERGEMENT-starling.md` et mettre à jour la version de l'image ;
2. reprendre dans `docker-compose.yml` les variables actuelles du pont Discord
   (voir le compose principal) ;
3. tester avec les potes avant de basculer.

**Migrer depuis mumble-server** : Starling sait importer une base murmur
(salons, comptes et mots de passe, droits, bannissements) sans la modifier
(`starling migrate-db --from sqlite:... --dry-run`, `README.md:67-80` de
Starling). Le certificat du serveur, lui, changera : les clients verront une
alerte une fois.

## Ce qu'il y a ici

| Fichier | Rôle |
|---|---|
| `docker-compose.yml` | Starling en un seul conteneur, image `ghcr.io/fancy-mumble/starling:0.2.21` |
| `starling.toml` | Réglages du petit groupe privé (modèle sans secret) |
| `demarrage.sh` | Insère le mot de passe de `.env` dans la configuration au démarrage |
| `sauvegarde.sh`, `restauration.sh` | Sauvegarde et restauration du volume `starling-donnees` |
| `.env.exemple` | Modèle des secrets |
| `GUIDE-HEBERGEMENT-starling.md` | Le guide complet écrit pour Starling (état du 8/12/2026) |

Ces fichiers ont été validés (YAML, TOML, `bash -n`, tests avec un faux
`docker`) mais **jamais lancés pour de vrai**.
