# V1 du fork : ce qui marche, ce qui reste

Mise à jour : 8 décembre 2026. Branche `v1` de `realycracked/FancyMumble`.

Base : version publiée **0.4.0-beta.208** de [Fancy Mumble](https://github.com/Fancy-Mumble/FancyMumble)
(30 septembre 2026), licence MIT conservée.

## Architecture retenue

| Élément | Choix | Pourquoi |
|---|---|---|
| Serveur | **mumble-server officiel 1.5.939** (Docker) | Éprouvé, compatible avec le client Mumble officiel. Starling, le serveur de l'équipe Fancy, n'échange pas encore correctement historique et réactions avec le client publié (leur propre documentation, étape « M2c »). Sa configuration est gardée dans `deploiement/plus-tard-starling/`. |
| Client | ce fork | Voix UDP chiffrée, chat, push-to-talk, touches globales, débruitage : déjà présents dans le projet d'origine. |
| Bot | `deploiement/pont-discord/` | Annonce les appels et messages sur Discord ; garde l'historique et envoie à chacun ce qu'il a manqué. |
| Hébergement | serveur gratuit Oracle Cloud | Voir `deploiement/GUIDE-HEBERGEMENT.md`. |

## Testé ici (Ubuntu 24.04, sans carte son)

| Test | Résultat |
|---|---|
| Compilation de l'application en version finale | OK (15 min) |
| Premier démarrage | OK, **en français** par défaut |
| Connexion à un vrai mumble-server 1.5 | OK |
| Fenêtre « Premier contact avec ce serveur » | OK ; empreinte affichée **identique** au certificat réel du serveur |
| Message piégé envoyé par un autre utilisateur (image distante, script, style, lien) | **0 requête** reçue par le serveur espion ; image distante transformée en lien |
| Tests automatiques du certificat (vraies connexions TLS locales) | 28 réussis |
| Tests de l'interface touchés par nos changements | 571 réussis (46 fichiers) |
| Pont Discord | 85 tests réussis, dont 9 contre un vrai mumble-server |
| Audit des dépendances Rust (cargo-deny) | OK |
| `npm audit` | 0 faille grave (restent 1 modérée, 1 faible) |

## Mesures (Linux, écran virtuel, rendu logiciel)

| | Au repos | Connecté |
|---|---|---|
| Mémoire (3 processus) | 336 Mo | 376 Mo |
| Processeur | – | 0,13 % (sans son) |

**La cible de 150 Mo n'est pas atteinte sous Linux.** Le moteur web embarqué pèse à lui seul
plus de 150 Mo. Sous Windows, le moteur est différent (WebView2) : il faut mesurer chez vous
(Gestionnaire des tâches, ligne « Fancy Mumble » et ses processus « WebView2 »).

## Pas testé ici

- **Windows** : la compilation automatique de GitHub s'en charge ; le lancement, non.
- Vrais micros et casques, branchement d'un casque à chaud.
- Plusieurs personnes en appel, latence réelle.
- Valorant et Vanguard.
- Le serveur dans un vrai Docker chez Oracle.

## Vérifications à faire entre potes (30 minutes)

### Installation
1. Installer Fancy Mumble sur chaque PC Windows.
2. Au premier lancement : l'interface est en français.
3. Ajouter le serveur, se connecter : la fenêtre « Premier contact » apparaît.
   L'empreinte doit être celle que donne la personne qui a installé le serveur.
4. Chacun enregistre son pseudo (clic droit sur soi → « S'enregistrer »).

### Voix
5. Rejoindre le même salon à deux, parler : l'indicateur de qui parle s'allume.
6. Régler le seuil de détection de voix : on n'entend plus le clavier.
7. Activer le push-to-talk dans les réglages, choisir une touche, vérifier.
8. Brancher un casque pendant un appel : le son passe-t-il dessus tout seul ?
   (Si non, le choisir dans les réglages : c'est un point connu, à améliorer.)
9. Couper le Wi-Fi 10 secondes : l'appli se reconnecte-t-elle seule ?

### Touches globales et Valorant
10. Choisir des touches **inutilisées en jeu** (exemple : F9 couper le micro, F10 sourdine).
    Une touche choisie ici ne parvient plus au jeu.
11. Lancer le Bloc-notes **en administrateur** (clic droit → Exécuter en tant
    qu'administrateur), cliquer dedans, appuyer sur F9 : le son et l'icône changent-ils ?
    - Si non : relancer Fancy Mumble en administrateur et refaire le test.
12. Même test dans Valorant, dans le champ de tir : F9 et F10 marchent-ils ?
13. L'overlay de jeu ne doit apparaître nulle part (il est verrouillé dans ce fork).

### Chat et Discord
14. Écrire dans un salon, envoyer une image, réagir avec un émoji.
15. Se déconnecter, faire écrire les autres, se reconnecter : le bot « Annonces » vous envoie
    en message privé ce que vous avez manqué.
16. Lancer un appel : l'annonce arrive sur le salon Discord.

### Mémoire sous Windows
17. Noter dans le Gestionnaire des tâches la mémoire de Fancy Mumble au repos, puis en appel.

Notez ce qui ne marche pas (avec le numéro de l'étape) : ce sera le prochain tour de la boucle.
