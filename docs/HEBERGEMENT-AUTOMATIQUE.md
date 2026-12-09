# « Celui qui lance l'appli héberge » : conception

Décision du propriétaire du fork (9 décembre 2026, 9 h 39) : pas de PC toujours allumé ni de
carte bancaire, donc **le premier qui lance l'appli héberge**, avec **un hôte principal désigné**
(celui qui joue le plus souvent, avec une box compatible) ; les autres servent de secours.

Conditions imposées par lui :

1. **mot de passe obligatoire** sur le serveur ;
2. port ouvert par **UPnP** au lancement et **refermé à la fermeture** ;
3. **message clair** si la box est en IP partagée (Free sans IP « full-stack », box 4G/5G),
   avec **Tailscale en secours**.

Les choix marqués *(choix de Claude)* ont été pris sans lui demander ; il peut les changer.
Les gros choix ouverts sont dans `docs/A-VALIDER.md`.

## Pourquoi ça colle

Le groupe compte 2 à 5 personnes qui jouent ensemble : le serveur n'a besoin d'exister que pendant
qu'on joue, et à ce moment-là un PC est forcément allumé.

Défauts connus et acceptés :
- si l'hôte quitte, l'appel coupe quelques secondes, le temps qu'un secours prenne le relais ;
- l'historique stocké par le serveur ne suit pas d'un hôte à l'autre ;
- ouvrir un port expose le PC de l'hôte (d'où le mot de passe obligatoire et la fermeture du port).

## Les briques

