# Sécurité de la fenêtre Tauri (CSP, protocole asset, capabilities)

Branche `v1-secu`. Ce document explique ce qui a été resserré, pourquoi chaque
réglage a la valeur qu'il a, et **ce qu'il faut tester à la main** après une
compilation (rien n'a été compilé ni lancé pour écrire ce document).

Fichiers touchés :

- `crates/mumble-tauri/tauri.conf.json` (`app.security`)
- `crates/mumble-tauri/capabilities/*.json` et `capabilities/self-updater/updater.json`
- `crates/mumble-tauri/ui/vite.config.ts` (en-tête CSP « report-only » du serveur de dev,
  désormais lu dans `tauri.conf.json` pour ne plus diverger)

Aucun code applicatif (TypeScript ou Rust) n'a été modifié.

## 1. Le problème de départ

Une page web qui affiche des messages d'inconnus doit partir du principe qu'une
faille XSS finira par exister. Avant :

- `"csp": null` : aucun garde-fou, un script injecté s'exécute ;
- `assetProtocol.scope: ["**"]` : ce script peut lire **n'importe quel fichier**
  du disque via `http://asset.localhost/<chemin>` (clés SSH, mots de passe du
  navigateur, etc.) ;
- `opener:allow-open-path` sur `**` : il peut **lancer n'importe quel programme**
  (`openPath("C:\\...\\x.exe")`).

## 2. Avant / après

| Réglage | Avant | Après |
|---|---|---|
| CSP | aucune | politique stricte (section 3), scripts limités à l'application |
| `unsafe-eval` / `wasm-unsafe-eval` | (pas de CSP) | absents : aucun `eval`, `new Function` ni wasm dans le bundle |
| Protocole asset | tout le disque | `$TEMP/fancy-mumble-attachments/**` + fichiers choisis par l'utilisateur dans une boîte de dialogue ou glissés-déposés (autorisation ajoutée automatiquement par Tauri) |
| `opener` ouvrir un chemin | tout le disque, tout type | dossier des journaux + fichiers **non exécutables** (images, sons, vidéos, PDF, textes, bureautique sans macro, zip/7z) sous le dossier personnel |
| `opener` ouvrir une URL | http, https, mailto, tel | http, https, mailto |
| `opener` révéler dans le dossier | `**` | permission conservée sans scope (opener 2.x ne lit aucun scope pour cette commande, et elle ne fait qu'afficher le fichier dans l'explorateur) |
| Notifications | tout le plugin | les 3 commandes utilisées |
| Fenêtre principale | maximize, unmaximize, request-user-attention, set-badge-count, set-webview-focus, deep-link... | retirées (jamais appelées depuis la page ; le Rust les fait lui-même) |
| Fenêtre de mise à jour | `updater:default`, `process:default`, minimize, start-dragging | seulement `process:allow-restart` (+ close, événements, store) |
| Pop-outs image | set-always-on-top | retirée (fait en Rust à la création) |
| Calque de dessin | window close | retirée (jamais appelée) |
| Raccourcis globaux | unregister-all | retirée (jamais appelée) |

## 3. La CSP retenue, directive par directive

Elle s'applique à **toutes** les fenêtres (principale, pop-outs, calques, mise à
jour) : toutes chargent `index.html` de l'application.

