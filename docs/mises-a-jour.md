# Mises à jour automatiques du fork

Ce fork cherche ses mises à jour sur **son propre dépôt**, `realycracked/FancyMumble` :

- version stable : `https://github.com/realycracked/FancyMumble/releases/latest/download/latest.json`
  (dans `crates/mumble-tauri/tauri.conf.json`, `plugins.updater.endpoints`) ;
- version bêta : `https://raw.githubusercontent.com/realycracked/FancyMumble/updater/beta.json`
  (dans `crates/mumble-tauri/src/updater/channel.rs`, `BETA_MANIFEST_URL`).

Une mise à jour n'est installée que si sa **signature** correspond à la **clé publique** écrite
dans `tauri.conf.json` (`plugins.updater.pubkey`). Aujourd'hui, cette clé est encore celle du
projet d'origine. Tant qu'elle n'est pas remplacée par la vôtre, **aucune mise à jour du fork ne
sera acceptée** : il faut donc faire les étapes ci-dessous une fois.

## 1. Générer votre paire de clés (une seule fois)

Il faut l'outil en ligne de commande de Tauri 2 (c'est celui qu'utilise ce dépôt) :

```bash
cargo install tauri-cli --version "^2"
```

Puis, depuis n'importe quel dossier :

```bash
cargo tauri signer generate -w ~/.tauri/fancymumble-fork.key
```

L'outil demande un mot de passe (choisissez-en un solide et notez-le). Il crée deux fichiers :

- `~/.tauri/fancymumble-fork.key` : la **clé privée**. Elle signe les mises à jour.
  **Ne la mettez jamais dans le dépôt** et gardez-en une sauvegarde : si elle est perdue, les
  installations existantes ne pourront plus jamais être mises à jour automatiquement.
- `~/.tauri/fancymumble-fork.key.pub` : la **clé publique**. Elle n'est pas secrète.

## 2. Mettre la clé publique dans le dépôt

Ouvrez `crates/mumble-tauri/tauri.conf.json` et remplacez la valeur de `"pubkey"` (section
`plugins` → `updater`) par **tout le contenu** du fichier `.pub`, sur une seule ligne :

```json
"updater": {
  "pubkey": "COLLEZ ICI LE CONTENU DE fancymumble-fork.key.pub",
  ...
}
```

Gardez la forme `"pubkey": "…",` sur une seule ligne : un test Rust
(`state/pchat/bridge_addon.rs`) relit la clé à cet endroit.

## 3. Créer les secrets GitHub

Sur GitHub : dépôt `realycracked/FancyMumble` → *Settings* → *Secrets and variables* →
*Actions* → *New repository secret*. Créez ces deux secrets (ce sont les noms que lit
`.github/workflows/ci.yml`) :

| Nom du secret | Valeur |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | tout le contenu du fichier `~/.tauri/fancymumble-fork.key` |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | le mot de passe choisi à l'étape 1 |

Avec l'outil `gh`, c'est équivalent à :

```bash
gh secret set TAURI_SIGNING_PRIVATE_KEY --repo realycracked/FancyMumble < ~/.tauri/fancymumble-fork.key
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --repo realycracked/FancyMumble
```

Sans ces secrets, la CI construit quand même l'application, mais sans fichiers de mise à jour
signés (elle affiche l'avertissement « No TAURI_SIGNING_PRIVATE_KEY (fork build) »), et
`latest.json` ne propose alors aucune mise à jour.

Les autres secrets du workflow (`ANDROID_KEYSTORE_BASE64`, `PLAY_SERVICE_ACCOUNT_JSON`, etc.)
ne servent qu'à Android et au Play Store ; ils ne sont pas nécessaires pour les mises à jour
Windows et Linux.

## 4. Publier

La CI publie une version à chaque `push` sur `main` (stable) ou `beta` (bêta), comme décrit
dans `docs/RELEASING.md`. Les adresses de téléchargement sont calculées à partir du dépôt qui
lance la CI, donc rien d'autre à changer.

## À savoir

- **La première installation se fait à la main.** Un client construit avec l'ancienne clé
  refusera les mises à jour signées avec la nouvelle. Chaque ami installe donc une fois, à la
  main, une version qui contient votre clé publique ; ensuite, les mises à jour suivent seules.
- **Le module Signal (« signal-bridge »)** : ce composant optionnel (licence AGPL) est
  téléchargé à la demande depuis les publications du projet d'origine, et sa signature est
  vérifiée avec la même clé publique. Une fois votre clé en place, ce téléchargement sera
  refusé (signé par le projet d'origine, pas par vous). Cela ne concerne que les canaux
  chiffrés « Signal » ; la voix et le chat normal ne sont pas touchés.
