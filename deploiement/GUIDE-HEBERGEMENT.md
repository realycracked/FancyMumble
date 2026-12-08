# Héberger le serveur vocal des potes

Ce guide explique comment faire tourner notre serveur vocal 24 h/24, gratuitement
si possible. Pas besoin d'être informaticien : on copie les commandes une par une.

Le serveur est le **serveur Mumble officiel** (`mumble-server` 1.5), dans l'image
Docker officielle du projet Mumble. Starling (le serveur de l'équipe Fancy) est
mis de côté pour l'instant : voir `plus-tard-starling/LISEZ-MOI.md`.

Vérifications sur Internet faites le **8 décembre 2026**. Les offres gratuites
changent souvent (Oracle a réduit la sienne en juin 2026) : relis les pages
citées avant de te lancer.

Les références du type `entrypoint.sh:181` renvoient au code de l'image officielle
([github.com/mumble-voip/mumble-docker](https://github.com/mumble-voip/mumble-docker)),
et `Cert.cpp:183` au code de Mumble 1.5.939
([github.com/mumble-voip/mumble](https://github.com/mumble-voip/mumble), étiquette `v1.5.939`).
Tous deux ont été lus le 8 décembre 2026.

---

## 1. Deux façons d'héberger

| | Serveur en ligne gratuit (Oracle Cloud) | PC chez l'un de nous |
|---|---|---|
| **Prix** | 0 € si on reste dans l'offre « Always Free ». Une carte bancaire est demandée à l'inscription. | 0 € de plus, mais l'électricité d'un PC allumé jour et nuit se paie. |
| **Ce qui doit rester allumé** | Rien chez nous : la machine est dans un centre de données d'Oracle. | Le PC et la box, tout le temps. Si le PC s'éteint, redémarre pour une mise à jour Windows ou plante : plus de serveur. |
| **Fiabilité** | Bonne quand ça tourne. **Risques connus** : Oracle peut reprendre une machine gratuite jugée « inactive » (voir §3), et il est parfois impossible d'obtenir une machine (« Out of host capacity »). | Dépend du PC, de la box et des coupures. |
| **Ouverture de port** | À faire à **deux endroits** chez Oracle (voir §4.4). Pas de box à configurer. | Il faut rediriger le port 64738 (TCP et UDP) dans la box vers le PC. Certaines connexions partagent leur adresse IPv4 avec d'autres clients (souvent en 4G/5G, parfois en fibre) : la redirection est alors impossible sans le demander au fournisseur d'accès. |
| **Sécurité** | Machine séparée de nos PC. Il faut la tenir à jour (c'est automatique, voir §5). | Le serveur ouvre un port de **ton** réseau domestique, et tes potes connaissent ton adresse IP personnelle. |
| **Latence (joueurs en France)** | Faible si la machine est dans une région française (Paris ou Marseille). | Très faible pour celui qui héberge, faible pour les autres. Il faut aussi un débit montant correct (voir juste après). |

**Le débit nécessaire est petit.** Le serveur autorise jusqu'à 558 000 bit/s
par personne (`mumble-server.ini:120`), mais le client envoie en général bien
moins : ça dépend de son réglage de qualité, et ce n'est pas mesuré ici. Même
en comptant large, 100 kbit/s par voix, le pire cas fait 2 Mbit/s envoyés par
le serveur (5 personnes qui parlent toutes en même temps, chacune entendue par
les 4 autres). N'importe quelle fibre et n'importe quel serveur en ligne
suffisent.

### Notre recommandation

1. **Essayer d'abord Oracle Cloud « Always Free »**, région **Paris** ou
   **Marseille**, avec une machine **Ampere A1** (processeur ARM). L'image
   officielle de Mumble existe pour ARM (voir §2).
2. **Si Oracle refuse de créer la machine pendant plusieurs jours**, ou si on
   ne veut pas vivre avec le risque de récupération : prendre un petit serveur
   payant (plan B, §3). Partagé entre 5, cela fait moins de 1 € par personne et
   par mois.
3. **Le PC chez l'un de nous** est très bien pour **tester** une soirée, mais
   pas pour du 24 h/24.

Dans tous les cas : **des sauvegardes copiées hors de la machine** (§6).

---

## 2. Ce qu'on installe

* **mumble-server**, le serveur vocal officiel, dans l'image officielle du
  projet Mumble, **`mumblevoip/mumble-server`** (Docker Hub, aussi publiée sur
  GHCR ; README de l'image, lignes 12-13).
  * Version figée : **`v1.5.939`**. C'est la dernière 1.5 publiée en image : le
    11 octobre 2026, empreinte `sha256:2373aaf071dfcea95b0d45bc2ddf6c10318674a313a7e4816e826e9ba4bca942`.
  * Elle est publiée pour **linux/amd64 et linux/arm64** (et arm/v7) : elle
    tourne donc sur la machine ARM gratuite d'Oracle.
  * Vérifié le 8/12/2026 sur l'API de Docker Hub. Une série 1.6 existe aussi
    (`v1.6.1001`) : on reste en 1.5 pour la V1.
* **Le pont Discord** (`pont-discord`), le petit robot qui annonce sur Discord
  qui lance un appel, qui rejoint et ce qui s'écrit. Son code est dans
  `pont-discord/` (branche `v1-discord`), avec son propre `README.md`. Tant que
  ce dossier n'est pas là, démarre seulement le serveur :
  `docker compose up -d mumble-server`.

Toute la configuration passe par des **variables d'environnement**, comme le
prévoit l'image (`MUMBLE_CONFIG_<réglage>`, README de l'image, lignes 78-87).
Ces variables sont écrites dans `docker-compose.yml`, et les secrets viennent de
`.env` :

| Réglage | Valeur | D'où |
|---|---|---|
| Mot de passe du serveur | obligatoire | `.env` : `MOT_DE_PASSE_SERVEUR` |
| Mot de passe du compte **SuperUser** (admin) | obligatoire | `.env` : `MOT_DE_PASSE_ADMIN` |
| Nombre de personnes connectées | 10 au maximum (le robot compte) | compose |
| Message d'accueil | en français, HTML simple | compose |
| HTML dans le chat | autorisé | compose |

Ports ouverts sur Internet, **et seulement ceux-là** :

| Port | Pourquoi |
|---|---|
| **64738 / TCP** | Connexion des clients, chiffrée (TLS) : contrôle, salons, chat. |
| **64738 / UDP** | La voix. Même numéro que le TCP, c'est la règle de Mumble. Sans UDP, la voix passe quand même par le TCP, en moins fluide. |
| 22 / TCP | Seulement pour administrer la machine en SSH (ouvert par défaut chez Oracle). |

L'interface d'administration « Ice » de l'image reste **interne** au conteneur
(127.0.0.1:6502, `entrypoint.sh:184`) et n'est pas publiée.

---

## 3. Oracle Cloud « Always Free » : l'état réel en décembre 2026

D'après la page officielle d'Oracle, [Always Free Resources](https://docs.oracle.com/en-us/iaas/Content/FreeTier/resourceref.htm)
(mise à jour le 12/06/2026, lue le 8/12/2026) :

* **Machines ARM (Ampere A1)** : 1 500 heures-OCPU et 9 000 Go-heures par
  mois, soit **2 cœurs (OCPU) et 12 Go de mémoire** au total pour un compte
  gratuit : une machine 2 cœurs / 12 Go, ou deux machines 1 cœur.
* **Machines AMD « Micro »** : jusqu'à deux, très petites.
* **Disque** : 200 Go au total ; **trafic sortant** : 10 To par mois.
* Les machines gratuites doivent être créées dans la **région d'origine**
  (« home region ») choisie à l'inscription. À notre connaissance, on ne peut
  pas la changer ensuite (non vérifié aujourd'hui) : **choisis Paris ou
  Marseille dès l'inscription**. Oracle a bien ces deux régions en France
  ([oracle.com/fr](https://www.oracle.com/fr/cloud/cloud-regions/france/)).
* **Ubuntu** fait partie des systèmes autorisés gratuitement.

**Changement important de juin 2026.** L'offre ARM a été **divisée par deux**
(avant : 4 cœurs et 24 Go), le 15 juin 2026, sans annonce. Les machines
gratuites qui dépassaient la nouvelle limite ont été arrêtées
([InfoQ, 3/07/2026](https://infoq.com/news/2026/07/oracle-cloud-free-tier-limits/),
[LinuxToday, 22/07/2026](https://www.linuxtoday.com/blog/oracle-quietly-cuts-free-tier-ampere-a1-resources-in-half/)).
Les règles peuvent donc encore changer.

**Risque n° 1 : la récupération des machines « inactives ».** Oracle peut
reprendre une machine gratuite si, pendant 7 jours, le processeur (95ᵉ
centile), le réseau **et** la mémoire (pour les machines ARM) restent sous
20 % (page Oracle ci-dessus). **Un serveur vocal pour 5 personnes est très
léger : il ressemblera à une machine inactive.** La page ne dit pas si la
machine est arrêtée ou supprimée. Conséquences pour nous :
* sauvegardes **copiées hors de la machine**, toujours (§6) ;
* passer le compte en « Pay As You Go » (paiement à l'usage) donne accès à plus
  de ressources ; une autorisation de 100 $ est faite sur la carte
  ([SSD Nodes, 2/12/2026](https://www.ssdnodes.com/learn/oracle-out-of-host-capacity-retry-script)).
  Que cela protège de la récupération et que cela reste gratuit si on reste
  dans les limites : **non vérifié**. Il y a alors un risque de facture en cas
  d'erreur.

**Risque n° 2 : « Out of host capacity ».** Ce message veut dire qu'Oracle n'a
plus de machine ARM libre dans ta région. Oracle conseille d'essayer une autre
« availability domain », d'attendre et de réessayer, ou de passer en paiement à
l'usage (page Oracle ci-dessus). Cela peut durer des jours (SSD Nodes, même
page, qui est aussi un hébergeur concurrent). Le nombre de « domaines » à Paris
et à Marseille : **non vérifié**.

### Plan B (gratuit ou presque)

| Option | Prix vérifié le 8/12/2026 | Limites |
|---|---|---|
| **OVHcloud VPS-1** | 3,81 € HT, soit **4,57 € TTC par mois** ; 2 vCores, 4 Go, 40 Go, trafic illimité ([ovhcloud.com/fr/vps](https://www.ovhcloud.com/fr/vps/)) | Payant. Entreprise française ; la liste des centres de données proposés pour cette offre n'a **pas** pu être vérifiée sur la page. C'est notre plan B préféré : simple, proche, prix fixe. |
| **Hetzner CX23** (ou CAX11 en ARM) | 5,49 € HT par mois (CAX11 : 5,99 €), **adresse IPv4 en plus** (prix non vérifié), en Allemagne ou en Finlande ([Hetzner, hausse du 15/06/2026](https://docs.hetzner.com/general/infrastructure-and-availability/price-adjustment/)) | Payant, un peu plus loin de la France que Paris (la latence reste faible, mais ce n'est pas mesuré). |
| **Google Cloud e2-micro** | Gratuit, **mais uniquement aux États-Unis** (Oregon, Iowa, Caroline du Sud), avec **1 Go de trafic sortant gratuit par mois** ([Google](https://docs.cloud.google.com/free/docs/free-cloud-features.md.txt)) | **À éviter** : la latence depuis l'Europe est plus forte (non mesurée), et 1 Go part vite. Quelques soirées à plusieurs suffisent à le dépasser (notre estimation). |

Les étapes ci-dessous marchent aussi chez OVH ou Hetzner, sauf l'ouverture des
ports (§4.4), qui se fait autrement chez eux.

---

## 4. Installation pas à pas (Oracle Cloud)

### 4.1 Créer le compte et la machine

1. Inscris-toi sur [cloud.oracle.com/free](https://cloud.oracle.com/free).
   **Région d'origine : Paris ou Marseille.**
2. Menu **Compute > Instances > Create instance**.
3. **Image** : Ubuntu (une version « LTS », marquée « Always Free Eligible »).
4. **Shape** : **Ampere, VM.Standard.A1.Flex**, avec **1 OCPU et 6 Go** (cela
   laisse de la place, et c'est largement assez pour Mumble).
5. **Clé SSH** : laisse Oracle générer la paire de clés et **télécharge la clé
   privée**. Range-la précieusement : c'est elle qui ouvre la machine, pas un
   mot de passe.
6. Crée la machine, puis note son **adresse IP publique** (page de l'instance).

Si tu obtiens « Out of host capacity », relis la fin du §3.

### 4.2 Se connecter à la machine

Depuis Windows 10/11 (PowerShell) ou Linux :

```sh
ssh -i chemin/vers/la-cle-privee.key ubuntu@ADRESSE_IP
```

Toutes les commandes suivantes se tapent dans cette fenêtre.

### 4.3 Installer Docker et récupérer nos fichiers

```sh
sudo apt update && sudo apt upgrade -y
sudo apt install -y docker.io docker-compose-v2 git
sudo usermod -aG docker ubuntu        # puis déconnecte-toi et reconnecte-toi
```

(Les paquets `docker.io` et `docker-compose-v2` sont ceux d'Ubuntu. Le nom
exact peut varier selon la version d'Ubuntu ; si `apt` ne le trouve pas, suis
la documentation officielle de Docker pour Ubuntu.)

Récupère le dossier `deploiement/` (par `git clone` du projet, ou en le copiant
avec `scp`), puis place-toi dedans :

```sh
cd ~/fancy-mumble/deploiement
cp .env.exemple .env
chmod 600 .env
nano .env     # remplis MOT_DE_PASSE_SERVEUR, MOT_DE_PASSE_ADMIN (et DISCORD_WEBHOOK_URL pour le pont)
```

Pour les mots de passe, utilise seulement des lettres sans accent, des chiffres
et `- _ .` (par exemple quatre mots séparés par des tirets). C'est le plus sûr
pour Docker et pour le fichier de configuration de Mumble.

### 4.4 Ouvrir les ports : DEUX endroits chez Oracle

Chez Oracle, une connexion venant d'Internet passe **deux barrières** :
1. le pare-feu du **réseau** Oracle (la « Security List » du sous-réseau, ou un
   « NSG ») ;
2. **puis** le pare-feu **de la machine** Ubuntu, déjà réglé pour tout refuser
   sauf SSH.

C'est ce qu'explique Oracle dans
[Enabling network traffic to Ubuntu images in OCI](https://blogs.oracle.com/developers/post/enabling-network-traffic-to-ubuntu-images-in-oracle-cloud-infrastructure)
(Martin Bach, blog Oracle, 4/07/2022 : un article ancien, mais c'est la source
officielle trouvée).

**Barrière 1 : la Security List (dans la console web d'Oracle).**
Page de l'instance > le sous-réseau (« Subnet ») > **Security Lists** > la
liste par défaut > **Add Ingress Rules**. Ajoute deux règles :

| Source CIDR | Protocole | Port de destination |
|---|---|---|
| `0.0.0.0/0` | TCP | `64738` |
| `0.0.0.0/0` | UDP | `64738` |

**Barrière 2 : le pare-feu de la machine.** Oracle déconseille UFW sur ses
images Ubuntu (même article). On modifie le fichier `/etc/iptables/rules.v4` :

```sh
sudo nano /etc/iptables/rules.v4
```

Trouve la ligne qui autorise SSH (elle contient `--dport 22 -j ACCEPT`).
**Juste en dessous** (surtout pas tout en bas du fichier : une règle « REJECT »
placée avant bloquerait tout), ajoute :

```text
-A INPUT -p tcp -m state --state NEW -m tcp --dport 64738 -j ACCEPT
-A INPUT -p udp -m udp --dport 64738 -j ACCEPT
```

La ligne TCP vient de l'article d'Oracle (avec notre port). La ligne UDP est
écrite sur le même modèle : **elle n'est pas dans l'article**. Puis applique :

```sh
sudo iptables-restore < /etc/iptables/rules.v4
```

Remarque : Docker ajoute ses propres règles de pare-feu pour les ports qu'il
publie. Il est donc possible que la barrière 2 ne bloque pas Mumble. On la
règle quand même, c'est sans risque (**non vérifié** sur une vraie machine
Oracle).

### 4.5 Lancer le serveur

```sh
docker compose up -d mumble-server   # le serveur seul
docker compose ps                    # « healthy » au bout de quelques secondes
docker compose logs mumble-server    # le journal du démarrage
```

Dans le journal, tu dois voir les réglages appliqués. Les mots de passe y sont
masqués par des `*********` (`entrypoint.sh:17-24` et `:110-111`), puis on lit
« Successfully configured superuser password » (`entrypoint.sh:220-224`).

Si un réglage est mal écrit, l'image refuse de démarrer avec « Unable to find
config corresponding to variable » (README de l'image, lignes 174-180).

Quand le dossier `pont-discord/` est là : `docker compose up -d` lance tout
(voir §4.7 pour l'empreinte).

### 4.6 Premier test de connexion

1. Dans le client (Mumble officiel, ou Fancy Mumble), ajoute un serveur :
   adresse = **IP publique**, port = **64738**, pseudo = le tien.
2. À la première connexion, le client montre le **certificat** du serveur et
   demande si on lui fait confiance : accepte. Mumble crée ce certificat tout
   seul au premier démarrage et le range **dans sa base de données**
   (`Cert.cpp:181-184`). Il ne changera que si la base est perdue : c'est pour
   ça qu'on la sauvegarde (§6).
3. Le client demande le **mot de passe du serveur** : celui de `.env`.

**Le compte administrateur.** Il s'appelle **SuperUser**, et son mot de passe
est `MOT_DE_PASSE_ADMIN` dans `.env`. L'image le réapplique à chaque
démarrage (`entrypoint.sh:220-224`, README de l'image, ligne 170). Pour le
changer : modifie `.env`, puis `docker compose up -d`. Pour administrer,
connecte-toi avec le pseudo `SuperUser` et ce mot de passe. Pour discuter
normalement, reconnecte-toi avec ton pseudo.

**Donner les droits d'admin à un pote** (déplacer, exclure, créer des
salons…) : connecté en SuperUser, ajoute-le au groupe **`admin`** du salon
racine (clic droit sur le salon racine > Modifier > Groupes). Par défaut, ce
groupe a le droit « Write » partout (`ServerDB.cpp:1044-1051`).

### 4.7 Le pont Discord et l'empreinte du serveur

1. Crée le webhook Discord (voir `pont-discord/README.md`, §1) et colle son
   adresse dans `.env` (`DISCORD_WEBHOOK_URL`).
2. `docker compose up -d` (le pont attend que le serveur soit « healthy »).
3. Au premier contact, le pont écrit l'**empreinte SHA-256** du certificat du
   serveur dans son journal :
   ```sh
   docker compose logs pont-discord | grep -i empreinte
   ```
4. Pour vérifier qu'il s'agit bien de **notre** serveur, calcule l'empreinte
   depuis la machine elle-même. Les deux valeurs doivent être identiques (aux
   « : » près) :
   ```sh
   echo | openssl s_client -connect 127.0.0.1:64738 2>/dev/null | openssl x509 -noout -fingerprint -sha256
   ```
5. Recopie-la dans `.env` (`MUMBLE_CERT_FINGERPRINT=...`), puis
   `docker compose up -d`. Le pont refusera désormais tout autre certificat
   (`pont-discord/README.md`, « Sécurité »).

Le certificat **du robot** (son identité sur Mumble) est gardé dans le volume
`pont-discord-donnees`. Pour réserver son pseudo, le SuperUser peut
l'enregistrer (clic droit sur le robot > Enregistrer).

### 4.8 Enregistrer les pseudos : chacun le fait lui-même

« Enregistrer » un pseudo le réserve : personne d'autre ne pourra le prendre,
et le client sera reconnu à chaque connexion.

* Sur mumble-server, **chacun peut s'enregistrer lui-même**. À la création du
  serveur, Mumble donne au groupe `all` (tout le monde) le droit
  **Self-register** sur le salon racine (`ServerDB.cpp:1062-1069`, Mumble
  1.5.939). Il n'y a donc rien à régler.
* Dans le client Mumble : **clic droit sur son propre nom > Enregistrer**
  (« Register » en anglais). Dans le client Fancy Mumble : **à vérifier**.
* L'enregistrement est lié au **certificat du client**, créé automatiquement
  sur le PC de chacun. Si un pote réinstalle Windows sans avoir exporté son
  certificat (assistant de certificat du client Mumble), il perd l'accès à son
  pseudo. Le SuperUser peut alors supprimer l'ancien enregistrement : menu
  Serveur > Utilisateurs enregistrés (nom du menu à vérifier dans ta langue).

---

## 5. Sécurité minimale

* **Mises à jour automatiques du système** : vérifie qu'elles sont actives
  (réponds « Oui ») :
  ```sh
  sudo apt install -y unattended-upgrades
  sudo dpkg-reconfigure -plow unattended-upgrades
  ```
* **SSH par clé seulement** : c'est le cas avec la clé créée au §4.1. Ne crée
  pas de mot de passe pour SSH, et garde la clé privée hors de tout dossier
  partagé.
* **Mot de passe du serveur obligatoire** : `docker compose` refuse de démarrer
  si `MOT_DE_PASSE_SERVEUR` ou `MOT_DE_PASSE_ADMIN` est vide. Le mot de passe du
  serveur et celui du SuperUser doivent être **différents**.
* **Ne jamais publier le fichier `.env`** : ni sur GitHub, ni sur Discord, ni
  en capture d'écran. Git l'ignore déjà. L'URL du webhook Discord est aussi un
  secret : qui la connaît peut écrire dans ton salon.
* Le mot de passe du serveur est aussi écrit, en clair, dans le fichier de
  configuration que l'image régénère à chaque démarrage dans le volume
  (`/data/mumble_server_config.ini`, `entrypoint.sh:15` et `:118`). Seul
  l'administrateur de la machine y a accès. Les sauvegardes ne le contiennent
  pas.
* Ne donne le mot de passe SuperUser à personne : pour un co-admin, utilise le
  groupe `admin` (§4.6).

---

## 6. Sauvegardes et restauration

### Ce que mumble-server garde

Tout est dans **une seule base SQLite**, `/data/mumble-server.sqlite`
(`entrypoint.sh:181`), dans le volume Docker `mumble-donnees`. Elle contient :
* les comptes enregistrés ;
* les salons, les droits (ACL) et les groupes ;
* les bannissements ;
* et le **certificat + la clé du serveur**, son identité pour tous les clients
  (`Cert.cpp:181-184`).

Le reste du volume est régénéré à chaque démarrage : c'est le fichier de
configuration fabriqué à partir des variables (`entrypoint.sh:132-134`).

À savoir : mumble-server **ne garde pas d'historique du chat**. Il n'existe pas
de réglage pour ça dans `mumble-server.ini`. Le réglage `logdays` concerne le
journal technique du serveur, pas les messages (`mumble-server.ini:220-224`).

### Sauvegarde quotidienne

`sauvegarde.sh` copie la base **à chaud**, avec la commande `.backup` de
SQLite, lancée dans le conteneur : l'image contient l'outil `sqlite3`
(`Dockerfile:15` de l'image). Le serveur **continue de tourner** et personne
n'est déconnecté. Le script vérifie ensuite la copie (intégrité de la base,
présence du certificat et de la clé). Il la range dans
`~/sauvegardes-mumble/mumble-AAAA-MM-JJ_HHMMSS.tar.gz`, puis efface les
archives de plus de **14 jours**.

```sh
./sauvegarde.sh --simulation    # montre ce qui serait fait, sans rien toucher
./sauvegarde.sh                 # sauvegarde maintenant
```

Tous les jours à 5 h : `crontab -e`, puis ajoute cette ligne (adapte le chemin) :

```text
0 5 * * * /home/ubuntu/fancy-mumble/deploiement/sauvegarde.sh >> /home/ubuntu/sauvegarde-mumble.log 2>&1
```

**Copie les sauvegardes hors de la machine**, par exemple chaque semaine depuis
ton PC (si Oracle reprend la machine, les sauvegardes restées dessus
disparaissent avec elle) :

```sh
scp -i chemin/vers/la-cle-privee.key -r ubuntu@ADRESSE_IP:sauvegardes-mumble .
```

Le certificat du **robot Discord** (volume `pont-discord-donnees`) n'est pas
sauvegardé. S'il est perdu, le robot s'en refait un tout seul. Il faudra
seulement le réenregistrer, s'il l'était.

### Restauration

```sh
./restauration.sh --simulation --derniere   # voir ce qui serait fait
./restauration.sh --derniere                # restaurer la plus récente (demande « OUI »)
./restauration.sh ~/sauvegardes-mumble/mumble-2026-12-08_050001.tar.gz
```

Ce que fait le script, dans l'ordre :
1. il vérifie l'archive ;
2. il arrête les conteneurs ;
3. il copie la base actuelle dans `avant-restauration-....tar.gz`. Cette copie
   n'est pas effacée par la rotation : supprime-la à la main quand tout va bien ;
4. il extrait la base de l'archive **à côté** de l'actuelle et la vérifie ;
5. seulement ensuite, il remplace la base, puis relance ce qui tournait.

Une archive abîmée ne détruit donc rien.

**Déménager le serveur** (nouvelle machine, plan B) : installe Docker (§4.3),
copie `deploiement/` **avec** `.env`, copie une archive, puis lance
`./restauration.sh --oui chemin/archive.tar.gz`. Le certificat revient avec la
base : les clients ne voient pas d'alerte, ils changent seulement l'adresse.

---

## 7. Mettre à jour

**Le système** : automatique (§5). De temps en temps : `sudo apt update && sudo apt upgrade -y`.

**mumble-server** : la version est figée exprès (`v1.5.939`), pour ne pas subir
une mise à jour surprise. Les étiquettes `vX.Y.Z` correspondent aux versions
stables de Mumble (README de l'image, lignes 72-73). La liste est sur
[hub.docker.com/r/mumblevoip/mumble-server/tags](https://hub.docker.com/r/mumblevoip/mumble-server/tags).
Pour passer à une nouvelle version, par exemple une future `v1.5.950` :

```sh
./sauvegarde.sh                                                     # d'abord !
echo 'MUMBLE_IMAGE=mumblevoip/mumble-server:v1.5.950' >> .env
docker compose pull mumble-server && docker compose up -d
docker compose logs --tail 50 mumble-server                         # vérifier
```

En cas de souci : remets l'ancienne version dans `.env`, puis
`./restauration.sh --derniere`. Revenir en arrière **sans** restaurer n'est pas
garanti, car une nouvelle version peut transformer la base. C'est encore plus
vrai pour un passage en 1.6.

**Le pont Discord** : `docker compose build pont-discord && docker compose up -d`.

**Changer un réglage** (nombre de places, message d'accueil…) : modifie
`docker-compose.yml` (ou `.env`), puis `docker compose up -d`. Le conteneur est
recréé avec les nouvelles valeurs, et la base est conservée.

---

## 8. Compatibilité des clients

* **Client Mumble officiel** : c'est le client natif de ce serveur, tout
  fonctionne.
* **Client Fancy Mumble** : il est fait pour fonctionner avec un serveur Mumble
  ordinaire. Ses fonctions en plus passent alors par un relais entre clients
  (« PluginDataTransmission ») quand c'est possible, et le reste n'est pas
  disponible. La documentation de Starling cite l'indicateur « en train
  d'écrire », le visionnage synchronisé, la négociation du partage d'écran
  (directement entre clients) et l'échange de clés du chat chiffré
  (`docs/PROTOCOL-COMPATIBILITY.md:135-138` et `:301-304` du dépôt
  Fancy-Mumble/starling). Ce qui **ne marchera pas** sans serveur Fancy :
  l'historique gardé par le serveur, le partage de fichiers par le serveur, les
  invitations, etc.
* Le **pont Discord** a été testé par son auteur contre mumble-server 1.5.517
  (`pont-discord/README.md`, « Limites connues »).

**Tout cela reste à tester en vrai** (voir la liste ci-dessous).

---

## 9. Liste de vérifications à faire avec les potes

- [ ] `docker compose ps` affiche `mumble-server` en « healthy ».
- [ ] Connexion en `SuperUser` avec `MOT_DE_PASSE_ADMIN`.
- [ ] Un pote se connecte depuis **chez lui** (pas depuis le même réseau que
      la machine) avec le **client Mumble officiel**.
- [ ] Un pote se connecte avec le **client Fancy Mumble**.
- [ ] Sans le mot de passe du serveur, la connexion est **refusée**.
- [ ] La voix passe dans les deux sens, sans écho ni coupure. Dans les
      statistiques du client, la voix passe en **UDP** (pas « TCP tunnel »).
- [ ] Le ping affiché par le client pendant une partie (Valorant…) est
      correct pour tout le monde.
- [ ] Le message d'accueil s'affiche, avec les accents corrects.
- [ ] Chacun **enregistre son pseudo** lui-même (§4.8), et un autre ne peut
      plus le prendre.
- [ ] Le chat texte marche (HTML simple : gras, liens).
- [ ] Le pont Discord annonce un appel qui commence, une arrivée, la fin de
      l'appel et un message texte. L'empreinte est recopiée dans `.env` (§4.7).
- [ ] Fonctions Fancy entre deux clients Fancy (indicateur d'écriture, partage
      d'écran…) : qu'est-ce qui marche vraiment ?
- [ ] `./sauvegarde.sh` crée une archive pendant que des potes parlent, sans
      les couper. Une restauration d'essai fonctionne, et les clients ne voient
      **pas** d'alerte de certificat ensuite.
- [ ] Après `sudo reboot` de la machine, le serveur et le pont reviennent tout
      seuls.
- [ ] Mémoire réelle utilisée (`docker stats --no-stream`) : bien en dessous
      des 256 Mo prévus dans `docker-compose.yml` ?
- [ ] Une semaine plus tard : Oracle n'a pas envoyé d'avertissement de machine
      « inactive ».

---

## 10. Ce qui n'a pas pu être vérifié

* Rien n'a été lancé : aucun Docker en état de marche n'était disponible pour
  préparer ces fichiers. Le fichier compose a été validé par
  `docker compose config`. Les scripts ont été testés avec un faux « docker »
  et un faux « sqlite3 », sur une vraie base SQLite de test.
* La limite mémoire de 256 Mo est une estimation prudente, non mesurée.
* Les noms exacts des menus en français dans le client Mumble et dans Fancy
  Mumble (enregistrer, utilisateurs enregistrés, groupes).
* La page « known issues » d'Oracle sur UFW n'a pas pu être consultée.
* Les identifiants techniques des régions françaises d'Oracle, leur nombre de
  « domaines » et la disponibilité réelle de machines ARM : non vérifiés.