| Directive | Valeur | Pourquoi |
|---|---|---|
| `default-src` | `'self'` | tout ce qui n'est pas listé : seulement l'application |
| `script-src` | `'self'` `https://www.youtube.com/iframe_api` `https://www.youtube.com/s/player/` | le bundle n'a aucun script inline ni `eval`. **Seule exception** : « regarder ensemble » une vidéo YouTube (`core/features/chat/watch/YouTubeAdapter.ts:165-180`) injecte le script officiel de l'API YouTube, qui charge à son tour `www.youtube.com/s/player/.../www-widgetapi.js`. Fonction désactivée par défaut (réglage « contenus externes », `store/index.ts:1193`). Voir section 7 pour la retirer. |
| `style-src` | `'self'` `'unsafe-inline'` | MUI/emotion injectent des balises `<style>`, `ProfileCard.tsx:124` aussi, et beaucoup de composants utilisent `style=`. `dangerousDisableAssetCspModification: ["style-src"]` empêche Tauri d'y ajouter un nonce, ce qui annulerait `'unsafe-inline'`. Le CSS ne peut pas exécuter de script. |
| `img-src` | `'self'` `data:` `blob:` `asset:` `http://asset.localhost` `https:` `http:` | avatars et icônes en `data:`/`blob:` (`profileFormat.ts:135`, `imageBlobs.ts:62-97`) ; fichiers locaux via `convertFileSrc` (`asset:` sous Linux/macOS, `http://asset.localhost` sous Windows/Android) ; **hôtes dynamiques** : serveur de fichiers choisi par l'utilisateur (`fileServer.ts:25-39`, par défaut `http://<hôte>:64739`), lien local des fichiers Starling `http://127.0.0.1:<port>/<jeton>` (`state/media_server.rs:101`), GIF Klipy, tuiles OpenStreetMap (`OsmMap.tsx:75`), images d'aperçus de liens quand l'utilisateur l'autorise |
| `media-src` | idem | même raisons pour les vidéos/sons ; fonds de discussion vidéo en `blob:` (`chatBackground.ts:89`), sons de notification fournis par l'app (`'self'`) |
| `font-src` | `'self'` `data:` | polices fournies ; les petites polices KaTeX sont incluses en `data:` par Vite |
| `connect-src` | `'self'` `ipc:` `http://ipc.localhost` `asset:` `http://asset.localhost` `data:` `blob:` `https:` `http:` `wss:` `ws:` | `ipc:` / `http://ipc.localhost` = canal de Tauri lui-même ; `fetch` de `data:`/`blob:` (`imageActions.ts:62-73`) ; **hôtes dynamiques** : documents partagés via `y-websocket` vers l'adresse annoncée par le serveur, souvent `ws://hôte:port` (`useLiveDoc.ts:75`, `store/index.ts:2692`), sondage d'expiration d'un fichier (`FileAttachmentCard.tsx:330`), lien local Starling (`fileServerMe.ts:142`) ; hôtes fixes : `api.klipy.com` (`klipyClient.ts:77`), `tiles.openfreemap.org` (`LocationMap.tsx:35`), `http://ip-api.com` (`geolocation.ts:62`) |
| `frame-src` | `https:` `blob:` `http://127.0.0.1:*` | vidéos intégrées des aperçus de liens (fournisseur quelconque : YouTube, Vimeo, Spotify..., `linkpreview/LinkPreviewCard.tsx:193`, nebula `LinkPreviewCard.tsx:786-790`), vidéos des documents partagés (`liveDocInsert.ts:193-201`) ; aperçu PDF du serveur de fichiers en `blob:` (`previewLoader.ts:34`) ou via le lien local Starling (`FilePreview.tsx:179`) |
| `worker-src` | `'self'` | le seul worker est un fichier du bundle (`nativeStreamView.ts:63`, `assets/nativeStreamViewWorker-*.js`) |
| `object-src` | `'none'` | aucun `<object>`/`<embed>` |
| `base-uri` | `'self'` | empêche une balise `<base>` injectée de détourner les URL relatives |
| `form-action` | `'none'` | les 16 formulaires appellent tous `preventDefault()` ; aucun n'est réellement envoyé |
| `frame-ancestors` | `'none'` | personne ne doit encadrer l'application |

**Pourquoi `https:` / `http:` / `wss:` / `ws:` et pas une liste d'hôtes ?**
L'adresse du serveur (et donc de son serveur de fichiers et de ses documents
partagés) est saisie par l'utilisateur : on ne peut pas la connaître à la
compilation. Le serveur de fichiers par défaut et les documents partagés
utilisent du HTTP/WS en clair (`http://hôte:64739`, `ws://hôte:port`) : sans
`http:`/`ws:`, un serveur auto-hébergé sans TLS casserait. Le joker est limité aux
seules directives de *chargement de données* (images, médias, connexions,
cadres) ; il ne touche jamais `script-src`. Ce qui compte contre une XSS, c'est
qu'**aucun script étranger ne puisse s'exécuter** : c'est le rôle de
`script-src`.

**`devCsp`** : renseignée (même politique + `'unsafe-inline'` pour le préambule
React de Vite). D'après le code de Tauri 2.10.3 (`src/manager/mod.rs:361-372`),
elle n'est appliquée qu'aux pages servies par Tauri ; avec `devUrl`
(`npm run dev`), la page vient de Vite et Tauri n'y met aucune CSP. C'est
pourquoi `vite.config.ts` envoie la CSP de production en **report-only** : en
`tauri dev`, toute violation apparaît dans la console sans rien bloquer (une
alerte attendue : le script inline de React refresh, absent en production).

## 4. Protocole asset (`file` → `<img>`)

Scope fixe : `$TEMP/fancy-mumble-attachments/**`, le dossier où
`write_attachment_bytes` écrit les images collées, compressées et les images
protégées ouvertes en pop-out (`src/commands/image.rs:111`).

Tous les autres chemins passés à `convertFileSrc` viennent de l'utilisateur, et
Tauri les ajoute **tout seul, pour la session en cours** :

