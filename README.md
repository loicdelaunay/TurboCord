# TurboCord

[Français](#français) · [English](#english)

<img src="packaging/icon.png" width="96" alt="">

## Français

Un client de discussion de bureau, léger et natif, compatible avec Discord et avec les
serveurs qui parlent le même protocole. Il est écrit en Rust, sans navigateur embarqué.
L'interface reprend l'organisation de Discord, avec des finitions Material Design 3.

TurboCord est accompagné de son propre serveur, `turbocord-server`, pour héberger une
communauté chez soi. Le même client se connecte à plusieurs comptes et plusieurs
serveurs à la fois.

> **Avant de vous connecter à Discord.** TurboCord n'est ni fait, ni approuvé par
> Discord. Ses conditions d'utilisation n'autorisent pas les clients tiers avec un
> compte personnel : **votre compte peut être suspendu**. TurboCord ne se cache pas (il
> annonce son nom), n'agit que lorsque vous agissez, ne contourne aucun CAPTCHA, et ne
> réduit pas ce risque. Avec un serveur que vous hébergez, il n'existe pas.

### Où en est le projet

C'est une première version, à essayer plutôt qu'à adopter les yeux fermés.

- **Il n'y a ni voix, ni vidéo, ni partage d'écran.** Pas de version Android non plus.
- Le client a été essayé sous Linux (X11, rendu logiciel) avec `turbocord-server`.
- **Pas encore vérifié** : la connexion au vrai service Discord, Windows, macOS, Wayland,
  une vraie carte graphique. Ces parties sont écrites, mais personne ne les a encore vues
  fonctionner.
- Il n'y a pas encore de version publiée ni de clé de signature : les mises à jour
  automatiques sont donc inactives, et le catalogue d'extensions est vide de fichiers à
  installer tant que la première version n'est pas sortie.
- Acheter Nitro, les Quêtes et les Activités ne sont pas intégrés : ils ouvrent discord.com.

### Ce qu'il sait faire

- Salons, fils, forums, messages privés et groupes, réactions, sondages, fichiers,
  réponses, transfert, recherche, épingles, listes de membres.
- **Onglets**, comme dans un navigateur, même entre plusieurs serveurs.
- **Quatre densités**, d'ultra-compact (une ligne par message) à grand, ou automatique
  selon la largeur de la fenêtre.
- **Thèmes** : dix fournis, un éditeur avec aperçu immédiat, Material You depuis la couleur
  du système ou une image, import et partage sous forme d'un petit fichier texte.
- **Extensions** dans un bac à sable WebAssembly, avec des permissions acceptées une à une.
- **En arrière-plan** : fermer la fenêtre libère sa mémoire et garde la connexion ; les
  notifications permettent de répondre là où le bureau le propose.
- **Mode développeur** : requêtes et évènements en direct (jetons masqués), mesures,
  console des extensions, données brutes, permissions expliquées.
- Français et anglais.

### Installer

Les fichiers seront sur la page [Releases](https://github.com/loicdelaunay/TurboCord/releases)
dès la première version : AppImage ou archive pour Linux, zip pour Windows et macOS. En
attendant, il faut le compiler.

Linux demande glibc 2.35 ou plus récente et un pilote Vulkan ou OpenGL. Windows et macOS
avertiront au premier lancement : les programmes ne sont pas signés avec un certificat payant.

### Compiler

Il faut Rust 1.100 ou plus récent ; sous Linux, les paquets listés dans
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

```sh
git clone https://github.com/loicdelaunay/TurboCord
cd TurboCord
cargo build --release -p turbocord
target/release/turbocord
```

La première compilation dure plusieurs minutes.

### Héberger un serveur

`turbocord-server` est un seul programme, avec sa base de données intégrée, HTTPS
automatique et des inscriptions sur invitation.

```sh
cd TurboCord/deploy
echo "TURBOCORD_DOMAIN=chat.exemple.fr" > .env
docker compose run --rm server init --owner alice
docker compose up -d
```

Tout est expliqué pas à pas, avec et sans Docker, dans
[docs/SELF_HOSTING.md](docs/SELF_HOSTING.md).

### Extensions

**Paramètres › Extensions** montre le catalogue et accepte n'importe quel dépôt GitHub
(`propriétaire/dépôt`) qui publie une extension signée. Avant d'installer, TurboCord explique
ce qu'elle demande. Aucune extension ne voit vos jetons.

Deux sont fournies :

- **Saisie partout** : qui est en train d'écrire, à côté des salons et des serveurs.
- **Messages supprimés** : un message supprimé reste affiché en rouge, avec l'heure. Il n'est
  gardé qu'en mémoire et disparaît quand TurboCord se ferme.

Pour en écrire une : [docs/PLUGINS.md](docs/PLUGINS.md).

### Thèmes

**Paramètres › Apparence** pour choisir, modifier, créer, importer. Le format et les couleurs
sont décrits dans [docs/THEMES.md](docs/THEMES.md).

### Vie privée

- Aucune télémétrie, aucune statistique, aucun rapport envoyé.
- TurboCord ne contacte que : les serveurs que vous ajoutez, les images et fichiers des
  messages affichés, les services de GIF pour lesquels vous donnez une clé, et GitHub. GitHub
  n'est contacté que pour les mises à jour (désactivables, et inactives sans clé de signature),
  quand vous ouvrez la page des extensions, ou quand vous importez un thème depuis un lien.
- Une extension ne peut joindre que les domaines que vous avez acceptés. Elle s'y connecte
  directement, sans passer par le proxy du système.
- Les jetons de connexion restent dans le trousseau du système. Sans trousseau, ils ne durent
  que le temps de la session, et TurboCord vous le dit.

### Contribuer

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) d'abord, puis
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md), qui explique comment lancer l'application sur un
serveur de démonstration.

