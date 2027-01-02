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

[Fonctionnalités](#-fonctionnalités) · [Comparaison](#-face-aux-autres) · [Installer](#-installer) · [Votre serveur](#-héberger-votre-propre-serveur) · [Extensions](#-extensions) · [Thèmes](#-thèmes) · [English](../../README.md)

<img src="images/overview.webp" width="900" alt="TurboCord en thème sombre : guildes de deux serveurs à gauche, onglets en haut, conversation au centre, membres à droite">

</div>

> [!IMPORTANT]
> **TurboCord est en plein développement : aucune version n'est encore à télécharger.**
> Les fonctions marquées 🚧 attendent la première version publiée.

## ✨ Fonctionnalités

### 💬 Tout pour discuter
- Guildes, salons, fils, forums, annonces, messages privés et groupes
- Réponses, modifications, réactions, sondages, fichiers, messages épinglés, transferts et recherche
- Mise en forme complète : code coloré, spoilers, citations, listes, mentions
- Commandes slash, boutons et menus des bots
- **Tout rechercher** avec <kbd>Maj</kbd> <kbd>Maj</kbd> : lieux, personnes, messages, réglages et actions
- GIF de plusieurs sources : Discord, KLIPY et GIPHY (avec votre propre clé gratuite), vos favoris et un dossier de votre ordinateur

### 🎁 Intégré, chaque fonction avec son interrupteur
<img src="images/translator.webp" alt="Des messages en allemand, en anglais et en espagnol avec leur traduction française dessous, et le contrôle des médias au-dessus du nom">

- **Traducteur local**, 21 langues : les messages et ce que vous écrivez, traduits sur votre ordinateur. Vous ne téléchargez que les langues voulues, et tout peut se traduire au fur et à mesure
- **Messages vocaux en texte**, dans environ 70 langues, reconnues sur votre ordinateur et traduites si vous voulez
- **Notes de vocal** : ce que dit une personne, ou tout un salon avec les arrivées et les départs, à relire comme une conversation. Seul le texte est gardé, et un signe rappelle que c'est en cours
- **Galerie** de toutes les images d'une conversation, avec zoom net, copie, téléchargement et recherche inversée dans votre navigateur
- **Fichiers trop lourds** optimisés avant l'envoi : images, sons et vidéos, sur votre ordinateur
- **Textes longs** découpés proprement en plusieurs messages, blocs de code compris
- **Saisie invisible**, et **tout marquer comme lu** en un clic, sur tous vos serveurs à la fois
- **Contrôle des médias** au-dessus de votre nom, pour ce qui est en lecture sur votre ordinateur (Linux et Windows)
- Les emojis inutilisables sans Nitro sont masqués dans le sélecteur

### 🛠️ Tout pour gérer vos guildes
- Rôles, permissions, salons, catégories, emojis, autocollants, webhooks, invitations et événements
- Modération : expulsions, bannissements, exclusions temporaires et journal d'audit
- Votre compte : profil, double authentification, appareils connectés et confidentialité

### 🌐 Plusieurs serveurs, une seule fenêtre
- Discord **et** des serveurs indépendants connectés en même temps, dans la même barre de guildes
- Un badge montre d'où vient chaque guilde, et chaque action part toujours vers le bon serveur
- Plusieurs comptes à la fois

### 🎙️ Les salons vocaux et les appels
<img src="images/voice.webp" alt="Un salon vocal avec cinq personnes, un cercle vert autour de celles qui parlent, et la durée de l’appel au-dessus du nom">

- Un clic pour rejoindre. Un cercle vert montre qui parle, et un compteur depuis combien de temps vous y êtes
- Chiffrés de bout en bout : même votre propre serveur ne peut pas écouter
- Appuyer pour parler, bruit et écho supprimés, un volume pour chaque personne jusqu'à 400 %
- L'appel continue quand vous fermez la fenêtre. Sur votre propre serveur, il trouve aussi son chemin là où un réseau bloque le vocal
- Des appels privés et de groupe qui sonnent, avec une notification pour y répondre quand la fenêtre est fermée

### 📺 Écrans et caméras
<img src="images/stream.webp" alt="Un appel où quelqu'un partage son écran, avec les caméras des autres au-dessous, à côté d'un salon textuel">

- Partagez un écran ou une seule fenêtre, avec son audio si vous voulez : jamais les voix de l'appel
- Regardez un ou plusieurs écrans dans un volet, à côté de vos conversations, dans toute la fenêtre ou en plein écran
- Des caméras dans un salon vocal comme dans un appel privé
- Ce que vous ne regardez pas n'est ni reçu ni décodé, et chaque vidéo est décodée dans un processus à part, sans droits
- Vous voyez toujours que vous partagez, et vous arrêtez d'un clic, même fenêtre fermée

⚠️ Le vocal, les appels et la vidéo ont été essayés entre des comptes de notre propre serveur, sous Linux, avec des images et des sons inventés. Sur Discord, un salon vocal a été rejoint depuis Windows ; **les appels privés, le partage et les caméras n'y ont pas encore été essayés**, ni rien sous macOS ou avec une vraie caméra.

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
- Une déjà écrite : **Saisie partout** (qui est en train d'écrire, dans tous les salons)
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

## 📊 Face aux autres

Les deux clients de Discord, et les cinq clients de la communauté écrits en Rust les plus suivis sur GitHub. ✅ existe · ⚠️ partiel ou différent · ❌ n'existe pas · ? non établi

| Fonction | **TurboCord** | [Discord](https://discord.com) | [Discord Phoenix](https://support.discord.com/hc/en-us/articles/45653406599575) | [Dorion](https://github.com/SpikeHD/Dorion) | [Serein](https://github.com/ViceVerse-cz/Serein) | [Concord](https://github.com/chojs23/concord) | [RustCord](https://github.com/VRonGitHub/RustCord) | [Yapfast](https://github.com/yapfast/yapfast) |
|---|:-:|:-:|:-:|:-:|:-:|:-:|:-:|:-:|
| Texte et fichiers | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Vocal et appels | ⚠️ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Vidéo, partage d'écran | ⚠️ | ✅ | ✅ | ✅ | ✅ | ⚠️ | ✅ | ✅ |
| Fils, forums | ✅ | ✅ | ✅ | ✅ | ✅ | ⚠️ | ✅ | ✅ |
| Recherche | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Commandes et boutons de bots | ✅ | ✅ | ✅ | ✅ | ✅ | ⚠️ | ✅ | ✅ |
| Rôles, modération | ✅ | ✅ | ✅ | ✅ | ✅ | ⚠️ | ✅ | ✅ |
| Comptes simultanés | ✅ | ⚠️ | ✅ | ⚠️ | ⚠️ | ❌ | ⚠️ | ⚠️ |
| Serveurs hors Discord | ✅ | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ✅ |
| Serveur fourni | ✅ | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ |
| Onglets | ✅ | ⚠️ | ⚠️ | ⚠️ | ❌ | ❌ | ❌ | ⚠️ |
| Vue partagée | ✅ | ⚠️ | ⚠️ | ⚠️ | ⚠️ | ❌ | ⚠️ | ⚠️ |
| Extensions | ✅ | ❌ | ❌ | ✅ | ✅ | ❌ | ✅ | ✅ |
| Extensions isolées | ✅ | – | – | ❌ | ✅ | – | ⚠️ | ✅ |
| Thèmes personnalisés | ✅ | ⚠️ | ⚠️ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Mode compact | ✅ | ✅ | ✅ | ✅ | ✅ | ❌ | ✅ | ✅ |
| Langues | ✅ | ✅ | ✅ | ✅ | ✅ | ❌ | ✅ | ✅ |
| Alertes en arrière-plan | ✅ | ✅ | ✅ | ✅ | ✅ | ❌ | ⚠️ | ✅ |
| Mises à jour auto | ❌ | ✅ | ✅ | ⚠️ | ⚠️ | ⚠️ | ✅ | ⚠️ |
| Outils développeur | ✅ | ⚠️ | ⚠️ | ✅ | ⚠️ | ⚠️ | ✅ | ⚠️ |
| Sans télémétrie | ✅ | ❌ | ❌ | ⚠️ | ✅ | ✅ | ✅ | ✅ |
| Code libre | ✅ | ❌ | ❌ | ✅ | ✅ | ✅ | ⚠️ | ✅ |
| Client officiel | ❌ | ✅ | ✅ | ❌ | ❌ | ❌ | ❌ | ❌ |

⚠️ pour notre vocal et notre vidéo : les salons, les appels privés, les caméras et le partage d'écran marchent, essayés sur `turbocord-server` ; sur Discord, seulement un salon vocal.

### Performances

| Client | Mémoire au repos | Processeur au repos | Démarrage, jusqu'à… | Téléchargement |
|---|---|---|---|---|
| **TurboCord** | 218 Mo, dont 63 en propre | 0,4 à 0,6 % d'un cœur | 0,2 s, fenêtre | aucun (programme : 56 Mo) |
| Discord | 400 Mo à 2 Go | 1,1 à 1,9 % | environ 5 s, interface | 165 Mo |
| Discord Phoenix | 58 à 290 Mo | 0,1 à 0,3 % | moins de 1 s, fenêtre | 231 Mo |
| Dorion | environ 370 Mo | ? | ? | 5 à 12 Mo, 98 à 137 sous Linux |
| Serein | 73 à 127 Mo, sans compte | 0 à 1,5 % | ? | 52 à 66 Mo |
| Concord | 20 à 40 Mo | ? | ? | 7 à 13 Mo |
| RustCord | 50 à 250 Mo | 0,2 à 1 % d'un cœur | 0,35 s, compte | 32 à 83 Mo |
| Yapfast | 30 Mo en propre | environ 0,36 % d'un cœur | 0,22 s, messages gardés | 42 à 55 Mo |

> [!NOTE]
> **Ces chiffres ne permettent pas de classement.** Chacun a été publié par quelqu'un d'autre, sur une autre machine, avec une autre méthode : les nôtres viennent de Linux, avec un rendu logiciel et un serveur d'essai.

État au 28 décembre 2026, d'après le code, les versions et les articles publics : aucun des autres programmes n'a été lancé. Pour TurboCord, ✅ veut dire que la fonction est dans le code, puisque rien n'est encore publié. Une partie des cases de Discord Phoenix, en accès anticipé, vient de notes de tiers. Le sens de chaque ⚠️, l'auteur de chaque mesure et toutes les sources sont dans [la comparaison complète](COMPARISON.md). Une erreur ? [Ouvrez un ticket](https://github.com/loicdelaunay/TurboCord/issues) et elle sera corrigée.

## 📦 Installer

La première version est en préparation : elle paraîtra dans les [Releases](https://github.com/loicdelaunay/TurboCord/releases), où il n'y a rien avant cela.

| Système | Fichier | Premier lancement |
|---|---|---|
| **Windows** 10, 11 | `TurboCord-…-windows-x86_64.zip` | Extrayez-le, lancez `turbocord.exe`. Si Windows prévient : **Informations complémentaires**, **Exécuter quand même** |
| **macOS**, puce Apple | `TurboCord-…-macos-aarch64.zip` | Après le refus : **Réglages Système › Confidentialité et sécurité › Ouvrir quand même** |
| **macOS**, Intel | `TurboCord-…-macos-x86_64.zip` | De même |
| **Linux** | `TurboCord-…-linux-x86_64.AppImage` | Rendez-le exécutable, puis lancez-le. Ubuntu 22.04, Debian 12, Fedora 36 ou plus récent |

Ces avertissements viennent de certificats que Microsoft et Apple vendent, et que ce projet n'a pas. Ce que change chaque version est dans le [journal des versions](CHANGELOG.md).

Pour le compiler vous-même, il faut [Rust](https://rustup.rs) et, sous Linux, les paquets listés dans le [guide de développement](DEVELOPMENT.md) :

```sh
git clone https://github.com/loicdelaunay/TurboCord
cd TurboCord
cargo run --release -p turbocord
```

> [!NOTE]
> TurboCord a été utilisé à la main sous Linux, et un peu sous Windows. Sous macOS, il est compilé et testé automatiquement, mais personne ne l'y a encore utilisé.

## ⚠️ Avec votre compte Discord

TurboCord n'est ni affilié à Discord, ni approuvé par Discord. **Discord n'autorise pas les clients tiers sur les comptes d'utilisateurs : votre compte pourrait être suspendu.** L'application vous le rappelle avant la première connexion.

TurboCord se présente sous son vrai nom, n'automatise rien et ne contourne aucun captcha. Votre session est gardée dans le trousseau de votre système, jamais dans un fichier en clair. La connexion au vrai Discord et l'entrée dans un salon vocal marchent, d'après un premier essai sous Windows ; le reste a très peu servi.

## 🏠 Héberger votre propre serveur

`turbocord-server` est un petit serveur compatible, écrit en Rust, à installer chez vous ou sur un VPS :

- un seul programme et une base SQLite, sans autre service à installer
- HTTPS automatique
- inscription **sur invitation**
- salons vocaux, appels privés, caméras et partages d'écran, qu'il ne fait que transmettre, chiffrés, y compris là où un réseau bloque l'UDP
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

L'[architecture](ARCHITECTURE.md) et le [guide de développement](DEVELOPMENT.md) expliquent comment le projet est construit et comment le lancer avec un serveur de démonstration. Le fonctionnement des appels et de la vidéo a [son propre document](VOICE.md).

La documentation est en anglais dans `docs`, avec un dossier pour chaque autre langue, comme celui-ci.

TurboCord est un logiciel libre sous licence [GPL-3.0](../../LICENSE). Le kit de création d'extensions est sous licence [MIT](../../crates/plugin-sdk/LICENSE).

Discord est une marque de Discord Inc.
