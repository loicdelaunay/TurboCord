# Développement

[English](../DEVELOPMENT.md)

Rust 1.100 ou plus récent (`rust-version` dans `Cargo.toml`). Tout se compile avec
`cargo` ; il n'y a aucun autre outil.

```sh
cargo build                       # l'application et le serveur
cargo test -p turbocord-model     # une crate ; celles sans interface se compilent en quelques secondes
cargo clippy --workspace --all-targets
cargo fmt
```

La première compilation d'un élément qui dépend de `turbocord-ui` compile GPUI et prend
plusieurs minutes (un quart d'heure sur deux cœurs) ; les suivantes, quelques secondes.

## Paquets système (Linux)

Sous Debian et Ubuntu, pour compiler :

```sh
sudo apt install pkg-config clang cmake libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libxcb1-dev libx11-dev libx11-xcb-dev libxcb-xkb-dev \
  libfontconfig-dev libfreetype-dev libasound2-dev
```

Cette liste fonctionne, mais va peut-être au-delà du strict minimum. Pour l'exécution, la
machine a besoin de pilotes Vulkan ou OpenGL (`mesa-vulkan-drivers`) et, pour les emojis en
couleur, d'une police d'emojis (`fonts-noto-color-emoji`). Windows et macOS ne demandent
rien de plus que leurs compilateurs habituels. Le son des appels compile `libopus` avec `cmake` sur
les trois systèmes, et n'a besoin d'aucune bibliothèque du système, ni pour la compilation, ni au
démarrage.

## L'application avec un serveur de démonstration

`crates/app/examples/demo.rs` démarre un serveur sur l'interface de bouclage et le remplit :
sept personnes, des guildes, des rôles, un forum, des fils, des fichiers, un sondage, des
messages privés. Le remplissage prend une minute ou deux, parce que le serveur limite la
vitesse à laquelle chacun écrit. Indiquez-lui un dossier pour tout retrouver la fois suivante.

```sh
cargo build -p turbocord --bin turbocord --example demo
target/debug/examples/demo serve 3180 "Demo" /tmp/demo-a      # loic, amelie, omar… mot de passe : turbocord
target/debug/examples/demo serve 3190 "Chez Kenji" /tmp/demo-b

target/debug/examples/demo say 3180 omar general "Hello"      # quelqu'un d'autre écrit un message
target/debug/examples/demo type 3180 omar general             # ou est en train d'écrire
target/debug/examples/demo talk 3180 lounge amelie omar kenji # des gens parlent à tour de rôle, jusqu'à Ctrl+C
target/debug/examples/demo call 3180 amelie                   # appelle loic, jusqu'à Ctrl+C ; `call 3180 kenji group` pour un groupe
target/debug/examples/demo answer 3180 amelie                 # répond à qui l'appelle, après quatre secondes
target/debug/examples/demo talk 3180 lounge amelie:screen zoe:camera # quelqu'un partage un écran, une autre a une caméra
target/debug/examples/demo bots 3200                          # des applications, voir plus bas
target/debug/examples/demo live 3210 3180 table                # le soundboard et une conférence, voir plus bas
```

TurboCord Server n'a pas de bots : `demo bots` se fait donc passer pour un serveur qui en a,
avec des boutons, des menus, des formulaires, des mises en page, des commandes slash et des
autocollants, chacun répondant par ce qu'il a reçu. Il garde tout en mémoire et ne connaît que
les routes nécessaires à cet usage : modifier un message y échoue, par exemple. Il remplace
aussi KLIPY et GIPHY quand `TURBOCORD_DEV_GIFS=http://127.0.0.1:3200` est défini, avec
n'importe quel texte comme clé.

`demo live` se place devant le serveur d'un autre port et ajoute ce que seul Discord a : un soundboard, et des
conférences, qui sont les salons vocaux nommés à la fin. Les appels sont réels ; connectez-vous là et donnez
son port à `talk`. Les tests des appels utilisent le même fichier, `crates/core/tests/calls/pretend.rs`.

`demo talk` met des personnes dans un salon vocal (`lounge`, `table`, qui en accepte trois, ou
`closed`), chacune avec une voix inventée : les anneaux, la page et le chiffrement se voient sans
aucun appareil audio. Pour parler soi-même sans micro, lancez l'application avec
`TURBOCORD_DEV_MICROPHONE=140`, la hauteur de la voix en hertz ; `0` est un ordinateur sans micro.

Dans `talk`, `call` et `answer`, un nom suivi de `:screen`, de `:camera` ou des deux montre quelque chose
qui bouge : des graphiques, et quelqu'un dessiné en quelques formes, vraiment encodés par OpenH264 compilé
depuis ses sources. Pour avoir une caméra sans en avoir, `TURBOCORD_DEV_CAMERA="Notes"` filme la fenêtre de
ce titre (versions de développement seulement). L'application elle-même a besoin d'un codec, comme partout :
elle propose de télécharger celui de Cisco, ou le prend dans `codecs/`, dans son dossier de données. Deux
fenêtres demandent deux écrans X (`SCREEN`), et chacune partage ce qui est sur le sien. Donnez un dossier à
`demo serve` pour pouvoir le redémarrer pendant un appel.

Compilez les deux en même temps, comme ci-dessus : l'exemple active des fonctionnalités de
GPUI destinées aux tests, et compiler ensuite l'application seule recompile tout une seconde
fois.

Une application tuée au lieu d'être fermée reste une minute et demie dans son appel : qui appelle
pendant ce temps rejoint cet appel, et rien ne sonne.

`scripts/try-app.sh` y lance l'application, dans un écran virtuel et déjà connectée :

```sh
scripts/try-app.sh start 3180 3190                 # un compte sur chaque serveur
scripts/try-app.sh do mousemove 100 414 click 1    # n'importe quelle commande xdotool
scripts/try-app.sh shot history.png
scripts/try-app.sh stop
```

| Variable | Rôle |
|---|---|
| `PERSON` | la personne qui se connecte, `loic` par défaut |
| `SIZE` | `1280x800` par défaut ; `420x800` montre les panneaux coulissants |
| `SETTINGS` | des lignes de la section `[settings]` de `config.toml`, comme `density = "compact"` |
| `LANGUAGE` | `fr_FR.UTF-8` pour le français |
| `SCREEN` | numéro de l'écran X, `97` par défaut : prenez-en un autre pour une seconde personne |

Ce script s'appuie sur `TURBOCORD_DEV_LOGIN`, qui n'existe que dans les compilations de débogage
et refuse le Discord officiel. `TURBOCORD_DEV_GIFS` n'existe que là aussi, tout comme
`TURBOCORD_DEV_MICROPHONE`, `TURBOCORD_DEV_PICTURE`, l'image choisie quand le système n'a pas de sélecteur de
fichiers, et `TURBOCORD_DEV_PASTE`, les fichiers que Ctrl+V joint.
`TURBOCORD_DATA_DIR` déplace le dossier des données, et `TURBOCORD_LOG` (`info`,
`turbocord_core=debug`) en dit plus dans le terminal ; les bibliothèques réseau restent
muettes quelle que soit sa valeur, car elles écriraient des tokens.

## Mises à jour et extensions sans GitHub

On peut demander à une compilation de débogage de prendre un serveur de cet ordinateur pour
GitHub, ce qui permet d'essayer les installations et les mises à jour de bout en bout, avec
des clés créées pour l'occasion :

| Variable | Rôle |
|---|---|
| `TURBOCORD_GITHUB` | `127.0.0.1:8443` : l'adresse vers laquelle mènent `github.com` et `raw.githubusercontent.com` |
| `TURBOCORD_UPDATE_KEY` | clé publique à accepter pour l'application, qui remplace alors le programme en cours d'exécution |
| `SSL_CERT_FILE` | les autorités de certification à accepter, dont celle de ce serveur |

Le serveur répond en HTTPS sous ces deux noms, avec les fichiers décrits dans
[la page sur les publications](RELEASING.md#ce-qui-est-publié), aux mêmes chemins que GitHub. Les compilations
de publication ignorent ces variables.

Une extension en cours de développement n'a besoin de rien de tout cela : activez le mode
développeur et chargez son dossier depuis **Paramètres › Extensions** ou depuis la console
(Ctrl+Maj+I).

## Ce qui continue sans fenêtre

Fermer la fenêtre libère tout ce qui servait à la dessiner, jusqu'à la connexion à l'écran ;
le cœur de l'application, lui, continue. Ce qui doit fonctionner à ce moment-là a donc sa place
dans `background`, `plugins` ou `updates`, jamais dans une vue. Pendant ce temps,
`shared::with_window` ne fait rien, et `shell::window::show` fait revenir la fenêtre.
`turbocord --hidden` démarre dans cet état.

Sous Linux, l'icône et les notifications passent par D-Bus. `dbus-run-session` fournit un bus
pour les essayer ; `dunst` affiche les notifications sans environnement de bureau. Le
contrôle des médias aussi : sur le même bus, `cargo run -p turbocord --example fake_player --
Nom Titre Artiste 240` tient lieu de lecteur, et dit quels ordres il reçoit. Ses tests démarrent
leur propre `dbus-daemon`.

## Où se trouvent les choses dans l'application

| Pour ajouter | Il faut |
|---|---|
| Une page de paramètres | un fichier dans `crates/app/src/settings`, une variante de `Page` |
| Une page sur une guilde ou un salon | un fichier dans `manage/guild` ou `manage/channel`, une variante de leur `Page` avec la permission nécessaire |
| Des champs enregistrés ensemble | `manage::draft` : la barre des modifications non enregistrées, et une question avant de quitter la page |
| Une action qui peut exiger le second facteur | `manage::factor::act`, ou `Form::account` |
| Un menu contextuel | un fichier dans `menus` avec une fonction `open` |
| Une question avec quelques champs | `dialogs::form::Form`, dans un fichier de `dialogs` |
| Une fenêtre surgissante à côté d'un bouton | une vue dans un fichier de `popups`, passée à `overlay::popup` |
| Une vue par-dessus toute la fenêtre | `overlay::dialog` si elle dessine une boîte de dialogue Material, sinon `overlay::cover` |
| Quelque chose sur un appel | `calls` ; ce qui montre quelqu'un qui parle est une vue à lui, jamais son parent |
| Une vue qui suit l'état | `bridge::follow`, en examinant le lot avant `cx.notify()` |
| Une action sur le serveur | `shared::act`, qui prévient l'utilisateur en cas d'échec |
| Un texte | `i18n`, dans le fichier de son domaine, les deux langues côte à côte |
| Un raccourci | une action dans `keys.rs`, traitée dans `shell/mod.rs` |
| Une information transmise aux extensions | `plugins/hooks.rs` |
| Un élément affiché par les extensions | `plugins/shown.rs`, dessiné avec `turbocord_ui::ornament` |
| Un outil de développement | un fichier dans `dev`, une variante de son `Tab` |
| Une langue du traducteur | `LANGUAGES` dans `crates/translate/scripts/packs.py`, puis le lancer ; `detect.rs` et `i18n/languages.rs` |
| Une couleur ou une taille des thèmes | `turbocord-theme`, puis `look.rs` et `settings/look/editor.rs` |

Ce qui a besoin d'une fenêtre peut se tester sans écran : `testing::window` en ouvre une, avec
un cœur vide et les superpositions, pour un `#[gpui_kit::test]`.

Deux règles évitent la plupart des surprises : ne rappelez jamais le cœur depuis l'intérieur de
`core.read`, et n'utilisez jamais `with_shell` ou `with_composer_of` depuis un écouteur de cette
même vue.

## La galerie de composants

`crates/ui/examples/gallery` montre tous les composants avec un contenu inventé et n'utilise
jamais le réseau. C'est là qu'il faut regarder l'effet d'une modification de `turbocord-ui` :

```sh
cargo run -p turbocord-ui --example gallery
```

| Variable | Valeurs |
|---|---|
| `GALLERY_PAGE` | `chat` (par défaut), `pieces`, `picker`, `menu`, `dialog`, `sheet`, `drawer`, `settings`, `states`, `developer` |
| `GALLERY_DENSITY` | `super_compact`, `compact`, `normal` (par défaut), `large` |
| `GALLERY_LIGHT` | `1` pour le thème clair |
| `GALLERY_SEED` | couleur de départ, comme `386A20` |
| `GALLERY_LANG` | `fr` pour le français |
| `GALLERY_STATS` | `1` affiche, toutes les cinq secondes, le nombre d'images dessinées et le contenu du cache d'images |

La page des paramètres (la roue dentée à côté du nom) change le thème, la densité et la langue
immédiatement.

## Sans écran

GPUI fonctionne dans un serveur X virtuel avec le moteur de rendu logiciel de Mesa (lavapipe),
ce qui suffit pour vérifier la disposition, les couleurs et les interactions :

```sh
sudo apt install xvfb mesa-vulkan-drivers xdotool imagemagick fonts-roboto \
  fonts-noto-color-emoji

Xvfb :99 -screen 0 1280x800x24 &
export DISPLAY=:99; unset WAYLAND_DISPLAY
GALLERY_DENSITY=compact target/debug/examples/gallery &
sleep 5
xdotool search --name TurboCord windowmove 0 0
xdotool mousemove 640 400 click 4          # molette vers le haut
import -window root compact.png
```

- Sans gestionnaire de fenêtres, aucune fenêtre n'a le focus : `xdotool search --name TurboCord
  windowfocus` le donne, et les images animées en ont besoin pour bouger.
- `windowsize 1280 2000`, avec un écran aussi haut, montre une conversation entière.
- `libEGL warning: DRI3 error` est normal.

Regardez toutes les densités, en clair et en sombre, après avoir modifié un composant : les
tailles viennent de `Metrics`, les couleurs des rôles Material, et ni les unes ni les autres ne
doivent être écrites dans un composant.

## Au repos, rien ne doit bouger

Avec `GALLERY_STATS=1` et rien en mouvement, le nombre d'images dessinées ne doit pas changer.
Un composant qui en redemande sans cesse, ou un minuteur qui revient, se voit ici. Le processus
utilise alors environ 0,4 % d'un cœur sous X11, où GPUI interroge l'écran en continu, et presque
rien sous Wayland. Les images animées redessinent la fenêtre à leur propre rythme, seulement
quand elles sont visibles et que la fenêtre a le focus.

## Poids

Mesuré sous Linux avec le profil de publication, un compte sur `turbocord-server`, X11 et le
moteur de rendu logiciel de Mesa, qui charge à lui seul environ 100 Mo de bibliothèques
partagées :

| | Mémoire résidente | Mémoire propre (`RssAnon`) | Processeur |
|---|---|---|---|
| Fenêtre ouverte, au repos | 218 Mo | 63 Mo | 0,4 à 0,6 % d'un cœur |
| Fenêtre fermée | 123 Mo | 23 Mo | rien de mesurable en 20 s |
| Démarré avec `--hidden` | 31 Mo | 4 Mo | 10 ms en 40 s |

La fenêtre apparaît environ 0,2 s après le démarrage, ou après un clic sur l'icône. Le programme
pèse 56 Mo (17 Mo une fois compressé avec `xz`), dont environ 5 Mo pour le moteur des extensions.
Aucune mesure n'a été faite avec une vraie carte graphique, et les deux dernières lignes n'ont pas
été mesurées de nouveau depuis qu'il y a des appels.

L'allocateur reste celui du système, qui rend ses pages libres à la fermeture de la fenêtre
(`malloc_trim`). Préchargés à sa place, sans appel équivalent, mimalloc et jemalloc occupaient
64 à 66 Mo avec la fenêtre ouverte et en gardaient 59 à 61 Mo une fois celle-ci fermée.

## Le son sans carte son

Les tests de `turbocord-audio` inventent leurs appareils. Pour essayer les vrais, PulseAudio ou
PipeWire peuvent jouer dans le vide, et l'un de ces haut-parleurs muets peut servir de micro :

```sh
export XDG_RUNTIME_DIR=$(mktemp -d)
pulseaudio -n --exit-idle-time=-1 -L module-native-protocol-unix -L "module-null-sink sink_name=speakers" \
  -L "module-null-sink sink_name=mouth" -L "module-remap-source source_name=microphone master=mouth.monitor" &
pactl set-default-sink speakers; pactl set-default-source microphone

paplay -d mouth voice.wav &                                          # quelqu'un parle
cargo run --release -p turbocord-audio --example talk -- 10 people=3  # s'entend trois fois, et dit ce que cela coûte
cargo run --release -p turbocord-audio --example talk -- 10 in=voice.wav out=result.wav   # avec des fichiers seulement
```

`cargo test -p turbocord-core --test calls` fait passer des appels entiers entre plusieurs
applications et le vrai serveur, dans le temps qu'ils prennent ; ceux de `calls::shows` partagent des
écrans et des caméras, dont les images disent leur numéro. Un de ces tests, ignoré, rejoint un
appel avec autre chose : un bot, ou un autre client.

`scripts/try-network.py`, en root, lance ce même test entre des espaces de noms réseau : un
ordinateur derrière un NAT, l'autre au bout d'une ligne qui retarde, perd des paquets, ou bloque
l'UDP dès le début ou en cours de route. Il demande `iproute2`, `iptables`, `ethtool` et `curl`, et ne
touche à rien hors de ses espaces de noms.

`cargo test -p turbocord-server --test server video` fait transporter des écrans et des caméras par
notre client et notre serveur, sur des lignes qui perdent, retardent et se rétrécissent. Aucune image
n'est décodée : certaines sont celles de `crates/server/tests/data/clip.h264`, 60 images d'une fractale encodées
pour cela. Deux de ces tests sont ignorés : `measure_ten_viewers` donne le coût du serveur, de
préférence compilé en « release » (`SERVER_PROGRAM`), et `another_implementation_shares_and_watches`
lance le programme que nomme `OTHER_CLIENT`, un autre client avec qui partager et regarder. Il a été
essayé avec un script autour de `dave.py`, donc de la bibliothèque de Discord lui-même.

`cargo test --release -p turbocord-audio costs -- --ignored --nocapture` donne le coût de chaque
étape. Les compilations « release » comptent ici : voyez les niveaux d'optimisation dans
[VOICE.md](VOICE.md#budget).

## Des images sans écran ni carte graphique

`cargo test -p turbocord-video --test video` fait passer de vraies images par un vrai codec et par le
processus qui décode. Il lance un `Xvfb`, un `pipewire` et un `dbus-daemon` à lui, et dit quand il
laisse des tests de côté faute de l'un d'eux. OpenH264 est compilé depuis ses sources pour cela, avec
un compilateur C++ ; `nasm` le rend plus rapide, sans être nécessaire.

Pour voir ce que peut faire un ordinateur, et ce que cela coûte, avec le codec du système ou celui de
Cisco :

```sh
cargo run --release -p turbocord-video --example share                             # ce qu'il y a à partager
cargo run --release -p turbocord-video --example share -- 10 screen height=1080 codec=dossier still=derniere.ppm
```

`dossier` contient le fichier de Cisco une fois décompressé, sous le nom que lui donne
`crates/video/src/openh264.rs`.

Les deux images sur lesquelles un décodeur s'essaie, `crates/video/src/watch/*.h264`, sont écrites par
`cargo test -p turbocord-video --lib -- --ignored make_the_samples`.

## Fichiers générés

**Icônes.** Les `crates/ui/assets/icons/*.svg` viennent de Material Symbols Rounded
(Apache-2.0). Pour en ajouter une, ajoutez une ligne à la liste de `crates/ui/src/icons.rs` avec
son nom sur <https://fonts.google.com/icons>, `1` si elle est pleine ou `0` sinon, et un nom de
fichier, puis lancez

```sh
cargo run -p turbocord-ui --example export_icons --features export-icons
```

qui réécrit tout le dossier. Cette fonctionnalité n'intègre la police de 15 Mo que dans
l'exemple. Une icône que le kit Material utilise de lui-même et qui manque dans la liste ne
dessine rien ; un test vérifie celles qu'il nomme.

**Polices.** `crates/ui/assets/fonts` vient des paquets npm `@fontsource/<police>`, chacun décompressé dans
`x/<police>/package`, et est écrit par `crates/ui/scripts/fonts.py . crates/ui/assets/fonts`, qui demande
`fonttools` et `brotli`. Une police qui réserve son nom ne peut pas être réduite : elle reste dehors.

**Traducteur.** `crates/translate/engine.wasm` est compilé depuis `crates/translate/engine` par
`crates/translate/engine/build.sh` (il faut la cible `wasm32-unknown-unknown`) ; un test échoue
si on l'a oublié. `packs.tsv` est écrit par `scripts/packs.py`, qui télécharge chaque modèle une
fois pour en prendre l'empreinte. Pour voir ce que dit et ce que coûte le traducteur :

```sh
echo "Salut, ça va ?" | cargo run --release -p turbocord-translate --example measure -- /tmp/packs fr en
```

**Transcription.** `vendor/tinyasr` est une copie des sources au commit que nomme son README ; `packs.tsv` liste les
modèles de ce même commit. Pour entendre un fichier, puis quelqu'un qui le dit dans un appel de la démo :

```sh
cargo run --release -p turbocord-speech --example hear -- /tmp/models mots.wav fr en
cargo run -p turbocord --example demo -- talk 3080 lounge omar:say=mots.wav   # 16 kHz, un seul canal
```

**Emojis.** `crates/ui/assets/emoji.tsv` contient les noms, les mots-clés et les codes courts en
anglais et en français, tirés du paquet npm `emojibase-data` (MIT) :

```sh
npm pack emojibase-data && tar xzf emojibase-data-*.tgz
python3 -I crates/ui/scripts/emoji.py package > crates/ui/assets/emoji.tsv
```
