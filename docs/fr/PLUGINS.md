# Extensions : la référence

[English](../PLUGINS.md)

Une extension est un petit programme WebAssembly, écrit en Rust, que TurboCord
exécute dans un bac à sable. Elle reçoit des évènements, et répond par des
décorations (avatars, pastilles, couleurs) que l'application dessine elle-même.
Elle n'a accès ni au token du compte, ni au disque, ni au réseau, sauf ce que ses
permissions autorisent explicitement.

## Créer

**Pour débuter, suivez [le guide pas à pas](CREATE_EXTENSION.md)** : il va du dossier vide à
l'extension publiée. Cette page est la référence : tout ce qu'une extension peut demander,
et ses limites.

## `plugin.toml`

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

## Permissions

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

Aucune permission ne donne le token, l'API de Discord ou l'historique des
salons. Une extension ne peut pas envoyer de message d'elle-même : chaque
commande en autorise un seul, dans son salon, pendant 30 secondes.

## Limites

- 32 Mo de mémoire, 250 ms par appel, fichier de 8 Mo au plus.
- `on_delete` doit répondre en moins de 100 ms : au-delà, le message disparaît.
- Une extension qui échoue recommence avec une mémoire vide ; après trois échecs
  de suite, ou dix en une minute, elle est désactivée. Recommencer ne rend aucun quota.
- Rien ne tourne entre deux évènements. Pour une échéance, `set_timer` envoie un
  seul `Timer`, après une seconde au minimum.
- `TypingStop` n'est pas garanti : oubliez quelqu'un dix secondes après son
  dernier `TypingStart`.
- 4000 décorations et 2000 messages supprimés conservés.

## Signer et publier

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

La publication doit être la plus récente du dépôt. N'importe qui peut
alors installer l'extension avec `proprietaire/depot`, ou
[publier sa propre liste](CREATE_EXTENSION.md#7-partager-une-liste-dextensions). Pour
figurer dans celle de TurboCord, proposez une ligne dans [`registry/index.json`](../../registry/index.json)
avec `id`, `repo`, `name`, `description`, `author` et `key` (la seconde ligne de
`turbocord.pub`).
