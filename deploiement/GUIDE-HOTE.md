# Guide de l'hôte : héberger le serveur depuis son PC

Pour celui ou celle qui héberge le serveur (l'hôte principal, ou un secours).
Normalement, l'appli fait tout : elle lance le serveur, ouvre le port de la box par UPnP, puis
le referme quand tu quittes. Ce guide sert si l'appli affiche un message d'erreur.

> Les noms de menus changent selon le modèle de box et sa version. Si un menu ne correspond pas
> exactement, cherche « Gestion des ports », « NAT/PAT » ou « Redirection de ports ».
> *(À vérifier sur une vraie box par l'hôte principal, puis corriger ce guide.)*

## 1. Installer le serveur Mumble officiel (une seule fois)

- **Windows** : télécharge `mumble_server-1.5.939.x64.exe` sur la page officielle des versions
  de Mumble (github.com/mumble-voip/mumble/releases), puis installe-le. L'appli le retrouve toute
  seule. Pas besoin de le lancer toi-même.
- **Linux** : `sudo apt install mumble-server` (Debian, Ubuntu).

## 2. « Ta box refuse l'ouverture automatique »

L'UPnP est coupé sur ta box. Tu as deux solutions : l'activer, ou ouvrir le port à la main.

### Livebox (Orange)

1. Ouvre http://192.168.1.1 et connecte-toi (le mot de passe est sous la box).
2. **Activer l'UPnP** : menu Réseau, puis UPnP, puis Activer.
3. **Ou bien ouvrir le port à la main** :
   1. menu Réseau, puis DHCP : donne une adresse fixe à ton PC ;
   2. menu Réseau, puis NAT/PAT : crée une règle « Fancy Mumble », port interne 64738,
      port externe 64738, protocole **TCP et UDP**, appareil : ton PC ;
   3. laisse le pare-feu de la box sur « moyen », le réglage d'origine.
4. Ne mets **pas** ton PC en DMZ : ça ouvrirait tous ses ports.

### Freebox (Free)

1. Ouvre http://mafreebox.freebox.fr (Freebox OS).
2. **Activer l'UPnP** : Paramètres de la Freebox (mode avancé), puis UPnP IGD, puis Activer.
3. **Ou bien ouvrir le port à la main** : Paramètres de la Freebox, puis Gestion des ports.
   Ajoute une redirection : IP de destination = ton PC, port 64738, protocole **TCP**. Ajoute
   ensuite la même redirection en **UDP**.

## 3. « Ta connexion ne peut pas héberger (adresse IP partagée) »

### Chez Free

Free partage parfois une même adresse IPv4 entre plusieurs abonnés. Chacun n'a alors qu'une
partie des ports, et le 64738 n'est peut-être pas dans la tienne.

- **Vérifier** : dans Freebox OS, va dans État de la Freebox, puis État Internet. Si la ligne
  IPv4 n'indique pas tous les ports (de 0 à 65535), ton IP est partagée.
- **Réparer** : dans ton Espace Abonné Free, rubrique Ma Freebox, clique sur « Demander une
  adresse IP V4 fixe full-stack ». C'est gratuit. Free te donne la nouvelle adresse et te demande
  de redémarrer la Freebox (Server) environ 30 minutes plus tard. Si l'espace abonné répond que
  ta ligne n'est pas éligible, passe au secours Tailscale ci-dessous.

### Box 4G ou 5G

Les box 4G et 5G sont presque toujours en IP partagée. Pas de réglage possible : utilise
Tailscale, ou laisse héberger un pote équipé d'une box fixe.

### Secours : Tailscale

Tailscale crée un réseau privé entre vos PC (gratuit jusqu'à 6 personnes).

1. Chacun installe Tailscale (tailscale.com/download) et se connecte au **même** réseau Tailscale.
   L'hôte invite les autres depuis la console Tailscale.
2. L'appli de l'hôte voit Tailscale et publie son adresse Tailscale à la place.
3. Message attendu : « Mode Tailscale : seuls les potes qui ont Tailscale pourront se connecter ».

## 4. Sécurité

- Le serveur a toujours un mot de passe. L'appli refuse d'héberger sans.
- Le port n'est ouvert que pendant que tu héberges. Il est refermé quand tu quittes l'appli.
- Si l'appli a planté et que le port est resté ouvert dans la box, il sera nettoyé au prochain
  lancement. Tu peux aussi supprimer à la main la règle « Fancy Mumble » dans la box.
- Ne donne le fichier `groupe.json` qu'aux membres du groupe : il contient le mot de passe et la
  clé DuckDNS.
