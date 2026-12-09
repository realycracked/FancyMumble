# Gros choix à valider

Règle de la boucle (fixée le 9 décembre 2026) : les petits choix sont tranchés et notés au fil de
l'eau. Les gros choix d'architecture arrivent ici, et le travail continue sur autre chose en
attendant la réponse.

| # | Question | Par défaut en attendant | Ce que ça change |
|---|---|---|---|
| 1 | **Base du projet : rester sur Fancy Mumble ou passer à Mumcord ?** | On reste sur Fancy Mumble (fork `realycracked/FancyMumble`, branche `v1`). | Mumcord (github.com/Mumcord/mumcord, v0.12.0 du 5 déc. 2026, très actif) a déjà la synchro d'historique, un bot d'historique (`mumbot`), le volume par personne, le push-to-talk, le partage d'écran et les réactions. En contrepartie, il est sous **AGPL-3.0** : impossible de copier son code dans Fancy Mumble (MIT) sans passer tout le projet en AGPL, ce qui fait tomber la consigne « garder MIT ». Y passer veut dire refaire nos ajouts (vérification du certificat, durcissement, hébergement automatique) et désactiver son overlay de jeu par prudence vis-à-vis de Vanguard. Conseil : le tester tel quel un soir entre potes avant de décider. |
| 2 | **Serveur de l'hôte : installé à part ou intégré à l'installeur ?** | Installé une fois à part par l'hôte principal et les secours : serveur Mumble officiel, 39 Mo. | L'intégrer évite une étape à l'hôte, mais ajoute environ 40 Mo à l'installeur de tout le monde, ce qui va contre la légèreté. |
| 3 | **Bot Discord sans PC toujours allumé** | L'annonce « On joue ? » part directement de l'appli vers Discord par un webhook, sans bot. Le bot d'historique « Pendant ton absence » ne tourne que si quelqu'un a un PC toujours allumé. | Sans PC toujours allumé, pas d'historique « Pendant ton absence ». |
| 4 | **Relancer les 3 sous-agents arrêtés ?** (repli TCP + casque branché à chaud ; pseudo enregistré + bouton « On joue ? » ; historique « Pendant ton absence » + annonce Discord) | Pas relancés : ils ont été arrêtés le 9 déc. vers 9 h 39, et leur travail refait ce que Mumcord a déjà si la base change (question 1). Le travail partiel est sauvegardé sans être fusionné, sur les branches `v1-audio`, `v1-appel` et `v1-discord` (pour le pont Discord : 115 tests, 4 en erreur). | Une fois la base choisie, il suffit de dire « relance-les » pour qu'ils repartent de leur sauvegarde. |

## Déjà tranché (pour mémoire)

- 9 déc., 9 h 39 : hébergement par « celui qui lance l'appli », avec un hôte principal désigné.
  Conditions : mot de passe obligatoire, port ouvert par UPnP puis refermé, message si l'IP est
  partagée, Tailscale en secours. Voir `docs/HEBERGEMENT-AUTOMATIQUE.md`.
- 9 déc. : DeepFilterNet n'est plus intégré par défaut. RNNoise reste le réducteur de bruit.
  Mesuré sous Linux : le programme passe de 66,9 Mo à 44,0 Mo (−34 %). La mémoire au repos ne
  change pas (≈ 485 Mo de PSS au total, WebKit compris, sur cette machine sans carte graphique),
  car le modèle n'était chargé que s'il était choisi.
