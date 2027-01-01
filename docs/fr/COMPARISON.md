# Comparaison avec les autres clients

[English](../COMPARISON.md)

Cette page donne le détail du tableau du [README](README.md) : les deux clients de Discord, et les cinq clients de la communauté écrits en Rust les plus suivis sur GitHub.

**Comment elle a été faite.** État au 28 décembre 2026, d'après le code public, les versions publiées, les pages d'aide et des articles. Aucun des autres programmes n'a été installé ni lancé. Une coche veut dire que la fonction est présente dans une version publiée, versions nightly comprises. Pour TurboCord, elle veut dire que la fonction est dans le code : rien n'est encore publié, et la connexion au vrai Discord n'a pas été testée. Une promesse dans un README ne compte pas, ni pour les autres ni pour nous.

**Bon à savoir.** Dorion est une coque en Rust autour de l'application web de Discord, pas une réécriture. Le code de RustCord peut être lu, mais sa licence n'autorise que l'usage non commercial. Discord Phoenix est le client officiel en accès anticipé, pas le projet non officiel au nom proche. Les cases marquées \* ont été déduites de notes de tiers, ou n'ont pas pu être confirmées.

Une erreur ? [Ouvrez un ticket](https://github.com/loicdelaunay/TurboCord/issues) : elle sera corrigée.

## Fonctionnalités

✅ existe · ⚠️ partiel ou différent · ❌ n'existe pas · – sans objet

| Fonction | **TurboCord** | [Discord](https://discord.com) | [Discord Phoenix](https://support.discord.com/hc/en-us/articles/45653406599575) | [Dorion](https://github.com/SpikeHD/Dorion) | [Serein](https://github.com/ViceVerse-cz/Serein) | [Concord](https://github.com/chojs23/concord) | [RustCord](https://github.com/VRonGitHub/RustCord) | [Yapfast](https://github.com/yapfast/yapfast) |
|---|---|---|---|---|---|---|---|---|
| Texte et fichiers | ✅ | ✅ | ✅ | ✅ Application web de Discord | ✅ | ✅ Les images dépendent du terminal | ✅ | ✅ |
| Vocal et appels | ⚠️ Salons et appels, essayés sur turbocord-server seulement | ✅ | ✅ | ✅ | ✅ Salons et appels | ✅ Salons et appels ; micro à activer | ✅ Salons et appels | ✅ Salons et appels |
| Vidéo, partage d'écran | ⚠️ Caméra, et écran avec son audio, essayés sur turbocord-server et sous Linux seulement | ✅ | ✅ Le partage d'écran sous Android ne marchait pas au lancement \* | ✅ Non établi sous macOS \* | ✅ Caméra et écran ; capture sous Linux non vérifiée, disent ses auteurs | ⚠️ Partage d'écran, envoyé et regardé (avec mpv) ; pas de caméra | ✅ Caméra et écran ; caméra expérimentale sous macOS | ✅ Caméra et écran |
| Fils, forums | ✅ | ✅ | ✅ \* | ✅ Application web de Discord | ✅ | ⚠️ Les lit et les gère, crée des posts de forum ; ne peut pas ouvrir de fil dans un salon textuel | ✅ | ✅ |
| Recherche | ✅ | ✅ | ✅ | ✅ Application web de Discord | ✅ Avec filtres | ✅ Avec filtres | ✅ Avec filtres | ✅ Avec filtres |
| Commandes et boutons de bots | ✅ Essayé sur un serveur simulé seulement | ✅ | ✅ \* | ✅ Application web de Discord | ✅ | ⚠️ Les commandes marchent ; boutons et menus sont seulement affichés | ✅ | ✅ |
| Rôles, modération | ✅ | ✅ | ✅ \* | ✅ Application web de Discord | ✅ | ⚠️ Modération en vocal seulement ; ni rôles, ni bannissements, ni journal d'audit | ✅ | ✅ |
| Comptes simultanés | ✅ | ⚠️ Passe de l'un à l'autre, jusqu'à 5, un seul connecté à la fois | ✅ | ⚠️ Un par fenêtre ; plusieurs fenêtres avec des profils séparés (option) \* | ⚠️ Passe de l'un à l'autre, un seul connecté à la fois | ❌ Un seul compte | ⚠️ Passe de l'un à l'autre, un seul connecté à la fois | ⚠️ Passe de l'un à l'autre, un seul connecté à la fois |
| Serveurs hors Discord | ✅ Ceux de turbocord-server | ❌ Discord seulement | ❌ Discord seulement | ❌ Discord seulement | ❌ Discord seulement | ❌ Discord seulement | ❌ Discord seulement | ✅ Matrix, en compilant depuis les sources |
| Serveur fourni | ✅ turbocord-server ; pas encore de bots | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ |
| Onglets | ✅ | ⚠️ Expérience, pas ouverte à tous | ⚠️ Même expérience, pas ouverte à tous | ⚠️ Par Equicord, un mod facultatif qu'il propose | ❌ | ❌ | ❌ | ⚠️ Par une extension (versions nightly) |
| Vue partagée | ✅ Jusqu'à 6 volets | ⚠️ Seulement un fil ou un post de forum à côté de son salon | ⚠️ Seulement un fil ou un post de forum à côté de son salon \* | ⚠️ Un fil à côté de son salon ; n'importe quel salon par Equicord, un mod facultatif qu'il propose | ⚠️ Seulement un fil ou la discussion d'un salon vocal à côté | ❌ | ⚠️ Seulement un fil ou un post de forum à côté de son salon | ⚠️ Un fil ou un post à côté de son salon ; n'importe quel salon par une extension (versions nightly) |
| Extensions | ✅ WebAssembly ; deux écrites pour l'instant, pas encore de catalogue | ❌ Modifications du client non autorisées | ❌ Modifications du client non autorisées | ✅ JavaScript : Shelter, et Vencord ou Equicord en option | ✅ WebAssembly, avec un catalogue | ❌ | ✅ Plus de 90 intégrées ; celles de l'extérieur (WebAssembly) ne font que réécrire le texte que vous envoyez | ✅ JavaScript, avec un catalogue (versions nightly) |
| Extensions isolées | ✅ | – | – | ❌ Elles s'exécutent dans la page de Discord | ✅ | – | ⚠️ Celles de l'extérieur sont isolées, sans permissions à choisir ; les autres font partie du programme | ✅ Versions nightly |
| Thèmes personnalisés | ✅ 10 fournis et un éditeur | ⚠️ Couleurs et dégradés au choix, avec Nitro | ⚠️ Thèmes de couleurs Nitro \* | ✅ CSS, y compris ceux de BetterDiscord | ✅ Éditeur et catalogue | ✅ Un fichier texte : couleurs, bordures, icônes | ✅ Éditeur ; thèmes Vencord et BetterDiscord | ✅ 21 fournis, éditeur et catalogue |
| Mode compact | ✅ Super compact, compact, normal, large | ✅ Compact, par défaut, spacieux ; messages compacts | ✅ Messages par défaut et compacts \* | ✅ Messages par défaut et compacts \* | ✅ Messages normaux et compacts | ❌ | ✅ Compact, par défaut, spacieux ; messages compacts | ✅ Messages par défaut et compacts |
| Langues | ✅ Anglais, français | ✅ Environ 30 | ✅ Nombre non vérifié \* | ✅ Celles de Discord ; ses propres réglages en 8 | ✅ 15 | ❌ Anglais seulement | ✅ 32 | ✅ 19 (versions nightly) ; anglais seulement dans la 0.5.1 |
| Alertes en arrière-plan | ✅ Essayé sous Linux seulement | ✅ | ✅ \* | ✅ Option, désactivée par défaut | ✅ | ❌ Seulement tant qu'il tourne dans un terminal | ⚠️ Pas encore sous macOS | ✅ |
| Mises à jour auto | ❌ Écrites (signées), en attente de la première version | ✅ Automatiques ; vérification de signature non établie | ✅ Automatiques ; vérification de signature non établie | ⚠️ Désactivées par défaut (simple avis) ; Windows et macOS ; pas de vérification de signature | ⚠️ Dans l'application, désactivées par défaut ; somme de contrôle partout, signature sous macOS | ⚠️ Simple avis | ✅ Signées, activées par défaut ; pas pour AppImage, Flatpak ni les paquets | ⚠️ Signées ; désactivées par défaut, installées d'un clic |
| Outils développeur | ✅ Inspecteur réseau, performances, données brutes, console des extensions | ⚠️ Le mode développeur copie les identifiants ; console web dans les versions de test seulement | ⚠️ Le mode développeur copie les identifiants ; autres outils réservés aux employés de Discord \* | ✅ Ceux du moteur de navigateur | ⚠️ Copie les identifiants ; journal de diagnostic ; message brut par une extension | ⚠️ Copie les identifiants ; panneau de diagnostic avec journaux | ✅ Visionneuse de processus ; journal des requêtes (expérimental) | ⚠️ Mode développeur et journaux ; outils pour les extensions (versions nightly) |
| Sans télémétrie | ✅ | ❌ Envoie des données d'utilisation | ❌ Envoie des données d'utilisation | ⚠️ Aucune trouvée qui lui soit propre ; l'application de Discord tourne à l'intérieur, ses appels de pistage sont bloqués \* | ✅ | ✅ Aucune trouvée dans le code | ✅ | ✅ |
| Code libre | ✅ GPL-3.0 | ❌ Propriétaire | ❌ Propriétaire | ✅ GPL-3.0 | ✅ MIT ou Apache-2.0 | ✅ GPL-3.0 | ⚠️ Code consultable, usage non commercial seulement (PolyForm) | ✅ GPL-3.0 |
| Client officiel | ❌ Client non officiel ; la connexion au vrai Discord marche, encore peu utilisée | ✅ Client officiel | ✅ Client officiel, accès anticipé pour Nitro | ❌ Client non officiel | ❌ Client non officiel | ❌ Client non officiel | ❌ Client non officiel | ❌ Client non officiel |

## Performances

**N'établissez pas de classement avec ces chiffres.** Ils ont été publiés par des personnes différentes, sur des machines différentes, avec des méthodes différentes : mémoire résidente ou seulement ce qui appartient au programme, vrai compte ou serveur d'essai, processeur entier ou un seul cœur. Le « démarrage » ne s'arrête pas non plus au même moment.

|  | **TurboCord** | [Discord](https://discord.com) | [Discord Phoenix](https://support.discord.com/hc/en-us/articles/45653406599575) | [Dorion](https://github.com/SpikeHD/Dorion) | [Serein](https://github.com/ViceVerse-cz/Serein) | [Concord](https://github.com/chojs23/concord) | [RustCord](https://github.com/VRonGitHub/RustCord) | [Yapfast](https://github.com/yapfast/yapfast) |
|---|---|---|---|---|---|---|---|---|
| Construit avec | Rust, GPUI ; pas de moteur de navigateur | Electron (embarque Chromium) | Rust, GPUI ; vue web seulement pour les embeds et les Activités (sous Linux, il est livré avec Chromium pour cela) | Tauri (Rust) autour de l'application web de Discord ; WebView2 sous Windows, WebKit sous macOS, Chromium sous Linux | Rust, egui ; vue web du système seulement pour la connexion et la vérification | Rust, ratatui (terminal) ; pas de moteur de navigateur ; mpv pour lire les vidéos et les streams | Rust, egui ; vue web du système seulement pour la connexion, les captchas et les lecteurs intégrés | Rust, iced ; pas de moteur de navigateur |
| Systèmes | Rien de publié pour l'instant ; à compiler depuis les sources, essayé à la main sous Linux, et un peu sous Windows | Windows, macOS, Linux ; Android, iOS et navigateur sous forme d'applications séparées | Windows, macOS, Linux, Android, iOS (accès anticipé) | Windows, macOS, Linux | Windows, macOS, Linux (versions nightly seulement) | Terminal sous Windows, macOS, Linux | Windows ; Linux et macOS (expérimental) | Windows, Linux (bêta) |
| Mémoire au repos | 218 Mo résidents, dont 63 Mo en propre ; 123 et 23 Mo fenêtre fermée, avant qu'il ait des appels (son auteur, Linux, rendu logiciel, son propre serveur) | ~400 Mo (Justgeek, presse, janv. 2026) à 1-2 Go (Windows Latest, presse, nov. 2026) ; moins de 1 Go en usage normal (employé de Discord) | 290 Mo avec deux comptes (directeur technique de Discord, version préliminaire, Windows 11) ; 58 et 133 Mo (captures d'écran de deux utilisateurs) | ~370 Mo en arrière-plan, WebView2 compris (Justgeek, presse, janv. 2026 ; PC non décrit ; Discord ~400 Mo dans le même test) | 73 Mio résidents sous Linux, 127 Mio sous macOS (ses auteurs, mode démo sans compte, nov.-déc. 2026) | ~20-40 Mo en usage courant (son auteur ; système et méthode non indiqués) | ~50 Mo de working set, ~250 Mo privés (son auteur, 0.4.36, en arrière-plan, Windows 11) ; ~245 Mo résidents sous Linux (un utilisateur) | 30 Mo en propre (son auteur, 0.2.0, NixOS, serveur d'essai) |
| Processeur au repos | 0,4-0,6 % d'un cœur (son auteur, Linux X11, rendu logiciel, son propre serveur) | 1,1 % et 1,9 % (captures d'écran de deux utilisateurs, PC non décrits) | 0,1 % et 0,3 % (captures d'écran des deux mêmes utilisateurs) | ? Aucun chiffre publié trouvé | 0-1,5 % (ses auteurs, mode démo sans compte, Apple M2 Pro, macOS) | ? Aucun chiffre publié trouvé | 0,2-1 % d'un cœur (son auteur, 0.4.36, Windows 11) | 0,015 % d'un processeur entier à 24 threads, environ 0,36 % d'un cœur (son auteur, 0.2.0, NixOS, serveur d'essai) |
| Démarrage, jusqu'à… | ~0,2 s jusqu'à l'apparition de la fenêtre (son auteur, Linux, rendu logiciel) | ~5 s jusqu'à l'interface (vidéo de Discord, démarrage à froid, ThinkPad sous Windows 11, chronométré par Windows Latest) | Fenêtre en moins de 1 s (même vidéo, même chronométrage) ; « jusqu'à 90 % plus rapide » selon Discord | ? Aucun chiffre publié trouvé | ? Aucun chiffre publié | ? Aucun chiffre publié trouvé | ~0,35 s jusqu'à l'affichage du compte (son auteur, 0.4.36, Windows 11) | 0,22 s jusqu'à pouvoir lire les messages gardés (son auteur, Windows) |
| Téléchargement | Pas encore de téléchargement ; programme de 56 Mo, 17 Mo compressé (Linux) | Installeur de 165 Mo (Windows x64) | Paquet de 231 Mo, récupéré par le client habituel (Windows x64) | 5-8 Mo Windows, 11-12 Mo macOS (vue web du système non comptée) ; 98-137 Mo Linux avec Chromium | Téléchargement de 52-66 Mo | Téléchargement de 7-13 Mo | 68-83 Mo Windows, 32-36 Mo Linux, 64 Mo macOS (téléchargements) | 42-55 Mo Windows, 48-53 Mo Linux (téléchargements) |

## Versions examinées

- TurboCord : commit `d742744` (28 décembre 2026), rien de publié
- Discord : 1.0.9275 pour Windows, 0.0.429 pour macOS, 1.0.177 pour Linux
- Discord Phoenix : 2.0.102170 pour Windows et macOS, 2.0.102204 pour Linux
- Dorion : 7.1.0, code au commit `3948857`
- Serein : nightly du 27 décembre 2026, code au commit `9ec99c1`
- Concord : 2.8.2, code au commit `626d048`
- RustCord : 0.4.62, code au commit `483bff9`
- Yapfast : 0.5.1 et nightly du 22 décembre 2026, code au commit `026a5f1`

## Sources

La source de chaque case est indiquée dans la [page anglaise](../COMPARISON.md#sources).
