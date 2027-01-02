# Journal des versions

[English](../CHANGELOG.md)

Ce que change chaque version. Les notes publiées avec chaque version, que l'application affiche
aussi, viennent du fichier anglais.

## 0.1.0

La première version à télécharger. Le programme est jeune : lisez ce qui n'a pas été essayé.

**Ce qu'elle fait**
- Guildes, salons, fils, forums, messages privés, recherche, fichiers, réactions et sondages
- Discord et vos propres serveurs côte à côte dans une fenêtre, chaque action partant vers le bon
- Salons vocaux, appels privés, partage d'écran et caméras, chiffrés de bout en bout
- Onglets, vue partagée, quatre tailles d'affichage, dix thèmes et un éditeur de thème
- Messages vocaux et appels mis par écrit sur votre ordinateur, si on le demande
- Pièces jointes trop lourdes optimisées sur votre ordinateur : images, sons et vidéos
- Traduction locale, galerie d'images, commandes du lecteur, longs textes coupés en plusieurs
  messages
- Extensions isolées, dont deux pour commencer : Saisie partout et Messages supprimés
- `turbocord-server`, votre propre serveur en un seul fichier ou en image Docker
- Aucune télémétrie

**À savoir avant de l'installer**
- **Discord n'autorise pas les clients tiers : votre compte pourrait être suspendu.** La connexion
  au vrai Discord et l'entrée dans un salon vocal marchent, mais ont très peu servi.
- Elle a été utilisée à la main sous Linux, et un peu sous Windows. Sous macOS, elle est seulement
  testée automatiquement.
- Le vocal et la vidéo ont été essayés avec des sons et des images inventés, jamais avec un vrai
  micro ou une vraie caméra.
- Sous Linux sans carte graphique, comme dans certaines machines virtuelles, la fenêtre peut
  rester noire avec d'anciens pilotes. On l'a vu avec ceux d'Ubuntu 22.04, pas avec ceux de la
  24.04.

**Quel fichier**
- Windows : `TurboCord-0.1.0-windows-x86_64.zip`. Extrayez-le et lancez `turbocord.exe` ; si
  Windows prévient d'un éditeur inconnu, choisissez **Informations complémentaires**, puis
  **Exécuter quand même**.
- macOS : `macos-aarch64` pour les puces Apple, `macos-x86_64` pour Intel. Après le premier refus,
  autorisez-la dans **Réglages Système › Confidentialité et sécurité › Ouvrir quand même**.
- Linux : l'`.AppImage`, à rendre exécutable, ou le `.tar.gz`. Ubuntu 22.04, Debian 12, Fedora 36
  ou plus récent.
- Votre propre serveur : `turbocord-server-0.1.0-linux-…` et [son guide](SELF_HOSTING.md).

Les fichiers `update-…` servent à l'application elle-même.