| Besoin | Solution |
|---|---|
| Le serveur | **mumble-server officiel 1.5**, lancé par l'appli comme processus enfant avec un `.ini` généré. L'hôte principal et les secours l'installent une fois (Windows : `mumble_server-1.5.939.x64.exe`, 39 Mo ; Linux : paquet `mumble-server`). L'appli le cherche aux emplacements standard. Elle ne télécharge et n'exécute jamais d'installeur toute seule. *(choix de Claude ; l'intégrer à l'installeur est dans A-VALIDER)* |
| Trouver l'hôte | **DuckDNS** (gratuit, sans carte) : nom fixe `<groupe>.duckdns.org`, mis à jour par l'hôte. La mise à jour se fait avec `ip=` vide : DuckDNS prend alors l'adresse vue depuis Internet, sans service tiers en plus. *(choix de Claude)* |
| Ouvrir la box | **UPnP**, crate `igd-next` : redirection 64738 TCP + UDP vers le PC hôte. On demande un bail d'1 h, renouvelé toutes les 20 min. Si la box n'accepte que les baux permanents (erreur 725), on passe en bail 0. Dans tous les cas : suppression à la fermeture, et au démarrage suivant suppression des restes portant notre description (`Fancy Mumble`). |
| Même certificat chez tous les hôtes | Un certificat serveur de groupe (clé + cert PEM) créé une fois. Sans lui, la vérification du certificat alerterait à chaque changement d'hôte. |
| Configuration du groupe | Fichier `groupe.json`, transmis une fois aux potes. Il contient : nom et jeton DuckDNS, mot de passe serveur (généré, 20 caractères), certificat serveur, liste ordonnée des hôtes (le premier est l'hôte principal), salons. |

## Déroulé au lancement

1. Sans `groupe.json`, rien ne change.
2. L'appli résout `<groupe>.duckdns.org` et tente une connexion TLS (4 s au maximum). Elle exige
   l'empreinte du certificat du groupe.
3. **Un serveur répond** : connexion normale, même si c'est un secours qui héberge. L'hôte principal
   arrivé après ne reprend pas la main, car ça couperait l'appel.
4. **Personne ne répond** :
   - l'hôte principal héberge tout de suite ;
   - le secours de rang *k* attend `5 s × k` plus un tirage aléatoire de 0 à 2 s, puis réessaie
     avant d'héberger ;
   - quelqu'un qui n'est pas dans la liste des hôtes n'héberge jamais : il affiche
     « Personne n'héberge pour l'instant » et réessaie toutes les 15 s.
5. Pour héberger :
   1. on refuse si le mot de passe du groupe est vide ;
   2. on lance mumble-server : port 64738, mot de passe, certificat du groupe, `users=10`,
      base dans le dossier de données de l'appli ;
   3. on ouvre le port par UPnP. Si la box ne répond pas ou refuse, **on continue d'héberger**
      (mode « port à la main ») : le port a peut-être été ouvert à la main, comme l'explique le
      guide. DuckDNS prend alors l'adresse qu'il voit, et l'appli affiche : « C'est toi qui
      héberges, mais ta box n'a pas ouvert le port toute seule… », avec le lien vers le guide.
      Seule exception : si le port est déjà redirigé vers un autre PC (`upnp_port_taken`), on
      arrête. *(Correction du 9 déc., après un essai de bout en bout : avant, le serveur était
      arrêté dès que l'UPnP échouait, et un port ouvert à la main ne servait à rien.)* ;
   4. on demande à la box son adresse publique (`GetExternalIPAddress`). Si elle est privée ou
      partagée (`10/8`, `172.16/12`, `192.168/16`, `100.64/10`), on affiche :
      « Ta connexion ne peut pas héberger (adresse IP partagée). Chez Free : demande une IP
      full-stack dans ton espace abonné. Sinon : Tailscale. » ;
   5. **secours Tailscale** : si l'hôte a une adresse Tailscale (interface en `100.64/10` nommée
      Tailscale), on publie cette adresse sur DuckDNS. Message : « Mode Tailscale : seuls les
      potes qui ont Tailscale pourront se connecter » ;
   6. on met à jour DuckDNS ;
   7. l'appli se connecte à son propre serveur (`127.0.0.1`).
6. À la fermeture (et à l'arrêt du mode hôte) : on supprime la redirection UPnP, puis on arrête
   proprement le serveur.

## Changement d'hôte

La reconnexion automatique réessaie le nom DuckDNS. Pour ne pas rester bloqué sur l'ancienne
adresse en cache (TTL 60 s), on interroge directement les serveurs de noms de DuckDNS. Si personne
ne répond, l'élection de l'étape 4 recommence.

## Sécurité

- Mot de passe serveur obligatoire, généré aléatoirement.
- Le certificat est vérifié par empreinte : un faux serveur ne peut pas se faire passer pour le
  groupe, même si le nom DuckDNS est détourné.
- Le jeton DuckDNS permet de rediriger le nom : il n'est donné qu'aux membres du groupe.
- Seul le port 64738 est ouvert, et seulement pendant l'hébergement.
- `groupe.json` contient des secrets : il n'est jamais versionné (`.gitignore`) et n'apparaît
  jamais dans les journaux.

## Coût pour l'hôte

Pour 5 personnes, mumble-server consomme quelques Mo de mémoire, moins de 1 % de processeur et
environ 0,3 Mbit/s en envoi. Aucun lien avec Vanguard : c'est un programme normal, rien n'est
injecté dans le jeu.

## Étapes de réalisation

1. Crate indépendante `crates/fancy-hosting`, réutilisable quelle que soit la base retenue. Elle
   gère `groupe.json`, le `.ini`, le processus mumble-server, l'UPnP, DuckDNS, la détection d'IP
   partagée et de Tailscale, et les règles d'élection. Les fonctions de décision pures sont
   testées.
2. Commandes Tauri et écran « Groupe » : créer ou importer le groupe, état « C'est toi qui
   héberges », messages d'erreur ci-dessus.
3. Élection au lancement et changement d'hôte.
4. Guide pas à pas : ouvrir le port sur Livebox et Freebox si l'UPnP est coupé, demander l'IP
   full-stack chez Free, installer Tailscale.

## Autres options notées (pas retenues pour l'instant)

- Hôte fixe toujours allumé (PC ou Raspberry Pi), avec DuckDNS et le port ouvert une fois :
  `deploiement/` reste valable pour ça.
- Offres gratuites d'hébergeurs Mumble (MumbleMe, 5 places), à tester par le propriétaire du fork.
  Si l'inscription ne demande pas de carte, c'est un serveur toujours allumé, sans rien à ouvrir.
