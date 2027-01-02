# Create an extension

[Français](fr/CREATE_EXTENSION.md)

We are going to make **Watched words**: an extension that puts a star on each message that
contains a word of your choice. About thirty lines of Rust, and nothing to know about the
code of TurboCord.

## 1. Install the tools

You need [Rust](https://rustup.rs), then these two commands, only once:

```sh
rustup target add wasm32-unknown-unknown
cargo install --git https://github.com/loicdelaunay/TurboCord turbocord-plugin-host \
    --no-default-features --features tool
```

## 2. Create the project

```sh
turbocord-plugin new watched-words
```

Two files matter:

| File | What it holds |
|---|---|
| `plugin.toml` | The name of the extension, what it may do and its settings |
| `src/lib.rs` | Its code |

The name of the folder becomes its identifier. Choose it well: it never changes afterwards.

## 3. Say what it is: `plugin.toml`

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

## 4. Write the code: `src/lib.rs`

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

## 5. Try it

```sh
turbocord-plugin build watched-words
```

In TurboCord:

1. **Settings › Advanced**: turn the developer mode on.
2. **Settings › Extensions › Load a local folder**: choose `watched-words`.
3. Accept its permissions, then wait for a message with the word "rust".

While the developer mode is on, each `turbocord-plugin build` reloads the extension. The
console (**Ctrl+Shift+I**) shows what it writes, its errors and the time it takes.

## 6. Publish it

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

## 7. Share a list of extensions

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
turned off or removed; the one of TurboCord can only be turned off.

- You can add a `"key"` to an extension: the second line of its `turbocord.pub` file.
  TurboCord then warns when the first installation is signed by someone else.
- When two lists offer the same `id`, the first one in the settings wins.
- Being in a list gives no right: each extension still asks for the agreement of the user.

## When it does not work

| What you see | Why |
|---|---|
| `permission-denied` in the console | The permission is missing from `plugin.toml` |
| Nothing shows up | The extension is off, or the message is yours: the example ignores those |
| The extension stops on its own | It failed three times in a row: the console says why |
| "This repository does not publish an extension" | The GitHub release is not the latest one, or one of the four files is missing |

## Going further

- [Every permission, every setting and the limits](PLUGINS.md)
- [Every event and every function](../wit/turbocord-plugin.wit)
- Two real extensions to read: [`typing-everywhere`](../extensions/typing-everywhere/src/lib.rs)
  and [`deleted-messages`](../extensions/deleted-messages/src/lib.rs), kept as an example: TurboCord now does
  this by itself
