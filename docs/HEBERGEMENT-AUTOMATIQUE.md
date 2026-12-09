# « Le premier qui lance l'appli héberge » : conception

Statut : conception validée par le propriétaire du fork le 9 décembre 2026 (« Oui, fais-le »).
Les choix marqués *(choix de Claude)* ont été pris sans lui demander, il peut les changer.

## But

Pas de serveur loué ni de PC allumé en permanence. Quand quelqu'un du groupe lance
Fancy Mumble et qu'aucun serveur du groupe ne répond, son application devient le serveur.
Les autres s'y connectent sans rien configurer. Box concernées : **Free et Orange**.

## Ce qui ne change pas

- Un serveur dédié (PC toujours allumé, `deploiement/`) reste possible et prioritaire :
  s'il répond, personne n'héberge.
- L'historique « Pendant ton absence » et le pont Discord ne marchent que s'il existe un
  serveur dédié avec son bot (dit clairement dans l'interface et le guide).

## Les briques

| Besoin | Solution | Pourquoi |
|---|---|---|
| Le serveur | **mumble-server officiel 1.5**, lancé par l'appli comme processus enfant | Éprouvé ; c'est celui contre lequel le client a été testé. Windows : `mumble_server-1.5.939.x64.exe` (installeur officiel, 39 Mo), installé une fois. Linux : paquet `mumble-server`. Starling est écarté : il annonce le protocole Fancy et le client publié échange mal avec lui (étape « M2c »). *(choix de Claude)* |
| Trouver l'hôte | **DuckDNS** (gratuit, sans carte) : un nom fixe `<groupe>.duckdns.org` que l'appli hôte met à jour avec sa propre adresse (`https://www.duckdns.org/update?domains=…&token=…&ip=`) | Pas de serveur central à payer. *(choix de Claude)* |
| Ouvrir la box | **UPnP** avec la crate `igd-next` (maintenue, oct. 2026) : redirection 64738 TCP + UDP vers le PC hôte, supprimée à l'arrêt, renouvelée toutes les 20 min avec un bail court | Livebox et Freebox savent le faire si l'UPnP est actif. |
| Même certificat quel que soit l'hôte | Le groupe partage **un** certificat serveur (clé + cert PEM) créé une fois | Sinon la vérification « premier contact » alerterait à chaque changement d'hôte. |
| Configuration du groupe | Un fichier `groupe.json` : nom DuckDNS, jeton DuckDNS, mot de passe serveur, certificat serveur, liste des salons | Transmis une fois aux potes (fichier ou lien d'invitation). |

## Déroulé au lancement

1. L'appli lit `groupe.json`. S'il n'existe pas, rien ne change (mode normal).
2. Elle résout `<groupe>.duckdns.org` et tente une connexion TLS (4 s max) en exigeant
   l'empreinte du certificat du groupe.
3. **Un serveur répond** : connexion normale.
4. **Personne ne répond** et l'option « Héberger automatiquement » est active :
   a. attente aléatoire de 0 à 3 s, puis nouvel essai (évite que deux potes hébergent ensemble) ;
   b. lancement de mumble-server avec un `.ini` généré : port 64738, mot de passe du groupe,
      certificat du groupe, `users=10`, base dans le dossier de données de l'appli ;
   c. ouverture du port par UPnP ; si l'UPnP échoue, message clair :
      « Ta box refuse l'ouverture automatique : ouvre le port 64738 (TCP et UDP) », lien vers le guide ;
   d. lecture de l'adresse publique (UPnP `GetExternalIPAddress`, sinon un service type ipify) ;
      si l'adresse est privée ou partagée (CGNAT, `100.64.0.0/10`), message :
      « Ta connexion ne peut pas héberger (adresse IP partagée). Chez Free : demande une IP
      full-stack dans l'espace abonné. » et on n'héberge pas ;
   e. mise à jour DuckDNS ;
   f. l'appli se connecte à son propre serveur (`127.0.0.1`).
5. À la fermeture : retrait de la redirection UPnP, arrêt propre du serveur.

## Changement d'hôte (étape 2)

Quand l'hôte part, les autres perdent la connexion. La reconnexion automatique réessaie le nom
DuckDNS. Pour éviter le cache DNS (TTL 60 s), la résolution interroge directement les serveurs de
noms de DuckDNS. Si rien ne répond, l'élection de l'étape 4 recommence ; le premier qui héberge met
à jour DuckDNS, les autres le trouvent.

Les salons sont recréés à partir de `groupe.json` à chaque démarrage d'un hôte. Les pseudos
enregistrés ne suivent pas d'un hôte à l'autre (limite connue de l'étape 1 et 2).

## Sécurité

- Le jeton DuckDNS permet de rediriger le nom : il n'est donné qu'aux membres du groupe.
- La vérification d'empreinte empêche un faux serveur de se faire passer pour le groupe, même si
  le nom DuckDNS était détourné.
- Le mot de passe serveur reste obligatoire.
- L'hôte expose son adresse IP aux membres du groupe uniquement (ceux qui ont `groupe.json`).

## Coût pour l'hôte

mumble-server pour 5 personnes : quelques Mo de mémoire, moins de 1 % de processeur, environ
0,3 Mbit/s d'envoi. Aucun impact visible en jeu. Aucun lien avec Vanguard (programme normal,
rien d'injecté).

## Étapes de réalisation

1. Module Rust `hosting` (processus mumble-server, `.ini`, UPnP, DuckDNS, détection CGNAT),
   avec tests unitaires (décisions pures) ; commande Tauri « héberger / arrêter ».
2. Écran « Groupe » : importer `groupe.json` (ou créer le groupe : génère certificat et mot de
   passe), option « Héberger automatiquement », état (« C'est toi qui héberges »).
3. Élection au lancement et changement d'hôte.
4. Guide : ouvrir le port à la main sur Livebox et Freebox si l'UPnP est coupé ; demander l'IP
   full-stack chez Free.
