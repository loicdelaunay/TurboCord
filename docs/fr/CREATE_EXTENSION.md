# Créer une extension

[English](../CREATE_EXTENSION.md)

On va créer **Mots repérés** : une extension qui pose une étoile sur chaque message contenant
un mot que vous choisissez. Une trentaine de lignes de Rust, et rien à savoir du code de
TurboCord.

## 1. Installer les outils

Il vous faut [Rust](https://rustup.rs), puis ces deux commandes, une seule fois :

```sh
rustup target add wasm32-unknown-unknown
cargo install --git https://github.com/loicdelaunay/TurboCord turbocord-plugin-host \
    --no-default-features --features tool
```

## 2. Créer le projet

```sh
turbocord-plugin new mots-reperes
```

Deux fichiers comptent :

| Fichier | Ce qu'il contient |
|---|---|
| `plugin.toml` | Le nom de l'extension, ce qu'elle a le droit de faire et ses réglages |
| `src/lib.rs` | Son code |

Le nom du dossier devient son identifiant. Choisissez-le bien, il ne change plus ensuite.

## 3. Dire ce qu'elle est : `plugin.toml`

Remplacez tout le fichier par :

```toml
id = "mots-reperes"
version = "0.1.0"
authors = ["Votre nom"]
api = "0.1"
# Votre dépôt GitHub, pour l'étape 6.
repo = "votre-pseudo/mots-reperes"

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

## 4. Écrire le code : `src/lib.rs`

Remplacez tout le fichier par :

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
2. **Vous décidez** quoi en faire.
3. **Vous demandez** à TurboCord d'afficher quelque chose. Il s'occupe du dessin, du thème et
   des tailles.

## 5. L'essayer

```sh
turbocord-plugin build mots-reperes
```

Dans TurboCord :

1. **Paramètres › Avancé** : activez le mode développeur.
2. **Paramètres › Extensions › Charger un dossier local** : choisissez `mots-reperes`.
3. Acceptez ses permissions, puis attendez un message avec le mot « rust ».

Tant que le mode développeur est actif, chaque `turbocord-plugin build` recharge l'extension.
La console (**Ctrl+Maj+I**) montre ses messages, ses erreurs et le temps qu'elle consomme.

## 6. La publier

Créez une clé, une seule fois. Elle prouve que les mises à jour viennent bien de vous :
**gardez-en une copie et ne la publiez jamais.**

```sh
turbocord-plugin key ma-cle.key
```

Envoyez votre projet dans un dépôt GitHub public, celui écrit dans `plugin.toml`, puis :

```sh
turbocord-plugin release ma-cle.key mots-reperes
cd mots-reperes
gh release create v0.1.0 dist/*
```

Sans l'outil `gh`, créez la publication `v0.1.0` sur le site de GitHub et ajoutez-y les quatre
fichiers du dossier `dist`.

C'est tout : n'importe qui peut l'installer avec `votre-pseudo/mots-reperes` dans
**Paramètres › Extensions › Ajouter depuis GitHub**.

Pour une mise à jour, augmentez `version` dans `plugin.toml` et recommencez avec le nouveau
numéro. TurboCord la propose tout seul. Si elle demande une nouvelle permission, il attend
l'accord de chacun.

## 7. Partager une liste d'extensions

Une liste regroupe plusieurs extensions, les vôtres ou celles des autres. C'est un dépôt
GitHub public avec un seul fichier, `registry/index.json` :

```json
{
  "schema": 1,
  "plugins": [
    {
      "id": "mots-reperes",
      "repo": "votre-pseudo/mots-reperes",
      "author": "Votre nom",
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
`votre-pseudo/le-depot-de-la-liste`. On peut en avoir jusqu'à vingt, et désactiver ou retirer
chacune ; celle de TurboCord peut seulement être désactivée.

- Vous pouvez ajouter `"key"` à une extension : la seconde ligne de son fichier `turbocord.pub`.
  TurboCord prévient alors si la première installation est signée par quelqu'un d'autre.
- Si deux listes proposent le même `id`, la première dans l'ordre des paramètres l'emporte.
- Être dans une liste ne donne aucun droit : chaque extension demande toujours l'accord de
  l'utilisateur.

## Si ça ne marche pas

| Ce que vous voyez | Pourquoi |
|---|---|
| `permission-denied` dans la console | La permission manque dans `plugin.toml` |
| Rien ne s'affiche | L'extension est désactivée, ou le message est de vous : l'exemple ignore les vôtres |
| L'extension s'arrête toute seule | Elle a échoué trois fois de suite : la console dit pourquoi |
| « Ce dépôt ne publie pas d'extension » | La publication GitHub n'est pas la plus récente, ou un des quatre fichiers manque |

## Aller plus loin

- [Toutes les permissions, tous les réglages et les limites](PLUGINS.md)
- [Tous les évènements et toutes les fonctions](../../wit/turbocord-plugin.wit)
- Deux vraies extensions à lire : [`typing-everywhere`](../../extensions/typing-everywhere/src/lib.rs)
  et [`deleted-messages`](../../extensions/deleted-messages/src/lib.rs), gardée comme exemple : TurboCord le
  fait maintenant lui-même
