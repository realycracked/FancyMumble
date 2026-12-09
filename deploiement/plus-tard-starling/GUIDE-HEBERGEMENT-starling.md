# Héberger le serveur vocal des potes

Ce guide explique comment faire tourner notre serveur vocal (Starling, un
serveur Mumble) 24 h/24, gratuitement si possible. Pas besoin d'être
informaticien : on copie les commandes une par une.

Vérifications sur Internet faites le **8 décembre 2026**. Les offres gratuites
changent souvent (Oracle a réduit la sienne en juin 2026) : relis les pages
citées avant de te lancer.

Les références du type `docs/STORAGE.md:120` renvoient au code source de
Starling (dépôt Fancy-Mumble/starling, lu le 8 décembre 2026).

---

## 1. Deux façons d'héberger

| | Serveur en ligne gratuit (Oracle Cloud) | PC chez l'un de nous |
|---|---|---|
| **Prix** | 0 € si on reste dans l'offre « Always Free ». Une carte bancaire est demandée à l'inscription. | 0 € de plus, mais l'électricité d'un PC allumé jour et nuit se paie. |
| **Ce qui doit rester allumé** | Rien chez nous : la machine est dans un centre de données d'Oracle. | Le PC et la box, tout le temps. Si le PC s'éteint, redémarre pour une mise à jour Windows ou si quelqu'un joue dessus et le fait planter : plus de serveur. |
| **Fiabilité** | Bonne quand ça tourne. **Risques connus** : Oracle peut reprendre une machine gratuite jugée « inactive » (voir §3), et il est parfois impossible d'obtenir une machine (« Out of host capacity »). | Dépend du PC, de la box et des coupures. |
| **Ouverture de port** | À faire à **deux endroits** chez Oracle (voir §4.4). Pas de box à configurer. | Il faut rediriger le port 64738 (TCP et UDP) dans la box vers le PC. Certaines connexions partagent leur adresse IPv4 avec d'autres clients (souvent en 4G/5G, parfois en fibre) : la redirection est alors impossible sans le demander au fournisseur d'accès. |
| **Sécurité** | Machine séparée de nos PC. Il faut la tenir à jour (c'est automatique, voir §5). | Le serveur ouvre un port de **ton** réseau domestique, et tes potes connaissent ton adresse IP personnelle. |
| **Latence (joueurs en France)** | Faible si la machine est dans une région française (Paris ou Marseille). | Très faible pour celui qui héberge, faible pour les autres. Il faut aussi un débit montant correct (voir le calcul juste après). |

**Le débit nécessaire est petit.** La voix utilise 72 000 bit/s par personne qui
parle (`starling.example.toml:50-52`). Dans le pire cas (5 personnes qui parlent
toutes en même temps, chacune entendue par les 4 autres), le serveur envoie
5 × 4 × 72 kbit/s ≈ 1,4 Mbit/s. N'importe quelle fibre et n'importe quel
serveur en ligne suffisent.

### Notre recommandation

1. **Essayer d'abord Oracle Cloud « Always Free »**, région **Paris** ou
   **Marseille**, avec une machine **Ampere A1** (processeur ARM). L'image de
   Starling existe pour ARM (amd64 et arm64 publiés,
   `.github/workflows/docker.yml:12-17`, vérifié sur le registre le 8/12/2026).
2. **Si Oracle refuse de créer la machine pendant plusieurs jours**, ou si on
   ne veut pas vivre avec le risque de récupération : prendre un petit serveur
   payant (plan B, §3). Partagé entre 5, cela fait moins de 1 € par personne et
   par mois.
3. **Le PC chez l'un de nous** est très bien pour **tester** une soirée, mais
   pas pour du 24 h/24.

Dans tous les cas : **des sauvegardes copiées hors de la machine** (§6).

---

## 2. Ce qu'on installe

* **Starling**, le serveur vocal, dans un conteneur Docker. On utilise l'image
  publiée par l'équipe Fancy Mumble, `ghcr.io/fancy-mumble/starling`
  (`README.md:55`, `docs/RELEASING.md:89-102`), en version **0.2.21** (la
  dernière version publiée le 8/12/2026 ; le code source était déjà en 0.2.22,
  mais l'image 0.2.22 n'était pas encore sortie).
* **Le pont Discord** (`pont-discord`), un petit programme écrit à part qui
  annonce sur Discord ce qui se passe sur le serveur vocal. Tant que son dossier
  `pont-discord/` n'existe pas, démarre seulement le serveur :
  `docker compose up -d starling`.

Ports ouverts sur Internet, **et seulement ceux-là** :

| Port | Pourquoi |
|---|---|
| **64738 / TCP** | Connexion des clients, chiffrée (TLS) : contrôle, salons, chat (`docs/ARCHITECTURE.md:138-141`). |
| **64738 / UDP** | La voix. Même numéro obligatoire : un client Mumble envoie sa voix sur le port où il s'est connecté (`docker-compose.yml` de Starling, lignes 149-156). Sans UDP, la voix passe quand même par le TCP, en moins fluide (`docs/ARCHITECTURE.md:151-154`). |
| 22 / TCP | Seulement pour administrer la machine en SSH (ouvert par défaut chez Oracle). |

Volontairement **fermés** pour la v1 (voir §9, « Options ») : le partage de
fichiers (HTTP non chiffré, port en plus), le relais de partage d'écran (UDP en
plus), les documents partagés « live-doc » (64740/TCP, `Dockerfile:94-101`) et
l'interface d'administration web (8081, réservée à la machine elle-même par
conception, `docs/CONFIGURATION.md:282-287`).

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
| **Google Cloud e2-micro** | Gratuit, **mais uniquement aux États-Unis** (Oregon, Iowa, Caroline du Sud), avec **1 Go de trafic sortant gratuit par mois** ([Google](https://docs.cloud.google.com/free/docs/free-cloud-features.md.txt)) | **À éviter** : la latence depuis l'Europe est plus forte (non mesurée), et 1 Go part vite. Une soirée de 3 h à 5 dépasse déjà quelques centaines de Mo (notre calcul). |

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
   laisse de la place, et c'est bien assez).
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
nano .env        # remplis MOT_DE_PASSE_SERVEUR (et DISCORD_WEBHOOK_URL si tu as le pont)
```

### 4.4 Ouvrir les ports : DEUX endroits chez Oracle

Chez Oracle, une connexion venant d'Internet passe **deux barrières** : le
pare-feu du **réseau** Oracle (la « Security List » du sous-réseau, ou un
« NSG »), **puis** le pare-feu **de la machine** Ubuntu, déjà réglé pour tout
refuser sauf SSH. C'est ce qu'explique Oracle dans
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
publie. Il est donc possible que la barrière 2 ne bloque pas Starling. On la
règle quand même, c'est sans risque (**non vérifié** sur une vraie machine
Oracle).

### 4.5 Lancer le serveur

```sh
docker compose up -d starling     # le serveur seul
docker compose ps                 # « healthy » au bout de quelques secondes
```

Quand le dossier `pont-discord/` est là : `docker compose up -d` (lance tout).

En cas de problème : `docker compose logs starling`. Une faute de frappe dans
`starling.toml` est signalée clairement : Starling refuse les clés inconnues
(`docs/CONFIGURATION.md:79-80`).

### 4.6 Récupérer le mot de passe administrateur (SuperUser)

Au tout premier démarrage, Starling crée le compte administrateur
**SuperUser** et génère son mot de passe une seule fois (`README.md:36-49`).

Attention, différence avec le README : la belle bannière « FIRST START » ne
s'affiche que si Starling démarre **sans** fichier de configuration
(`crates/starling/src/compose.rs:68-75`, `docs/RELEASING.md:77-82`). Avec
Docker, on lui en donne un. Le mot de passe est alors écrit **dans le journal**
par le service des comptes, sur une ligne « superuser account created; this
password is shown once and cannot be recovered »
(`crates/services/userdata/src/lib.rs:708-723`). Pour le retrouver :

```sh
docker compose logs starling | grep -i superuser
```

Note-le dans un gestionnaire de mots de passe. Il reste visible dans le journal
Docker tant que celui-ci n'a pas tourné (3 fichiers de 10 Mo au maximum).

**Mot de passe perdu, ou pour en choisir un autre** (`crates/starling/src/superuser.rs`) :

```sh
docker compose stop starling
docker compose run --rm --no-deps starling set-superuser-password 'NouveauMotDePasse' \
    --config /run/starling-config/starling.toml
docker compose start starling
```

(On arrête le serveur avant, car il garde les comptes en mémoire,
`docs/SERVICES.md:398-400`.)

### 4.7 Premier test de connexion

1. Dans le client (Fancy Mumble, ou Mumble officiel), ajoute un serveur :
   adresse = **IP publique**, port = **64738**, pseudo = le tien.
2. À la première connexion, le client montre le **certificat** du serveur et
   demande si on lui fait confiance : accepte. Il ne le redemandera plus, sauf
   si le certificat change, c'est-à-dire si les données du serveur ont été
   perdues (`README.md:82-88`).
3. Le client demande le **mot de passe du serveur** : celui de `.env`.
4. Pour administrer, connecte-toi une fois avec le pseudo **SuperUser** et son
   mot de passe. Le SuperUser **ne peut pas parler**, c'est voulu
   (`crates/proto/fancy/src/perm.rs:167`) : pour discuter, reconnecte-toi avec
   ton pseudo.

### 4.8 Enregistrer les pseudos

« Enregistrer » un pseudo le réserve : personne d'autre ne pourra le prendre.
Ce n'est pas un réglage du fichier de configuration, mais un **droit**.

* Par défaut, un utilisateur ordinaire **ne peut pas** s'enregistrer lui-même :
  le droit « Self-register » ne fait pas partie des droits de base
  (`crates/proto/fancy/src/perm.rs:119-127`).
* Le SuperUser (ou un admin, c'est-à-dire quelqu'un qui a le droit « Write »
  sur le salon racine) peut enregistrer chaque pote : clic droit sur son nom,
  puis « Enregistrer ». Le pote doit avoir un certificat, ce que le client crée
  tout seul (`docs/GAP-ANALYSIS.md:209-211`, `:381-385`).
* Ou bien, une fois pour toutes : dans les droits (ACL) du salon racine,
  ajouter pour le groupe `all` le droit **Self-register**. Chacun peut alors
  s'enregistrer lui-même (`perm.rs:68`).

Où se trouvent ces menus dans le client Fancy Mumble : **à tester**.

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
* **Mot de passe du serveur obligatoire** : `demarrage.sh` refuse de lancer
  Starling si `MOT_DE_PASSE_SERVEUR` est vide ou fait moins de 10 caractères.
  Un serveur avec mot de passe n'apparaît jamais dans la liste publique des
  serveurs Mumble (`starling.example.toml:38-40`).
* **Ne jamais publier le fichier `.env`** : ni sur GitHub, ni sur Discord, ni
  en capture d'écran. Git l'ignore déjà. L'URL du webhook Discord est aussi un
  secret : qui la connaît peut écrire dans ton salon.
* Ne donne le compte SuperUser à personne. Pour un co-admin, donne-lui le droit
  « Write » sur le salon racine.

---

## 6. Sauvegardes et restauration

### Ce que Starling garde

Tout est dans **un seul volume Docker**, `starling-donnees` (monté sur
`/var/lib/starling`). « Sauvegarde ce dossier et tu as sauvegardé le serveur »
(`starling.example.toml:220-223`, `Dockerfile:64-68`) :

* **une base SQLite par service** (`userdata.db` pour les comptes,
  `metadata.db` pour les salons, `permissions.db`, `text.db` pour
  l'historique du chat, `moderation.db` pour les bannissements, etc. ;
  `crates/runtime/src/serve.rs:172-176`, `examples/reference.toml:371-373`) ;
* le **certificat et la clé du serveur**, `cert.pem` et `key.pem`
  (`crates/gateway/src/certs.rs:49-55`). C'est **l'identité du serveur** : si
  on les perd, tous les clients voient une alerte, la même qu'une attaque
  (`docker-compose.yml` de Starling, lignes 460-463) ;
* des **clés internes**, dont `pchat-at-rest.key`, à sauvegarder **avec** les
  bases (`docs/CONFIGURATION.md:540-550`) ;
* les fichiers partagés, dans `files/` (vide tant que le partage est coupé ;
  `crates/services/files/src/lib.rs:1416`).

Le sous-dossier `run/` ne contient que des « sockets » temporaires : il n'est
pas sauvegardé.

### Sauvegarde quotidienne

`sauvegarde.sh` arrête le serveur quelques secondes (copier une base SQLite qui
travaille peut l'abîmer), copie le volume dans une archive datée
`~/sauvegardes-starling/starling-AAAA-MM-JJ_HHMMSS.tar.gz`, relance le serveur,
vérifie l'archive, puis efface les archives de plus de **14 jours**.

```sh
./sauvegarde.sh --simulation    # montre ce qui serait fait, sans rien toucher
./sauvegarde.sh                 # sauvegarde maintenant
```

Tous les jours à 5 h : `crontab -e`, puis ajoute cette ligne (adapte le chemin) :

```text
0 5 * * * /home/ubuntu/fancy-mumble/deploiement/sauvegarde.sh >> /home/ubuntu/sauvegarde-starling.log 2>&1
```

**Copie les sauvegardes hors de la machine**, par exemple chaque semaine depuis
ton PC (si Oracle reprend la machine, les sauvegardes restées dessus
disparaissent avec elle) :

```sh
scp -i chemin/vers/la-cle-privee.key -r ubuntu@ADRESSE_IP:sauvegardes-starling .
```

### Restauration

```sh
./restauration.sh --simulation --derniere   # voir ce qui serait fait
./restauration.sh --derniere                # restaurer la plus récente (demande « OUI »)
./restauration.sh ~/sauvegardes-starling/starling-2026-12-08_050001.tar.gz
```

Le script vérifie l'archive, copie d'abord l'état actuel dans
`avant-restauration-....tar.gz` (non effacé par la rotation : à supprimer à la
main quand tout va bien), remplace les données, puis relance ce qui tournait.

**Déménager le serveur** (nouvelle machine, plan B) : installe Docker (§4.3),
copie `deploiement/` **avec** `.env`, copie une archive, puis lance
`./restauration.sh --oui chemin/archive.tar.gz`. Le certificat revient avec
l'archive : les clients ne voient pas d'alerte, ils changent seulement
l'adresse.

---

## 7. Mettre à jour

**Le système** : automatique (§5). De temps en temps : `sudo apt update && sudo apt upgrade -y`.

**Starling** : la version est figée exprès (0.2.21), pour ne pas subir une
mise à jour surprise. Les versions publiées sont listées sur
[github.com/Fancy-Mumble/starling/releases](https://github.com/Fancy-Mumble/starling/releases)
(étiquettes d'image `X.Y.Z`, `docs/RELEASING.md:95-102`). Pour passer à une
nouvelle version, par exemple 0.2.22 :

```sh
./sauvegarde.sh                                                  # d'abord !
echo 'STARLING_IMAGE=ghcr.io/fancy-mumble/starling:0.2.22' >> .env
docker compose pull starling && docker compose up -d
docker compose logs --tail 50 starling                           # vérifier
```

En cas de souci : remets l'ancienne version dans `.env`, puis
`./restauration.sh --derniere`. (Revenir en arrière **sans** restaurer n'est
pas garanti : une nouvelle version peut modifier les bases.)

**Le pont Discord** : `docker compose build pont-discord && docker compose up -d`.

**Après une modification de `starling.toml`** :
`docker compose up -d --force-recreate starling`. Attention : un réglage changé
depuis l'interface d'administration du client « gagne » ensuite sur le fichier
(`docs/CONFIGURATION.md:120-132`).

---

## 8. Compatibilité avec le client Mumble officiel

Ce que dit `docs/PROTOCOL-COMPATIBILITY.md` :

* **Il peut se connecter.** La règle n° 1 du projet est de ne jamais casser un
  client Mumble natif (ligne 5). Un client qui ne parle pas le langage « Fancy »
  est traité comme un client Mumble ordinaire (lignes 135-138), et la
  compatibilité avec Mumble officiel est déclarée « intacte » (lignes 301-306).
  Un client Mumble 1.5 ne négocie rien, reçoit le protocole Mumble classique,
  et la voix est « compatible au bit près » (`docs/PROTOCOL-REDESIGN.md:148-155`).
  Le chiffrement s'adapte : TLS 1.2 et l'ancien chiffrement de la voix pour un
  client officiel, des primitives modernes pour Fancy (`docs/PORTING-PLAN.md:128-141`).
* **Ce qu'il perd** : tout ce qui est propre à Fancy (historique du chat,
  réactions, partage d'écran, fichiers, invitations, etc.). Il voit les
  salons, parle, écoute et écrit dans le chat comme sur un serveur Mumble
  classique.

**Point d'attention sur le client Fancy lui-même.** Le même document dit
qu'entre le client Fancy et Starling, les messages « Fancy » utilisent encore
des formats internes différents. Tant que l'étape de migration « M2c » n'est
pas terminée, ce trafic « se corrompt ou disparaît, message par message »,
sans rien dans les journaux (lignes 184-190 ; état de M2c :
`docs/PROTOCOL-MIGRATION.md:157`, « le codec est le reste »). La voix et les
fonctions Mumble classiques ne sont pas concernées.

**Tout cela reste à tester en vrai**, avec le client officiel ET avec notre
client Fancy (voir la liste ci-dessous).

---

## 9. Options (plus tard)

* **Partage de fichiers** : décommente la version « activée » de
  `[services.files]` dans `starling.toml`, ouvre **64739/TCP** (Security List,
  pare-feu de la machine, et la ligne correspondante dans
  `docker-compose.yml`), et remets `allow_voice_messages = true`. Ce port est
  en **HTTP non chiffré** : les liens sont signés et expirent (15 minutes par
  défaut), mais le contenu passe en clair (`starling.example.toml:119-154`).
* **Partage d'écran avec relais** : `public_url = "IP:64740"` et
  `media_port = "64740"` dans `[services.screenshare]`, et ouvrir **64740/UDP**
  (`starling.example.toml:157-170`). Non testé.

---

## 10. Liste de vérifications à faire avec les potes

- [ ] `docker compose ps` affiche `starling` en « healthy ».
- [ ] Le mot de passe SuperUser a été retrouvé et rangé (§4.6).
- [ ] Un pote se connecte depuis **chez lui** (pas depuis le même réseau que
      la machine) avec le **client Fancy Mumble**.
- [ ] Un pote se connecte avec le **client Mumble officiel**.
- [ ] Sans le mot de passe du serveur, la connexion est **refusée**.
- [ ] La voix passe dans les deux sens, sans écho ni coupure. Dans les
      statistiques du client, la voix passe en **UDP** (pas « TCP tunnel »).
- [ ] Le ping affiché par le client pendant une partie (Valorant…) est
      correct pour tout le monde.
- [ ] Le chat texte marche, et l'historique réapparaît après une reconnexion
      (client Fancy).
- [ ] Les pseudos s'enregistrent (§4.8), et un autre ne peut plus prendre le
      tien.
- [ ] Le message d'accueil s'affiche, avec les accents corrects.
- [ ] Le pont Discord poste bien ses annonces.
- [ ] `./sauvegarde.sh` crée une archive ; une restauration d'essai fonctionne
      (les clients ne voient **pas** d'alerte de certificat ensuite).
- [ ] Après `sudo reboot` de la machine, le serveur revient tout seul.
- [ ] Mémoire réelle utilisée (`docker stats --no-stream`) : bien en dessous
      des 512 Mo prévus dans `docker-compose.yml` ?
- [ ] Une semaine plus tard : Oracle n'a pas envoyé d'avertissement de machine
      « inactive ».

---

## 11. Ce qui n'a pas pu être vérifié

* Rien n'a été lancé : il n'y avait pas de Docker en état de marche pour
  préparer ces fichiers. Le fichier compose a été validé par
  `docker compose config`, et les scripts ont été testés avec un faux
  « docker ».
* La consommation mémoire de Starling n'est pas mesurée, ni par nous ni par ses
  auteurs (`docs/RELIABILITY.md:36-38`, `:86`). La limite de 512 Mo est une
  estimation prudente.
* La page « known issues » d'Oracle sur UFW n'a pas pu être consultée.
* Les identifiants techniques des régions françaises d'Oracle, leur nombre de
  « domaines » et la disponibilité réelle de machines ARM : non vérifiés.
