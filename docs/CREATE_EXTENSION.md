# Créer une extension / Create an extension

[Français](#français) · [English](#english)

## Français

On va créer **Mots repérés** : une extension qui pose une étoile sur chaque message contenant
un mot que tu choisis. Une trentaine de lignes de Rust, et rien à savoir du code de TurboCord.

### 1. Installer les outils

Il te faut [Rust](https://rustup.rs), puis ces deux commandes, une seule fois :

```sh
rustup target add wasm32-unknown-unknown
cargo install --git https://github.com/loicdelaunay/TurboCord turbocord-plugin-host \
    --no-default-features --features tool
```

### 2. Créer le projet

```sh
turbocord-plugin new mots-reperes
```

Deux fichiers comptent :

| Fichier | Ce qu'il contient |
|---|---|
| `plugin.toml` | Le nom de l'extension, ce qu'elle a le droit de faire et ses réglages |
| `src/lib.rs` | Son code |

Le nom du dossier devient son identifiant. Choisis-le bien, il ne change plus ensuite.

### 3. Dire ce qu'elle est : `plugin.toml`

Remplace tout le fichier par :

```toml
id = "mots-reperes"
version = "0.1.0"
authors = ["Ton nom"]
api = "0.1"
# Ton dépôt GitHub, pour l'étape 6.
repo = "ton-pseudo/mots-reperes"

# Lire les messages reçus, et décorer l'interface. Rien d'autre.
permissions = ["messages.read", "ui.decorations"]

[name]
fr = "Mots repérés"
en = "Watched words"

[description]
fr = "Pose une étoile sur les messages qui contiennent un mot choisi."
en = "Puts a star on the messages that contain a chosen word."

# TurboCord dessine lui-même ce réglage dans la page de l'extension.
[[settings]]
key = "word"
type = "text"
default = "rust"
max-length = 50
label = { fr = "Mot à repérer", en = "Word to watch" }
```

### 4. Écrire le code : `src/lib.rs`

Remplace tout le fichier par :

```rust
use turbocord_plugin_sdk::*;

#[derive(Default)]
struct WatchedWords;

impl Plugin for WatchedWords {
    fn on_event(&mut self, event: Event) {
        // TurboCord prévient à chaque évènement : seuls les nouveaux messages nous intéressent.
        let Event::MessageCreate(message) = event else { return };

        let word = text_setting("word").to_lowercase();
        let found = !word.is_empty() && message.content.to_lowercase().contains(&word);
        if message.author.me || !found {
            return;
        }

        let star = Decoration {
            color: Color::Tertiary,
            badge: Some(Label::text(format!("⭐ {word}"))),
            ..Default::default()
        };
        if let Err(error) = decorate(Target::Message(message.id), Some(&star)) {
            log(Level::Warn, &format!("pas d'étoile : {error}"));
        }
    }
}

export_plugin!(WatchedWords);
```

Trois idées suffisent pour presque toutes les extensions :

1. **Un évènement arrive** : un message, quelqu'un qui écrit, une commande…
2. **Tu décides** quoi en faire.
3. **Tu demandes** à TurboCord d'afficher quelque chose. Il s'occupe du dessin, du thème et
   des tailles.

### 5. L'essayer

```sh
turbocord-plugin build mots-reperes
```

Dans TurboCord :

1. **Paramètres › Avancé** : active le mode développeur.
2. **Paramètres › Extensions › Charger un dossier local** : choisis `mots-reperes`.
3. Accepte ses permissions, puis attends un message avec le mot « rust ».

Tant que le mode développeur est actif, chaque `turbocord-plugin build` recharge l'extension.
La console (**Ctrl+Maj+I**) montre ses messages, ses erreurs et le temps qu'elle consomme.

### 6. La publier

Crée une clé, une seule fois. Elle prouve que les mises à jour viennent bien de toi :
**garde-en une copie et ne la publie jamais.**

```sh
turbocord-plugin key ma-cle.key
```

Envoie ton projet dans un dépôt GitHub public, celui écrit dans `plugin.toml`, puis :

```sh
turbocord-plugin release ma-cle.key mots-reperes
cd mots-reperes
gh release create v0.1.0 dist/*
```

Sans l'outil `gh`, crée la publication `v0.1.0` sur le site de GitHub et ajoutes-y les quatre
fichiers du dossier `dist`.

C'est tout : n'importe qui peut l'installer avec `ton-pseudo/mots-reperes` dans
**Paramètres › Extensions › Ajouter depuis GitHub**.

Pour une mise à jour, augmente `version` dans `plugin.toml` et recommence avec le nouveau
numéro. TurboCord la propose tout seul. Si elle demande une nouvelle permission, il attend
l'accord de chacun.

### 7. Partager une liste d'extensions

Une liste regroupe plusieurs extensions, les tiennes ou celles des autres. C'est un dépôt
GitHub public avec un seul fichier, `registry/index.json` :

```json
{
  "schema": 1,
  "plugins": [
    {
      "id": "mots-reperes",
      "repo": "ton-pseudo/mots-reperes",
      "author": "Ton nom",
      "name": { "fr": "Mots repérés", "en": "Watched words" },
      "description": {
        "fr": "Pose une étoile sur les messages qui contiennent un mot choisi.",
        "en": "Puts a star on the messages that contain a chosen word."
      }
    }
  ]
}
```

Chacun peut ensuite l'ajouter dans **Paramètres › Extensions › Listes d'extensions**, avec
`ton-pseudo/le-depot-de-la-liste`. On peut en avoir jusqu'à vingt, et couper ou retirer
chacune, y compris celle de TurboCord.

- Tu peux ajouter `"key"` à une extension : la seconde ligne de son fichier `turbocord.pub`.
  TurboCord prévient alors si la première installation est signée par quelqu'un d'autre.
- Si deux listes proposent le même `id`, la première dans l'ordre des paramètres l'emporte.
- Être dans une liste ne donne aucun droit : chaque extension demande toujours l'accord.

### Si ça ne marche pas

| Ce que tu vois | Pourquoi |
|---|---|
| `permission-denied` dans la console | La permission manque dans `plugin.toml` |
| Rien ne s'affiche | L'extension est coupée, ou le message est de toi : l'exemple les ignore |
| L'extension s'arrête toute seule | Elle a échoué trois fois de suite : la console dit pourquoi |
| « Ce dépôt ne publie pas d'extension » | La publication GitHub n'est pas la plus récente, ou un des quatre fichiers manque |

### Aller plus loin

- [Toutes les permissions, tous les réglages et les limites](PLUGINS.md)
- [Tous les évènements et toutes les fonctions](../wit/turbocord-plugin.wit)
- Deux vraies extensions à lire : [`typing-everywhere`](../extensions/typing-everywhere/src/lib.rs)
  et [`deleted-messages`](../extensions/deleted-messages/src/lib.rs)

---

## English

We are going to make **Watched words**: an extension that puts a star on each message that
contains a word of your choice. About thirty lines of Rust, and nothing to know about the
code of TurboCord.

### 1. Install the tools

You need [Rust](https://rustup.rs), then these two commands, only once:

```sh
rustup target add wasm32-unknown-unknown
cargo install --git https://github.com/loicdelaunay/TurboCord turbocord-plugin-host \
    --no-default-features --features tool
```

### 2. Create the project

```sh
turbocord-plugin new watched-words
```

Two files matter:

| File | What it holds |
|---|---|
| `plugin.toml` | The name of the extension, what it may do and its settings |
| `src/lib.rs` | Its code |

The name of the folder becomes its identifier. Choose it well: it never changes afterwards.

### 3. Say what it is: `plugin.toml`

Replace the whole file with:

```toml
id = "watched-words"
version = "0.1.0"
authors = ["Your name"]
api = "0.1"
# Your GitHub repository, for step 6.
repo = "your-name/watched-words"

# Read the messages received, and decorate the interface. Nothing else.
permissions = ["messages.read", "ui.decorations"]

[name]
en = "Watched words"
fr = "Mots repérés"

[description]
en = "Puts a star on the messages that contain a chosen word."
fr = "Pose une étoile sur les messages qui contiennent un mot choisi."

# TurboCord draws this setting itself, on the page of the extension.
[[settings]]
key = "word"
type = "text"
default = "rust"
max-length = 50
label = { en = "Word to watch", fr = "Mot à repérer" }
```

### 4. Write the code: `src/lib.rs`

Replace the whole file with:

```rust
use turbocord_plugin_sdk::*;

#[derive(Default)]
struct WatchedWords;

impl Plugin for WatchedWords {
    fn on_event(&mut self, event: Event) {
        // TurboCord tells about every event: only new messages matter to us.
        let Event::MessageCreate(message) = event else { return };

        let word = text_setting("word").to_lowercase();
        let found = !word.is_empty() && message.content.to_lowercase().contains(&word);
        if message.author.me || !found {
            return;
        }

        let star = Decoration {
            color: Color::Tertiary,
            badge: Some(Label::text(format!("⭐ {word}"))),
            ..Default::default()
        };
        if let Err(error) = decorate(Target::Message(message.id), Some(&star)) {
            log(Level::Warn, &format!("no star: {error}"));
        }
    }
}

export_plugin!(WatchedWords);
```

Three ideas are enough for almost any extension:

1. **An event arrives**: a message, someone typing, a command…
2. **You decide** what to do with it.
3. **You ask** TurboCord to show something. It takes care of the drawing, the theme and the
   sizes.

### 5. Try it

```sh
turbocord-plugin build watched-words
```

In TurboCord:

1. **Settings › Advanced**: turn the developer mode on.
2. **Settings › Extensions › Load a local folder**: choose `watched-words`.
3. Accept its permissions, then wait for a message with the word "rust".

While the developer mode is on, each `turbocord-plugin build` reloads the extension. The
console (**Ctrl+Shift+I**) shows what it writes, its errors and the time it takes.

### 6. Publish it

Create a key, only once. It proves that the updates come from you: **keep a copy of it and
never publish it.**

```sh
turbocord-plugin key my-key.key
```

Push your project to a public GitHub repository, the one written in `plugin.toml`, then:

```sh
turbocord-plugin release my-key.key watched-words
cd watched-words
gh release create v0.1.0 dist/*
```

Without the `gh` tool, create the release `v0.1.0` on the site of GitHub and attach the four
files of the `dist` folder to it.

That is all: anyone can install it with `your-name/watched-words` in **Settings › Extensions ›
Add from GitHub**.

For an update, increase `version` in `plugin.toml` and start again with the new number.
TurboCord offers it on its own. If it asks for a new permission, it waits for the agreement of
each user.

### 7. Share a list of extensions

A list gathers several extensions, yours or those of others. It is a public GitHub repository
with a single file, `registry/index.json`:

```json
{
  "schema": 1,
  "plugins": [
    {
      "id": "watched-words",
      "repo": "your-name/watched-words",
      "author": "Your name",
      "name": { "en": "Watched words", "fr": "Mots repérés" },
      "description": {
        "en": "Puts a star on the messages that contain a chosen word.",
        "fr": "Pose une étoile sur les messages qui contiennent un mot choisi."
      }
    }
  ]
}
```

Anyone can then add it in **Settings › Extensions › Lists of extensions**, with
`your-name/the-repository-of-the-list`. There can be up to twenty of them, and each one can be
turned off or removed; the one of TurboCord can be turned off.

- You can add a `"key"` to an extension: the second line of its `turbocord.pub` file.
  TurboCord then warns when the first installation is signed by someone else.
- When two lists offer the same `id`, the first one in the settings wins.
- Being in a list gives no right: each extension still asks for the agreement of the user.

### When it does not work

| What you see | Why |
|---|---|
| `permission-denied` in the console | The permission is missing from `plugin.toml` |
| Nothing shows up | The extension is off, or the message is yours: the example ignores those |
| The extension stops on its own | It failed three times in a row: the console says why |
| "This repository does not publish an extension" | The GitHub release is not the latest one, or one of the four files is missing |

### Going further

- [Every permission, every setting and the limits](PLUGINS.md)
- [Every event and every function](../wit/turbocord-plugin.wit)
- Two real extensions to read: [`typing-everywhere`](../extensions/typing-everywhere/src/lib.rs)
  and [`deleted-messages`](../extensions/deleted-messages/src/lib.rs)