- fichier choisi par `open()` / `save()` du plugin dialog
  (`tauri-plugin-dialog-2.6.0/src/commands.rs:156-255`) : pièces jointes en
  attente (`PendingAttachmentsStrip.tsx:42`, `NebulaClientApp.tsx:1243`), fichier
  enregistré (`FileAttachmentCard.tsx:229`), dossier « tout enregistrer »
  (`MediaGallery.tsx:566`) puis panneau Téléchargements (`DownloadsPanel.tsx:12`) ;
- fichier glissé-déposé dans la fenêtre (`tauri-2.10.3/src/manager/webview.rs:692-699`).

La liste des téléchargements n'est pas conservée d'une session à l'autre
(`store/slices/downloads.ts`), donc la durée de vie de ces autorisations suffit.

## 5. Capabilities : chaque permission gardée a un appel dans `ui/src`

| Permission | Utilisée par |
|---|---|
| `opener:allow-open-url` | garde des liens externes (`useExternalLinkGuard.ts:32`), cartes de fichiers, marketplace ; `mailto:` est accepté par les nettoyeurs de messages (`MessageRow.tsx:70`) |
| `opener:allow-open-path` | « ouvrir le dossier des journaux » (`AdvancedPanel.tsx:152`, `AdvancedSettings.tsx:245`) → `$APPLOG` ; « ouvrir » un téléchargement (`DownloadsPanel.tsx:76`) → types non exécutables sous `$HOME` |
| `opener:allow-reveal-item-in-dir` | « afficher dans le dossier » (`DownloadsPanel.tsx:84`) |
| `core:window:allow-close / minimize / toggle-maximize / start-dragging` | barres de titre (`WindowControls.tsx:10-12`, `TitleBar.tsx:17-28`, `data-tauri-drag-region`) |
| `store:default` | préférences et serveurs (`core/utils/store.ts`) |
| `notification:allow-is-permission-granted / request-permission / create-channel` | `store/index.ts:2930-2936` ; l'envoi des notifications se fait en Rust (`state/event_handler.rs:130`) |
| `dialog:default` | ask/confirm/message/open/save, une trentaine d'appels |
| `global-shortcut:*` (sauf unregister-all) | `settings/shortcutHelpers.ts`, `userShortcuts.ts`, `whisperTargets.ts` |
| pop-outs : `set-size`, `start-dragging`, `close` | `usePopoutMenu.tsx:66-84`, `PopoutShell.tsx:139` |
| mise à jour : `process:allow-restart` | `UpdaterWindow.tsx:70` ; le reste passe par les commandes `updater_*` du Rust (`updater/api.ts:47-57`) |

`build.rs` n'a pas été modifié : il continue de n'inclure
`capabilities/self-updater/` que si la fonctionnalité `self-updater` est active.

Fenêtres (toutes chargent `index.html`) : `main` (`tauri.conf.json`),
`popout-<id>`, `popout-stream-<id>`, `popout-dm-<id>`, `popout-translation`
(`src/commands/popout.rs:48,139,225,277`), `draw-overlay`
(`commands/draw_overlay/mod.rs:49`), `game-overlay`
(`commands/game_overlay/window.rs:28`), `updater` (`updater/window.rs:11`).

## 6. Tests manuels après compilation

Compiler en mode release (`cargo tauri build` ou `--features custom-protocol`) :
la CSP n'est appliquée qu'à ce moment-là. Ouvrir la console (F12 ; feature
`devtools` si besoin) et surveiller :

- CSP : `Refused to load ... because it violates the following Content Security Policy directive: "img-src ..."`
  (WebView2/Windows) ou `Refused to load ... because it does not appear in the img-src directive` (WebKitGTK/Linux, macOS) ;
- capabilities : `... not allowed on window "main" ...` ;
- opener : `Not allowed to open path ...` / `Not allowed to open url ...`.

