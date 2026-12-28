<div align="center">

<img src="../../packaging/icon.png" width="112" alt="">

# TurboCord

**Un client compatible Discord, léger, natif et sans télémétrie.<br>
Vos guildes Discord et votre propre serveur, dans la même fenêtre.**

![Rust](https://img.shields.io/badge/Rust-natif-B7410E?logo=rust&logoColor=white)
![Material Design 3](https://img.shields.io/badge/Material_Design-3-6750A4?logo=materialdesign&logoColor=white)
![Systèmes](https://img.shields.io/badge/Linux_·_Windows_·_macOS-0A5F74)
![Télémétrie](https://img.shields.io/badge/télémétrie-aucune-2E7D32)
[![Licence](https://img.shields.io/badge/licence-GPL--3.0-555)](../../LICENSE)

[Fonctionnalités](#-fonctionnalités) · [Installer](#-installer) · [Votre serveur](#-héberger-votre-propre-serveur) · [Extensions](#-extensions) · [Thèmes](#-thèmes) · [English](../../README.md)

<img src="images/overview.webp" width="900" alt="TurboCord en thème sombre : guildes de deux serveurs à gauche, onglets en haut, conversation au centre, membres à droite">

</div>

> [!IMPORTANT]
> **TurboCord est en plein développement : aucune version n'est encore à télécharger.**
> Les fonctions marquées 🚧 attendent la première version publiée, celles marquées 🔭 viendront plus tard.

## ✨ Fonctionnalités

### 💬 Tout pour discuter
- Guildes, salons, fils, forums, annonces, messages privés et groupes
- Réponses, modifications, réactions, sondages, fichiers, messages épinglés, transferts et recherche
- Mise en forme complète : code coloré, spoilers, citations, listes, mentions
- Commandes slash, boutons et menus des bots, accès rapide avec <kbd>Ctrl</kbd> <kbd>K</kbd>
- GIF de plusieurs sources : Discord, KLIPY et GIPHY (avec votre propre clé gratuite), vos favoris et un dossier de votre ordinateur
- 🔭 Salons vocaux, puis vidéo et partage d'écran, sur Discord et sur votre propre serveur ([ce qui est prévu](ROADMAP.md))

### 🛠️ Tout pour gérer vos guildes
- Rôles, permissions, salons, catégories, emojis, autocollants, webhooks, invitations et événements
- Modération : expulsions, bannissements, exclusions temporaires et journal d'audit
- Votre compte : profil, double authentification, appareils connectés et confidentialité

### 🌐 Plusieurs serveurs, une seule fenêtre
- Discord **et** des serveurs indépendants connectés en même temps, dans la même barre de guildes
- Un badge montre d'où vient chaque guilde, et chaque action part toujours vers le bon serveur
- Plusieurs comptes à la fois

### 🗂️ De vrais onglets
- Ouvrez un salon dans un nouvel onglet avec un clic du milieu
- Épinglez, déplacez, rouvrez un onglet fermé, revenez en arrière : comme dans un navigateur

### 🪟 Une vue partagée
<img src="images/split-view.webp" alt="Trois conversations côte à côte, sur deux serveurs différents">

- Glissez un onglet, un salon ou un message privé vers un bord de la fenêtre : la vue se partage, comme dans VS Code
- Jusqu'à six volets côte à côte ou l'un au-dessus de l'autre, chacun avec ses onglets et son message en cours
- Des conversations de serveurs différents sous les yeux en même temps, retrouvées au redémarrage

### 🎨 À votre goût
- La structure de Discord que vous connaissez déjà, avec les finitions de Material Design 3
- 10 thèmes fournis, en clair et en sombre
- Quatre tailles d'affichage : **super compact**, **compact**, **normal** et **large**
- Éditeur de thème avec aperçu en direct, et couleurs Material You tirées de votre système ou d'une image

| Clair | Super compact | Large |
|:---:|:---:|:---:|
| <img src="images/light.webp" alt="Thème Forest clair, taille normale"> | <img src="images/super-compact.webp" alt="Thème Ocean sombre, une ligne par message"> | <img src="images/large.webp" alt="Thème Pastel clair, grands éléments"> |

### 🧩 Extensible
- Des extensions en Rust, rapides et isolées, qui annoncent les permissions qu'elles demandent
- Plusieurs listes d'extensions : ajoutez celles de la communauté, désactivez-les ou publiez la vôtre sur GitHub
- Deux déjà écrites : **Saisie partout** (qui est en train d'écrire, dans tous les salons) et **Messages supprimés**
- Installation, réglages et activation depuis l'application, ou depuis un dossier pour créer la vôtre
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

Pour essayer dès maintenant, il faut [Rust](https://rustup.rs) et, sous Linux, les paquets listés dans le [guide de développement](DEVELOPMENT.md) :

```sh
git clone https://github.com/loicdelaunay/TurboCord
cd TurboCord
cargo run --release -p turbocord
```

> [!NOTE]
> TurboCord n'a été essayé à la main que sous Linux pour l'instant. Sous Windows et macOS, il est compilé et testé automatiquement, mais personne ne l'y a encore utilisé.

## ⚠️ Avec votre compte Discord

TurboCord n'est ni affilié à Discord, ni approuvé par Discord. **Discord n'autorise pas les clients tiers sur les comptes d'utilisateurs : votre compte pourrait être suspendu.** L'application vous le rappelle avant la première connexion.

TurboCord se présente sous son vrai nom, n'automatise rien et ne contourne aucun captcha. Votre session est gardée dans le trousseau de votre système, jamais dans un fichier en clair. La connexion au vrai Discord n'a pas encore été testée.

## 🏠 Héberger votre propre serveur

`turbocord-server` est un petit serveur compatible, écrit en Rust, à installer chez vous ou sur un VPS :

- un seul programme et une base SQLite, sans autre service à installer
- HTTPS automatique
- inscription **sur invitation**
- rôles, permissions, fils, forums, fichiers, recherche, webhooks, journal d'audit et double authentification

Tout est expliqué dans le [guide d'hébergement](SELF_HOSTING.md).

## 🧩 Extensions

Une extension est un seul fichier WebAssembly. Elle ne peut lire ni votre session, ni vos fichiers, et ne fait que ce que vous avez autorisé.

Pour créer la vôtre, suivez le [guide pas à pas](CREATE_EXTENSION.md) : du dossier vide à l'extension publiée. Tout le reste est dans la [référence](PLUGINS.md).

## 🎨 Thèmes

Un thème est un petit fichier texte, et une seule couleur suffit pour commencer :

```toml
id = "mon-theme"
name = "Mon thème"
seed = "#7C4DFF"
```

Toutes les options sont dans le [guide des thèmes](THEMES.md).

## 🛠️ Contribuer

L'[architecture](ARCHITECTURE.md) et le [guide de développement](DEVELOPMENT.md) expliquent comment le projet est construit et comment le lancer avec un serveur de démonstration.

La documentation est en anglais dans `docs`, avec un dossier pour chaque autre langue, comme celui-ci.

TurboCord est un logiciel libre sous licence [GPL-3.0](../../LICENSE). Le kit de création d'extensions est sous licence [MIT](../../crates/plugin-sdk/LICENSE).

Discord est une marque de Discord Inc.
