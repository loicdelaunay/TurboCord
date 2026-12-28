# Extensions: the reference

[Français](fr/PLUGINS.md)

A plugin is a small WebAssembly program, written in Rust, that TurboCord runs in a
sandbox. It receives events and answers with decorations (avatars, badges,
colours) that the application draws itself. It has no access to the account token,
the disk or the network, except for what its permissions explicitly allow.

## Create

**To begin, follow [the step-by-step guide](CREATE_EXTENSION.md)**: it goes from an
empty folder to a published plugin. This page is the reference: everything a plugin can ask
for, and its limits.

## `plugin.toml`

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

## Permissions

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

## Limits

- 32 MB of memory, 250 ms per call, a file of 8 MB at most.
- `on_delete` must answer within 100 ms: past that, the message disappears.
- A plugin that fails starts over with an empty memory; after three failures in a
  row, or ten in a minute, it is disabled. Starting over gives back no quota.
- Nothing runs between two events. For a deadline, `set_timer` sends a single
  `Timer`, after one second at least.
- `TypingStop` is not guaranteed: forget someone ten seconds after their last
  `TypingStart`.
- 4000 decorations and 2000 deleted messages kept.

## Sign and publish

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
plugin with `owner/repo`, or [publish a list](CREATE_EXTENSION.md#7-share-a-list-of-extensions).
To be in the one of TurboCord, propose a line in
[`registry/index.json`](../registry/index.json) with `id`, `repo`, `name`,
`description`, `author` and `key` (the second line of `turbocord.pub`).
