<div align="center">

<img src="packaging/icon.png" width="112" alt="">

# TurboCord

**Un client compatible Discord, léger, natif et sans télémétrie.<br>
Tes guildes Discord et ton propre serveur, dans la même fenêtre.**

![Rust](https://img.shields.io/badge/Rust-natif-B7410E?logo=rust&logoColor=white)
![Material Design 3](https://img.shields.io/badge/Material_Design-3-6750A4?logo=materialdesign&logoColor=white)
![Systèmes](https://img.shields.io/badge/Linux_·_Windows_·_macOS-0A5F74)
![Télémétrie](https://img.shields.io/badge/télémétrie-aucune-2E7D32)
[![Licence](https://img.shields.io/badge/licence-GPL--3.0-555)](LICENSE)

[Fonctionnalités](#-fonctionnalités) · [Installer](#-installer) · [Ton serveur](#-héberge-ton-propre-serveur) · [Extensions](#-extensions) · [Thèmes](#-thèmes) · [English](#-english)

<img src="docs/images/apercu.webp" width="900" alt="TurboCord en thème sombre : guildes de deux serveurs à gauche, onglets en haut, conversation au centre, membres à droite">

</div>

> [!IMPORTANT]
> **TurboCord est en plein développement : aucune version n'est encore à télécharger.**
> Les fonctions marquées 🚧 attendent la première version publiée, celles marquées 🔭 viendront plus tard.

## ✨ Fonctionnalités

### 💬 Tout pour discuter
- Guildes, salons, fils, forums, annonces, messages privés et groupes
- Réponses, modifications, réactions, sondages, fichiers, messages épinglés, transferts et recherche
- Mise en forme complète : code coloré, spoilers, citations, listes, mentions
- Commandes slash, boutons et menus des bots, recherche rapide avec <kbd>Ctrl</kbd> <kbd>K</kbd>
- Traducteur intégré, sur ton ordinateur : aucun texte n'en sort, et tu ne télécharges que tes langues
- GIF de plusieurs sources : Discord, KLIPY et GIPHY (avec ta propre clé gratuite), tes favoris et un dossier de ton ordinateur
- 🔭 Salons vocaux, puis vidéo et partage d'écran, sur Discord et sur ton propre serveur ([ce qui est prévu](docs/ROADMAP.md))

### 🛠️ Tout pour gérer tes serveurs
- Rôles, permissions, salons, catégories, emojis, stickers, webhooks, invitations et événements
- Modération : exclusions, bannissements, mises en sourdine et journal d'audit
- Ton compte : profil, double authentification, appareils connectés et confidentialité

### 🌐 Plusieurs serveurs, une seule fenêtre
- Discord **et** des serveurs indépendants connectés en même temps, dans la même barre de guildes
- Un badge montre d'où vient chaque guilde, et chaque action part toujours vers le bon serveur
- Plusieurs comptes à la fois

### 🗂️ De vrais onglets
- Ouvre un salon dans un nouvel onglet avec un clic du milieu
- Épingle, déplace, rouvre un onglet fermé, reviens en arrière : comme dans un navigateur

### 🪟 Une vue partagée
<img src="docs/images/vue-partagee.webp" alt="Trois conversations côte à côte, sur deux serveurs différents">

- Glisse un onglet, un salon ou un message privé vers un bord de la fenêtre : la vue se partage, comme dans VS Code
- Jusqu'à six volets côte à côte ou l'un au-dessus de l'autre, chacun avec ses onglets et son message en cours
- Des conversations de serveurs différents sous les yeux en même temps, retrouvées au redémarrage

### 🎨 À ton goût
- La structure de Discord que tu connais déjà, avec les finitions de Material Design 3
- 10 thèmes fournis, en clair et en sombre
- Quatre tailles d'affichage : **super compact**, **compact**, **normal** et **large**
- Éditeur de thème avec aperçu en direct, et couleurs Material You tirées de ton système ou d'une image

| Clair | Super compact | Large |
|:---:|:---:|:---:|
| <img src="docs/images/clair.webp" alt="Thème Forest clair, taille normale"> | <img src="docs/images/super-compact.webp" alt="Thème Ocean sombre, une ligne par message"> | <img src="docs/images/large.webp" alt="Thème Pastel clair, grands éléments"> |

### 🧩 Extensible
- Des extensions en Rust, rapides et isolées, qui annoncent les permissions qu'elles demandent
- Plusieurs listes d'extensions : ajoute celles de la communauté, coupe-les ou publie la tienne sur GitHub
- Deux déjà écrites : **Saisie partout** (qui est en train d'écrire, dans tous les salons) et **Messages supprimés**
- Installation, réglages et activation depuis l'application, ou depuis un dossier pour créer la tienne
- 🚧 Catalogue intégré, et installation depuis n'importe quel dépôt GitHub

### ⚡ Léger et discret
- Application native en Rust : pas de navigateur embarqué
- Rien n'est redessiné quand rien ne bouge
- **Aucune télémétrie**, aucun compte TurboCord, aucune statistique
- Fonctionnement en arrière-plan sans fenêtre, avec notifications
- 🚧 Mises à jour automatiques et signées, pour l'application et ses extensions

### 🤓 Mode développeur
- Performances en direct, inspecteur réseau, données brutes des messages et console des extensions

## 📦 Installer

Il n'y a pas encore de version prête à l'emploi. Elles paraîtront dans les [Releases](https://github.com/loicdelaunay/TurboCord/releases).

Pour essayer dès maintenant, il faut [Rust](https://rustup.rs) et, sous Linux, les paquets listés dans le [guide de développement](docs/DEVELOPMENT.md) :

```sh
git clone https://github.com/loicdelaunay/TurboCord
cd TurboCord
cargo run --release -p turbocord
```

> [!NOTE]
> TurboCord n'a été essayé que sous Linux pour l'instant. Windows et macOS sont prévus, mais pas encore vérifiés.

## ⚠️ Avec ton compte Discord

TurboCord n'est ni affilié à Discord, ni approuvé par Discord. **Discord n'autorise pas les clients tiers sur les comptes d'utilisateurs : ton compte pourrait être suspendu.** L'application te le rappelle avant la première connexion.

TurboCord se présente sous son vrai nom, n'automatise rien et ne contourne aucun captcha. Ta session est gardée dans le trousseau de ton système, jamais dans un fichier en clair. La connexion au vrai Discord n'a pas encore été testée.

## 🏠 Héberge ton propre serveur

`turbocord-server` est un petit serveur compatible, écrit en Rust, à installer chez toi ou sur un VPS :

- un seul programme et une base SQLite, sans autre service à installer
- HTTPS automatique
- inscription **sur invitation**
- rôles, permissions, fils, forums, fichiers, recherche, webhooks, journal d'audit et double authentification

Tout est expliqué dans le [guide d'hébergement](docs/SELF_HOSTING.md).

## 🧩 Extensions

Une extension est un seul fichier WebAssembly. Elle ne peut lire ni ta session, ni tes fichiers, et ne fait que ce que tu as autorisé.

Pour créer la tienne, suis le [guide pas à pas](docs/CREATE_EXTENSION.md) : du dossier vide à l'extension publiée. Tout le reste est dans la [référence](docs/PLUGINS.md).

## 🎨 Thèmes

Un thème est un petit fichier texte, et une seule couleur suffit pour commencer :

```toml
id = "mon-theme"
name = "Mon thème"
seed = "#7C4DFF"
```

Toutes les options sont dans le [guide des thèmes](docs/THEMES.md).

## 🛠️ Contribuer

L'[architecture](docs/ARCHITECTURE.md) et le [guide de développement](docs/DEVELOPMENT.md) expliquent comment le projet est construit et comment le lancer avec un serveur de démonstration.

TurboCord est un logiciel libre sous licence [GPL-3.0](LICENSE). Le kit de création d'extensions est sous licence [MIT](crates/plugin-sdk/LICENSE).

---

## 🇬🇧 English

**TurboCord is a light, native, telemetry-free desktop client compatible with Discord. Your Discord guilds and your own server live in the same window.**

It is under heavy development: there is nothing to download yet, and it has only been tried on Linux so far.

- **Chat:** guilds, channels, threads, forums, private messages, reactions, polls, files and search
- **Several servers at once:** Discord and independent servers in one guild bar; every action goes to the right one
- **Split view:** drag a tab, a channel or a private message to an edge of the window, as in VS Code. Up to six panes, each on the server of its own conversation
- **Real tabs**, ten Material Design 3 themes and four display sizes
- **Your own server:** one small program with SQLite, automatic HTTPS and registration by invitation ([guide](docs/SELF_HOSTING.md))
- **Extensions in Rust:** fast, isolated, with explicit permissions, from as many lists as you like ([step-by-step guide](docs/CREATE_EXTENSION.md#english), [reference](docs/PLUGINS.md))
- **Built-in translator:** runs on your computer, no text leaves it, and you only download your languages
- **Also:** slash commands, several GIF sources, server and account settings, moderation, theme editor, background mode, developer tools
- **Waiting for the first release:** extension catalogue and signed automatic updates
- **Later:** voice, then video and screen sharing, on Discord and on your own server ([roadmap](docs/ROADMAP.md), in French)

> [!WARNING]
> TurboCord is not affiliated with or endorsed by Discord. Discord does not allow third-party clients on user accounts: **your account could be suspended.** Signing in to the real Discord has not been tested yet.

Discord is a trademark of Discord Inc.
