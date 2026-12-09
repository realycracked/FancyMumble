# pont-discord

Un petit robot qui annonce sur un salon Discord ce qui se passe sur votre serveur
vocal Mumble. Sens unique : **Mumble → Discord**. Rien n'est jamais envoyé de
Discord vers Mumble.

Ce qu'il écrit sur Discord :

| Quand… | Message |
|---|---|
| quelqu'un entre dans un salon vocal vide | 🎧 Patou a lancé un appel dans Salon |
| quelqu'un rejoint un salon déjà occupé | ➕ Léo a rejoint Salon (2 personnes) |
| un salon redevient vide | 👋 L'appel dans Salon est terminé |
| quelqu'un écrit dans un salon | 💬 Patou (Salon) : le message |

Il ne dit rien pour lui-même, ni pour une simple connexion ou déconnexion au
serveur, ni pour les gens déjà présents quand il démarre.

## 1. Créer le webhook Discord

1. Dans Discord, faites un clic droit sur le salon texte qui recevra les annonces,
   puis **Modifier le salon** (la roue dentée).
2. **Intégrations** → **Webhooks** → **Nouveau webhook**.
3. Donnez-lui un nom (par exemple « Mumble ») et, si vous voulez, une image.
4. Cliquez sur **Copier l'URL du webhook**.

Cette adresse est un **secret** : toute personne qui la connaît peut écrire dans
votre salon. Ne la publiez pas. Le programme ne l'écrit jamais dans ses journaux.

## 2. Configurer

Tout se règle par des variables d'environnement.

| Variable | Valeur par défaut | Rôle |
|---|---|---|
| `MUMBLE_HOST` | *(obligatoire)* | Adresse du serveur Mumble |
| `MUMBLE_PORT` | `64738` | Port du serveur |
| `MUMBLE_USERNAME` | `Annonces` | Pseudo du robot sur Mumble |
| `MUMBLE_PASSWORD` | *(vide)* | Mot de passe du serveur |
| `DISCORD_WEBHOOK_URL` | *(obligatoire)* | L'adresse copiée à l'étape 1 (doit commencer par `https://`) |
| `IGNORER_SALON_RACINE` | `oui` | `oui` : le salon racine (« Root ») n'est pas un salon vocal, on n'y annonce ni appel ni arrivée. `non` : il compte comme les autres |
| `ANNONCER_MESSAGES` | `oui` | `non` : ne pas relayer les messages texte |
| `MUMBLE_CERT_FINGERPRINT` | *(vide)* | Empreinte SHA-256 du certificat du serveur (voir « Sécurité ») |
| `ECOUTER_SALONS` | `oui` | Le robot se déclare « auditeur » de tous les salons pour en recevoir les messages texte (voir « Messages texte ») |
| `MUMBLE_SALON` | *(vide)* | Nom d'un salon où le robot va s'installer après sa connexion |
| `NIVEAU_JOURNAL` | `INFO` | `DEBUG` pour plus de détails |

Pour les réglages oui/non, `oui`, `non`, `true`, `false`, `1` et `0` sont acceptés.

## 3. Lancer

Avec Docker :

```sh
docker build -t pont-discord deploiement/pont-discord
docker run -d --name pont-discord --restart unless-stopped \
  -v pont-discord-data:/data \
  -e MUMBLE_HOST=mumble.exemple.fr \
  -e MUMBLE_PASSWORD='le-mot-de-passe' \
  -e DISCORD_WEBHOOK_URL='https://discord.com/api/webhooks/…' \
  pont-discord
```

