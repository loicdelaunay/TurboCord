# Plugins / Extensions

[Français](#français) · [English](#english)

## Français

Une extension est un petit programme WebAssembly, écrit en Rust, que TurboCord
exécute dans un bac à sable. Elle reçoit des évènements, et répond par des
décorations (avatars, pastilles, couleurs) que l'application dessine elle-même.
Elle n'a accès ni au jeton du compte, ni au disque, ni au réseau, sauf ce que ses
permissions autorisent explicitement.

### Créer

Il faut Rust, sa cible WebAssembly, et un seul outil :

```sh
rustup target add wasm32-unknown-unknown
cargo install --git https://github.com/loicdelaunay/TurboCord turbocord-plugin-host \
    --no-default-features --features tool

turbocord-plugin new mon-extension
turbocord-plugin build mon-extension      # écrit dist/plugin.wasm
```

Le projet contient `plugin.toml` (qui est l'extension, ce qu'elle demande, ses
réglages) et `src/lib.rs`. Voir aussi les deux extensions fournies,
[`typing-everywhere`](../extensions/typing-everywhere) et
[`deleted-messages`](../extensions/deleted-messages).

```rust
use turbocord_plugin_sdk::*;

#[derive(Default)]
struct Dice;

impl Plugin for Dice {
    fn on_event(&mut self, event: Event) {
        if let Event::Command(command) = event {
            let _ = command.reply(&format!("{}", now() % 6 + 1));
        }
    }
}

export_plugin!(Dice);
```

### Essayer

Dans TurboCord, activez le mode développeur puis installez le dossier du projet.
Tant que ce mode est actif, chaque `turbocord-plugin build` recharge l'extension.
La console affiche ce qu'elle écrit avec `log`, ses erreurs et le temps qu'elle
consomme.

### `plugin.toml`

| Champ | Rôle |
|---|---|
| `id` | Identifiant définitif : `a-z`, `0-9` et `-`, de 3 à 64 caractères |
| `name`, `description` | Un texte, ou `{ en = "…", fr = "…" }` |
| `version` | Version sémantique, à augmenter à chaque publication |
| `api` | Version de l'interface visée : `"0.1"` |
| `repo` | `proprietaire/depot`, ou `proprietaire/depot#nom` si le dépôt publie plusieurs extensions |
| `permissions` | Voir plus bas |
| `[[commands]]` | `name`, `description`, `arguments` (facultatif) : une commande `/name` |
| `[[settings]]` | Un réglage, affiché par TurboCord sur une page native |

Les réglages ont `key`, `label`, `help` (facultatif), `default` et un `type` :

- `bool` ;
- `number`, avec `min`, `max` et `step` (facultatif), en nombres entiers ;
- `choice`, avec `options = [{ value = "a", label = "A" }]` ;
- `text`, avec `max-length` (facultatif).

`bool_setting("key")`, `number_setting` et `text_setting` lisent la valeur
courante ; l'évènement `SettingsChanged` annonce un changement.

### Permissions

L'utilisateur accepte chaque permission à l'installation, et chaque nouvelle
permission lors d'une mise à jour. Demandez-en le moins possible.

| Permission | Donne |
|---|---|
| `messages.read` | Messages créés, modifiés, et identifiants des messages supprimés |
| `messages.deleted` | `on_delete` : le message supprimé, et le choix de le laisser à l'écran |
| `messages.send` | `command.send` : un message, en réaction à une commande tapée par l'utilisateur |
| `typing` | Qui est en train d'écrire |
| `presence` | Changements de statut |
| `ui.decorations` | `decorate`, et le salon ouvert (`Focus`) |
| `commands` | Commandes et messages locaux |
| `notifications` | `toast` et `notify`, 30 par minute au total avec les messages locaux |
| `storage` | Des textes par clé, 1 Mo au total |
| `http:api.exemple.com` | `fetch` en HTTPS vers ce domaine ; `http:*.exemple.com` pour ses sous-domaines |

Aucune permission ne donne le jeton, l'API de Discord ou l'historique des
salons. Une extension ne peut pas envoyer de message d'elle-même : chaque
commande en autorise un seul, dans son salon, pendant 30 secondes.

### Limites

- 32 Mo de mémoire, 250 ms par appel, fichier de 8 Mo au plus.
- `on_delete` doit répondre en moins de 100 ms : au-delà, le message disparaît.
- Une extension qui échoue recommence avec une mémoire vide ; après trois échecs
  de suite elle est désactivée.
- Rien ne tourne entre deux évènements. Pour une échéance, `set_timer` envoie un
  seul `Timer`, après une seconde au minimum.
- `TypingStop` n'est pas garanti : oubliez quelqu'un dix secondes après son
  dernier `TypingStart`.
- 4000 décorations et 2000 messages supprimés conservés.

### Signer et publier

Les mises à jour sont signées. Créez une clé une fois pour toutes et gardez-en une
copie : si vous la perdez, vos utilisateurs devront confirmer le changement de clé.

```sh
turbocord-plugin key mon-extension.key              # à ne jamais publier
turbocord-plugin release mon-extension.key .        # compile et signe
gh release create v0.1.0 dist/*
```

`release` écrit dans `dist/` : `plugin.wasm`, `turbocord.json` (version, taille,
empreinte, permissions), sa signature `turbocord.json.minisig` et la clé publique
`turbocord.pub`. Avec `depot#nom`, les fichiers sont préfixés par `nom`. L'adresse
de téléchargement suppose l'étiquette `v<version>` ; sinon donnez-la en dernier :
`turbocord-plugin release cle dossier etiquette`.

La publication doit être la plus récente du dépôt (« Latest »). N'importe qui peut
alors installer l'extension avec `proprietaire/depot`. Pour figurer dans le
catalogue, proposez une ligne dans [`registry/index.json`](../registry/index.json)
avec `id`, `repo`, `name`, `description`, `author` et `key` (la seconde ligne de
`turbocord.pub`).

---

## English

A plugin is a small WebAssembly program, written in Rust, that TurboCord runs in a
sandbox. It receives events and answers with decorations (avatars, badges,
colours) that the application draws itself. It has no access to the account token,
the disk or the network, except for what its permissions explicitly allow.

### Create

You need Rust, its WebAssembly target, and a single tool:

```sh
rustup target add wasm32-unknown-unknown
cargo install --git https://github.com/loicdelaunay/TurboCord turbocord-plugin-host \
    --no-default-features --features tool

turbocord-plugin new my-plugin
turbocord-plugin build my-plugin          # writes dist/plugin.wasm
```

The project holds `plugin.toml` (what the plugin is, what it asks for, its
settings) and `src/lib.rs`. See also the two plugins provided,
[`typing-everywhere`](../extensions/typing-everywhere) and
[`deleted-messages`](../extensions/deleted-messages).

```rust
use turbocord_plugin_sdk::*;

#[derive(Default)]
struct Dice;

impl Plugin for Dice {
    fn on_event(&mut self, event: Event) {
        if let Event::Command(command) = event {
            let _ = command.reply(&format!("{}", now() % 6 + 1));
        }
    }
}

export_plugin!(Dice);
```

### Try

In TurboCord, turn the developer mode on, then install the folder of the project.
While that mode is on, each `turbocord-plugin build` reloads the plugin. The
console shows what it writes with `log`, its errors and the time it takes.

### `plugin.toml`

| Field | Meaning |
|---|---|
| `id` | Permanent identifier: `a-z`, `0-9` and `-`, 3 to 64 characters |
| `name`, `description` | A text, or `{ en = "…", fr = "…" }` |
| `version` | Semantic version, to increase with each release |
| `api` | Version of the interface it was written for: `"0.1"` |
| `repo` | `owner/repo`, or `owner/repo#name` when the repository publishes several plugins |
| `permissions` | See below |
| `[[commands]]` | `name`, `description`, `arguments` (optional): a `/name` command |
| `[[settings]]` | A setting, shown by TurboCord on a native page |

Settings have a `key`, a `label`, a `help` (optional), a `default` and a `type`:

- `bool`;
- `number`, with `min`, `max` and `step` (optional), as integers;
- `choice`, with `options = [{ value = "a", label = "A" }]`;
- `text`, with `max-length` (optional).

`bool_setting("key")`, `number_setting` and `text_setting` read the current value;
the `SettingsChanged` event announces a change.

### Permissions

The user accepts each permission at installation, and each new one when an update
asks for it. Ask for as little as possible.

| Permission | Gives |
|---|---|
| `messages.read` | Messages created and edited, and identifiers of deleted ones |
| `messages.deleted` | `on_delete`: the deleted message, and the choice to leave it on screen |
| `messages.send` | `command.send`: one message, in reaction to a command typed by the user |
| `typing` | Who is typing |
| `presence` | Status changes |
| `ui.decorations` | `decorate`, and the open channel (`Focus`) |
| `commands` | Commands and local messages |
| `notifications` | `toast` and `notify`, 30 a minute in total with local messages |
| `storage` | Texts by key, 1 MB in total |
| `http:api.example.com` | `fetch` over HTTPS to this domain; `http:*.example.com` for its subdomains |

No permission gives the token, the Discord API or the history of channels. A
plugin cannot send a message on its own: each command allows a single one, in its
channel, for 30 seconds.

### Limits

- 32 MB of memory, 250 ms per call, a file of 8 MB at most.
- `on_delete` must answer within 100 ms: past that, the message disappears.
- A plugin that fails starts over with an empty memory; after three failures in a
  row, or ten in a minute, it is disabled. Starting over gives back no quota.
- Nothing runs between two events. For a deadline, `set_timer` sends a single
  `Timer`, after one second at least.
- `TypingStop` is not guaranteed: forget someone ten seconds after their last
  `TypingStart`.
- 4000 decorations and 2000 deleted messages kept.

### Sign and publish

Updates are signed. Create one key, once, and keep a copy: if you lose it, your
users will have to confirm the change of key.

```sh
turbocord-plugin key my-plugin.key                  # never publish it
turbocord-plugin release my-plugin.key .            # builds and signs
gh release create v0.1.0 dist/*
```

`release` writes to `dist/`: `plugin.wasm`, `turbocord.json` (version, size, hash,
permissions), its signature `turbocord.json.minisig` and the public key
`turbocord.pub`. With `repo#name`, the files are prefixed with `name`. The download
address assumes the tag `v<version>`; otherwise give it last:
`turbocord-plugin release key folder tag`.

The release must be the latest one of the repository. Anyone can then install the
plugin with `owner/repo`. To be listed in the catalogue, propose a line in
[`registry/index.json`](../registry/index.json) with `id`, `repo`, `name`,
`description`, `author` and `key` (the second line of `turbocord.pub`).