| # | Fonction | Action | Résultat attendu |
|---|---|---|---|
| 1 | Démarrage | lancer l'app, se connecter | pas d'erreur CSP, pas de `IPC custom protocol failed` |
| 2 | Avatars | voir la liste des utilisateurs, ouvrir une fiche profil | avatars et bannières affichés |
| 3 | Images collées | coller une capture d'écran dans la zone de saisie | vignette visible avant l'envoi, image envoyée |
| 4 | Pièce jointe choisie / glissée | bouton trombone puis glisser-déposer une image | vignette visible dans les deux cas |
| 5 | Fichiers du serveur | recevoir image + vidéo + PDF partagés ; ouvrir l'aperçu PDF | image, lecture vidéo, aperçu PDF OK |
| 6 | Enregistrer un fichier | « Enregistrer », puis Téléchargements → aperçu, « Ouvrir », « Afficher dans le dossier » | l'aperçu marche ; « Ouvrir » marche pour PDF/image/vidéo/zip sous le dossier personnel ; refus attendu pour un `.exe` ou hors du dossier personnel (« Afficher dans le dossier » reste possible) |
| 7 | Aperçus de liens | poster un lien YouTube et un article | carte affichée ; après consentement, la vidéo intégrée se lance |
| 8 | Regarder ensemble YouTube | activer les contenus externes, lancer « regarder ensemble » sur un lien YouTube | le lecteur apparaît (sinon : `Refused to load the script 'https://www.youtube.com/...'`) |
| 9 | Partage d'écran | partager un écran ; le regarder depuis un autre client, aussi en pop-out | image fluide (vérifier aussi l'option de décodage « worker » si utilisée) |
| 10 | Lecteur de flux en pop-out | ouvrir un flux dans sa propre fenêtre, la redimensionner, la fermer | OK |
| 11 | Documents partagés | ouvrir un document à plusieurs, taper, insérer une formule, un graphique, une vidéo, un modèle 3D, exporter en PDF | synchronisation (WebSocket) OK, formule rendue, impression OK |
| 12 | Cartes | ouvrir une fiche avec localisation (Nebula) et la carte du pack Standard | tuiles affichées |
| 13 | Émojis / GIF | ouvrir le sélecteur GIF (clé Klipy ou serveur), envoyer un GIF ; émojis personnalisés | recherche et affichage OK |
| 14 | Fond de discussion | choisir une image puis une vidéo en fond | affiché / joué |
| 15 | Sons | tester un son de notification dans les réglages | son joué |
| 16 | Notifications | recevoir un message fenêtre masquée | notification système |
| 17 | Liens | cliquer un lien http(s) et un lien `mailto:` dans un message | dialogue de confirmation puis navigateur / client mail |
| 18 | Journaux | Réglages avancés → « voir les journaux » | le dossier s'ouvre |
| 19 | Mise à jour auto | (build avec `self-updater`) ouvrir la fenêtre de mise à jour, installer, redémarrer | téléchargement + redémarrage OK |
| 20 | Pop-outs | ouvrir une image en pop-out, un MP en pop-out, la fenêtre de traduction | déplacement, fermeture OK |
| 21 | Calques | calque de dessin et calque de jeu | affichés, pas d'erreur `not allowed` |
| 22 | Raccourcis globaux | définir puis supprimer un raccourci push-to-talk | OK |
| 23 | Marketplace (admin) | ouvrir la page d'un plugin | icône et lien OK |

## 7. Limites et suites possibles

- **Risque restant le plus important (hors CSP/capabilities)** : la commande Rust
  `download_file` (`src/state/file_server.rs` ~l.1059-1064) et
  `starling_download_to_file` écrivent à n'importe quel chemin fourni par la
  page. Une XSS pourrait donc encore écrire un fichier dans un dossier de
  démarrage automatique. Correctif à prévoir côté Rust : n'accepter que des
  chemins choisis dans une boîte de dialogue ouverte par le Rust lui-même.
- Pour retirer l'exception YouTube de `script-src` : supprimer les deux URL
  YouTube ; seul « regarder ensemble » sur YouTube cessera de marcher (les
  vidéos intégrées des aperçus restent des iframes et continuent de marcher).
- Si tous vos services sont en TLS, on peut remplacer `http:`/`ws:` par
  `http://127.0.0.1:*` (lien local Starling) et `http://ip-api.com`.
- Constaté, non modifié : `setFullscreen` (`ChatPage.tsx:257`,
  `NebulaClientApp.tsx:3063`) et `setSize` sur la fenêtre principale
  (`nebula/clientState.ts:516`) n'étaient déjà pas autorisés avant ce
  changement.
- Le motif `$HOME/**` ne descend pas dans les dossiers cachés sous Linux/macOS
  (règle de Tauri) ; un fichier enregistré hors du dossier personnel (autre
  disque) ne peut pas être « ouvert » depuis l'app, seulement « affiché dans le
  dossier ».

## Ajout (tour 1 de la boucle d'amélioration)

- Les deux adresses YouTube ont été retirées de `script-src` : aucun script
  extérieur ne peut plus être chargé. Seul « regarder ensemble » sur YouTube
  ne marche plus (fonction non demandée, désactivée par défaut).
- Les cartes et la géolocalisation des adresses IP (OpenStreetMap,
  ip-api.com) sont désactivées par défaut (`disableOsmMaps: true`).
- Les téléchargements vérifient leur destination côté Rust
  (`src/state/download_path.rs`) : chemin absolu, pas de `..`, jamais un
  dossier lancé au démarrage de la session ni un fichier caché à la racine du
  dossier personnel. « Tout enregistrer » ne garde que le dernier segment du
  nom de fichier reçu.