Le volume `/data` contient le **certificat du robot**, créé au premier démarrage.
C'est son identité sur Mumble : gardez ce volume, sinon le robot sera vu comme
un nouvel inconnu à chaque redéploiement (et le serveur ne pourra pas
l'« enregistrer »). Si `/data` n'est pas inscriptible, le robot le signale dans
les journaux et se connecte quand même, sans certificat.

Sans Docker (Python 3.12 ou plus récent, et la commande `openssl`) :

```sh
cd deploiement/pont-discord
MUMBLE_HOST=… DISCORD_WEBHOOK_URL=… DOSSIER_DONNEES=./data python3 -m pont_discord
```

## 4. Lire les journaux

```sh
docker logs -f pont-discord
```

Ce que vous devriez voir :

- `Connecté à Mumble (2 salon(s), 1 personne(s) déjà là, non annoncées)` : tout va bien.
- `Empreinte SHA-256 du certificat du serveur : ab12…` : à recopier (voir « Sécurité »).
- `Connexion Mumble impossible ou perdue (…)` puis `Nouvelle tentative de connexion dans 4 s` :
  le serveur est injoignable ; le robot réessaie tout seul, de plus en plus
  lentement (2 s, 4 s, 8 s… jusqu'à 2 minutes au plus).
- `Le serveur Mumble refuse la connexion : …` : mauvais mot de passe, ou pseudo déjà pris.
- `Discord a refusé l'annonce (code 404)` : le webhook a été supprimé ou l'adresse est fausse.
- `Discord demande de ralentir (429)` : normal en cas de rafale, le robot attend le temps demandé.
- `Configuration invalide : …` : une variable manque ou est mal écrite ; le programme s'arrête.

`docker ps` affiche `healthy` tant que le programme tourne normalement (même s'il
attend que le serveur Mumble revienne).

## Sécurité

- **Empreinte du serveur.** Un serveur Mumble a en général un certificat
  « auto-signé », impossible à vérifier comme celui d'un site web. Au premier
  contact, le robot écrit dans ses journaux l'empreinte du certificat qu'il a vu.
  Recopiez-la dans `MUMBLE_CERT_FINGERPRINT` : il refusera ensuite tout autre
  certificat (et n'enverra pas le mot de passe à un imposteur). Sans cette
  variable, il accepte n'importe quel certificat. Si le serveur change un jour
  de certificat, il faudra mettre la variable à jour.
- **Mentions Discord.** Un message Mumble ne peut pas déclencher `@everyone`,
  `@here` ni mentionner quelqu'un : le webhook est envoyé avec
  `allowed_mentions: {"parse": []}` et le texte est en plus neutralisé.
- **Anti-spam.** Au plus un envoi par seconde ; les annonces en attente sont
  regroupées dans un même message ; au-delà de 50 annonces en attente, les plus
  anciennes sont abandonnées (c'est signalé dans les journaux).
- Les messages sont nettoyés : mise en forme retirée, images remplacées par
  « [image] », 1500 caractères au plus.

## Messages texte : ce que le robot voit

Sur Mumble, un message de salon n'est distribué qu'aux personnes **présentes dans
ce salon**. Le robot, lui, reste dans le salon racine. Deux réglages l'aident :

- `ECOUTER_SALONS=oui` (par défaut) : le robot devient « auditeur » de chaque
  salon. Sur mumble-server, il reçoit alors aussi leurs messages texte. Il est
  « sourd » : le serveur ne lui envoie aucun son. Dans le logiciel Mumble, il
  apparaît comme auditeur (petite oreille) sous chaque salon ; mettez `non` si
  cela vous gêne.
- `MUMBLE_SALON=Salon` : le robot entre dans ce salon et en voit donc les
  messages, sur n'importe quel serveur. Il n'est jamais compté dans les
  « personnes » et ne lance ni ne prolonge aucun appel.

Les messages écrits dans le salon racine sont relayés même si
`IGNORER_SALON_RACINE=oui` (ce réglage ne concerne que les appels). Les messages
privés envoyés au robot ne sont jamais relayés.

## Limites connues

- **Starling.** Le serveur final sera « Starling » (compatible Mumble) et non
  mumble-server. Le robot n'utilise que le protocole Mumble de base, il devrait
  donc fonctionner, mais **il n'a été testé que contre mumble-server 1.5.517**.
- **Messages texte sur Starling.** D'après une lecture du code de Starling (non
  vérifiée en conditions réelles), les messages de salon n'y sont pas distribués
  aux simples « auditeurs » : il faudra sans doute régler `MUMBLE_SALON` pour
  voir les messages du salon où vos amis écrivent (un seul salon à la fois).
- **Historique chiffré.** Les messages envoyés avec l'historique chiffré de
  Starling / Fancy Mumble ne passent pas par le message texte ordinaire de
  Mumble : le robot pourrait ne pas les voir du tout, et ne peut de toute façon
  pas les déchiffrer.
- **Pendant une coupure**, rien n'est rattrapé : si un appel commence ou se
  termine pendant que le robot est déconnecté, il n'y aura pas d'annonce.
- **Vrai Discord non testé automatiquement** : les tests utilisent un faux
  webhook local. L'image Docker n'a pas été construite sur la machine de
  développement (pas de Docker disponible).
- Pas d'audio : le robot n'écoute et n'enregistre rien.

## Tests (pour les développeurs)

```sh
python3 -m pytest deploiement/pont-discord/tests
# ou, sans pytest :
python3 -m unittest discover -s deploiement/pont-discord/tests -t deploiement/pont-discord
```

Les tests d'intégration lancent un vrai `mumble-server` local (port 64811 ou un
port libre) et un faux Discord ; ils sont sautés si `mumble-server` n'est pas
installé. `AUTORISER_WEBHOOK_HTTP=oui` autorise une adresse de webhook en
`http://` : **réservé aux tests**.

## Choix techniques

- Python 3.12, **aucune dépendance** : protobuf minimal écrit à la main
  (`pont_discord/protobuf.py`), HTTP avec `urllib`.
- Certificat du robot créé par la commande `openssl` plutôt que par le paquet
  `cryptography` : une seule commande au premier démarrage, contre plusieurs
  dizaines de Mo de bibliothèque à embarquer et à tenir à jour.
- Deux fils d'exécution seulement : la connexion Mumble et l'envoi vers Discord.