Licence [GPL-3.0](LICENSE) ; le kit de développement des extensions et les extensions
d'exemple sont sous licence MIT. Discord est une marque de Discord Inc., sans lien avec ce projet.

---

## English

A light, native desktop chat client, compatible with Discord and with servers that speak the
same protocol. It is written in Rust, without an embedded browser. The interface keeps the
structure of Discord, with a Material Design 3 finish.

TurboCord comes with its own server, `turbocord-server`, to host a community yourself. The same
client connects to several accounts and several servers at once.

> **Before you connect to Discord.** TurboCord is neither made nor approved by Discord. Its
> terms do not allow third-party clients with a personal account: **your account may be
> suspended**. TurboCord does not hide (it announces its name), only acts when you act, bypasses
> no CAPTCHA, and does not reduce that risk. With a server you host, there is none.

### Status

This is a first version, to try rather than to rely on blindly.

- **There is no voice, video or screen sharing.** No Android version either.
- The client was tried on Linux (X11, software rendering) with `turbocord-server`.
- **Not verified yet**: connecting to the real Discord service, Windows, macOS, Wayland, a real
  graphics card. These parts are written, but nobody has seen them work so far.
- There is no published version and no signing key yet: automatic updates are therefore
  inactive, and the extensions of the catalogue cannot be installed before the first release.
- Buying Nitro, Quests and Activities are not integrated: they open discord.com.

### What it does

- Channels, threads, forums, private and group messages, reactions, polls, files, replies,
  forwarding, search, pins, member lists.
- **Tabs**, like a browser, even across several servers.
- **Four densities**, from super compact (one line per message) to large, or automatic by the
  width of the window.
- **Themes**: ten included, an editor with a live preview, Material You from the colour of the
  system or a picture, imported and shared as one small text file.
- **Extensions** in a WebAssembly sandbox, with permissions accepted one by one.
- **In the background**: closing the window gives its memory back and keeps the connection;
  notifications can be answered where the desktop offers it.
- **Developer mode**: live requests and events (tokens masked), measures, extension console, raw
  data, explained permissions.
- French and English.

### Install

Files will be on the [Releases](https://github.com/loicdelaunay/TurboCord/releases) page from the
first version on: AppImage or archive for Linux, zip for Windows and macOS. Until then, build it.

Linux needs glibc 2.35 or newer and a Vulkan or OpenGL driver. Windows and macOS will warn at the
first launch: the programs are not signed with a paid certificate.

### Build

Rust 1.100 or newer; on Linux, the packages listed in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

```sh
git clone https://github.com/loicdelaunay/TurboCord
cd TurboCord
cargo build --release -p turbocord
target/release/turbocord
```

The first build takes several minutes.

### Host a server

`turbocord-server` is a single program with its database inside, automatic HTTPS and registration
by invitation. [docs/SELF_HOSTING.md](docs/SELF_HOSTING.md) explains it step by step, with and
without Docker.

### Extensions

**Settings › Extensions** shows the catalogue and accepts any GitHub repository (`owner/repo`)
that publishes a signed extension. TurboCord explains what it asks for before installing it. No
extension ever sees your tokens. Two are provided:

- **Typing everywhere**: who is typing, next to channels and servers.
- **Deleted messages**: a deleted message stays in red, with the time. It is only kept in memory
  and goes away when TurboCord closes.

To write one: [docs/PLUGINS.md](docs/PLUGINS.md).

### Themes

**Settings › Appearance** to choose, change, create and import. The format and the colours are
described in [docs/THEMES.md](docs/THEMES.md).

### Privacy

- No telemetry, no statistics, no reports.
- TurboCord only contacts: the servers you add, the pictures and files of the messages shown, the
  GIF services you gave a key for, and GitHub. GitHub is only contacted for updates (which can be
  turned off, and are inactive without a signing key), when you open the page of the extensions,
  or when you import a theme from a link.
- An extension can only reach the domains you accepted. It connects to them directly, not through
  the proxy of the system.
- Login tokens stay in the keyring of the system. Without a keyring they last for the session, and
  TurboCord says so.

### Contributing

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) first, then [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md),
which explains how to run the application against a demo server.

Licence: [GPL-3.0](LICENSE); the extension SDK and the example extensions are MIT. Discord is a
trademark of Discord Inc., which has nothing to do with this project.
