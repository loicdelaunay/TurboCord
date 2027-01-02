# Architecture

[English](../ARCHITECTURE.md)

TurboCord est un client de bureau compatible avec Discord (Linux, Windows, macOS)
écrit en Rust, un petit serveur à héberger soi-même qui parle le même protocole, et un
système d'extensions exécutées dans un bac à sable. Ce document consigne les décisions
prises et les contrats entre crates. Quand le code et ce document se contredisent,
corrigez l'un des deux dans la même modification.

## Décisions

| Sujet | Décision |
|---|---|
| Discord officiel | Pris en charge avec le compte de l'utilisateur, après un avertissement affiché une seule fois : les clients tiers ne sont pas autorisés et le compte peut être suspendu. Le client se présente sous son vrai nom (`browser: "TurboCord"`), n'agit qu'à la demande de l'utilisateur, ne résout et ne contourne jamais un CAPTCHA (il renvoie l'utilisateur vers le client officiel) et n'envoie aucune télémétrie. |
| Connexion | E-mail + mot de passe + MFA, token collé, QR code. La gateway du QR code n'accepte que les connexions dont l'`Origin` est discord.com ; c'est le seul endroit où cet en-tête est envoyé. L'utilisateur répond à un captcha sur la page de Discord elle-même (`accounts/web.rs`, WebView2 ou WebKit, pas sous Linux), qui nous donne la session qu'elle a ouverte. |
| Plusieurs serveurs | Une seule barre de guildes, regroupées par instance ; messages privés et amis réunis, avec un filtre ; les onglets peuvent mélanger les instances, tout comme les volets qui se partagent la fenêtre. |
| Auto-hébergement | `turbocord-server`, conçu pour un VPS : configuration par fichier, HTTPS automatique (ACME), image Docker, inscription sur invitation. Le démarrer localement depuis l'application est secondaire. Les serveurs Spacebar peuvent être ajoutés comme instances distantes. |
| Extensions | Composants WebAssembly (SDK Rust), permissions explicites, aucun accès aux tokens. Listes d'extensions : la nôtre, et toutes celles que l'utilisateur ajoute (`registry/index.json` d'un dépôt GitHub) ; ou directement n'importe quel `owner/repo`. |
| Premières extensions | *Saisie partout* : qui est en train d'écrire, à côté des salons et des guildes. *Messages supprimés* : gardés en mémoire seulement, perdus à la fermeture de l'application. |
| Mises à jour | Depuis les Releases GitHub, signées, téléchargées en arrière-plan, appliquées au redémarrage. Une extension qui demande de nouvelles permissions attend l'accord de l'utilisateur. |
| Apparence | La structure de Discord avec les finitions de Material 3 : voir [DESIGN.md](DESIGN.md). |
| Interface | GPUI Kit + `gpui-kit-material`, couleurs dynamiques tirées d'une graine. Densité : super compact, compact, normal, large ; choisie à la main, ou au besoin automatiquement selon la largeur de la fenêtre. |
| GIF | La recherche propre à l'instance, Klipy, Giphy (clés fournies par l'utilisateur), les favoris et un dossier local. |
| Traductions | Sur cet ordinateur, désactivées par défaut : les modèles de Mozilla pour Firefox, téléchargés une langue à la fois, exécutés par un module WebAssembly. Voir le crate `translate`. |
| Parole | Sur cet ordinateur, désactivée par défaut : `tinyasr`, avec un modèle par groupe de langues, téléchargé la première fois qu'il faut. Les notes de vocal gardent du texte, jamais de son. Voir le crate `speech`. |
| Langues | Français et anglais, d'après la langue du système. |
| Mode développeur | Performances en surimpression, inspecteur réseau, données brutes, console des extensions. |
| Hors périmètre pour l'instant | Android. Jamais : l'achat de Nitro, les Quêtes ; pour ceux-ci comme pour les Activités, un lien mène à discord.com. |
| Licence | GPL-3.0-only ; le SDK des extensions, ses fichiers WIT et les extensions d'exemple sont sous licence MIT. |

## Règles

1. **Routage.** Tout objet d'un serveur est désigné par `Key { instance, id }`. Un
   `Snowflake` seul ne décide jamais de la destination d'une requête. Un token n'est
   envoyé qu'aux hôtes de sa propre instance (REST, gateway), et jamais à un CDN. Le token
   d'un appel, qui n'ouvre que cet appel, va lui aussi à l'hôte de l'instance, ou à
   `*.discord.media` pour Discord officiel : jamais ailleurs, quelle que soit l'adresse que
   donne un serveur.
2. **Au repos, rien ne tourne.** Aucun minuteur ne se déclenche tant que rien n'est
   affiché ni en attente. Les changements d'état arrivent à l'interface par lots. La
   fenêtre peut se fermer en laissant l'application en arrière-plan, où seuls subsistent
   les heartbeats de la gateway, et l'appel s'il y en a un : ses threads partent avec lui.
3. **Mémoire bornée.** L'historique des messages de chaque salon, les salons ouverts, les
   images, les journaux de l'inspecteur et les messages supprimés ont tous un plafond.
4. **L'interface ne bloque jamais.** Le réseau et le disque passent par un seul petit
   runtime tokio.
5. **Les secrets** sont dans le trousseau du système ; s'il n'y en a pas, l'utilisateur en
   est averti et le token ne dure que le temps de la session. Ils n'atteignent jamais les
   journaux, l'inspecteur ni les extensions.
6. **Aucune télémétrie.** Les requêtes ne vont que vers : les instances ajoutées par
   l'utilisateur, les fournisseurs de GIF activés, les médias des messages, les
   pochettes de ce qui est en lecture quand le contrôle des médias est activé, le serveur
   vocal d'un appel que l'on a rejoint, et GitHub pour les mises à jour (désactivable) :
   `github.com` pour les versions publiées, `raw.githubusercontent.com` pour le catalogue
   d'extensions et pour les thèmes importés depuis un lien ; `storage.googleapis.com`, où Mozilla publie ses modèles, quand
   l'utilisateur télécharge un pack de langue ; `ciscobinary.openh264.org`, où Cisco publie son
   codec H.264, quand l'utilisateur accepte de le télécharger.
7. **Discord officiel a droit à moins.** Ce qu'il réserve aux bots, ou demande de faire sur
   son propre site (suppression en masse, second facteur, suppression du compte), reçoit
   `Error::Unsupported` sans qu'aucune requête ne parte.
8. **Les messages viennent d'inconnus.** Une carte d'invitation ne demande rien à un
   serveur où l'utilisateur n'a pas de compte tant qu'il n'a pas cliqué dessus : le
   propriétaire de ce serveur saurait sinon qui la lit.

## Crates

```
model ──┬── client ── core ──┬── app
        ├── plugin-host ─────┤
        └── server           │
rtp ─────── client, server   │
audio ───── core             │
video ───── core             │
translate ── packs ──────────┤
speech ───── packs ──────────┤
shrink ───── audio ──────────┤
theme ───── ui ──────────────┤
update ──────────────────────┘      plugin-sdk ── extensions/*
```

`model`, `rtp`, `client`, `audio`, `video`, `core`, `theme`, `plugin-host`, `packs`, `translate`, `speech`, `shrink`, `update` et
`server` ne dépendent pas de GPUI et se testent sans affichage. `core` est aussi testé face au vrai `server`
(`crates/core/tests/interop.rs`). `plugin-host` ne prend que `Key` dans `model`.

### model : le protocole

Les types communs aux deux côtés, tolérants à la lecture : les champs absents ou `null`
prennent leur valeur par défaut, les genres et champs inconnus sont acceptés. `Event` a une
variante pour chaque évènement auquel l'un des deux côtés réagit. `Ready.guilds` est un
`Vec<Option<Guild>>`, lu une guilde à la fois (d'un seul bloc, il coûterait dix fois sa
taille) ; `None` marque une guilde illisible, car d'autres listes suivent le même ordre. La
lecture d'un `Component` n'échoue jamais : ce qui n'est pas compris devient `Unknown`, avec
son contenu brut.

`voice` contient ce qui se dit sur le WebSocket d'un appel : `ClientMessage` et `ServerMessage`
(JSON), `DaveCommand` et `DaveEvent` (binaires, dont le contenu est laissé à la bibliothèque de
chiffrement). Les tokens des messages sont des `Secret`, les clés des `SecretKey` : afficher un
évènement ne les montre jamais.

### rtp : les paquets d'un appel

Tout ce que les deux côtés lisent et écrivent en UDP, sans réseau ni horloge : `Kind::of`
reconnaît un datagramme, puis viennent `discovery`, `ping`, `Packet` avec ses `Extensions`,
`rtcp` et `Ssrcs`. Là où l'UDP est bloqué, `tunnel::Queue` dit ce qui peut partir par un WebSocket,
et abandonne ce qui est en retard.

```rust
pub enum Mode { Aes256Gcm, XChaCha20Poly1305 }      // Mode::choose(&ready.modes)
pub enum Side { Client, Server }                    // chacun compte dans sa moitié
pub struct SessionKey(..);                          // SessionKey::new(mode, &secret), Clone
impl Sealer { pub fn new(key: SessionKey, side: Side) -> Self; pub fn append(&mut self, out: &mut Vec<u8>, write: impl FnOnce(&mut Vec<u8>)) -> Result<(), SealError>; pub fn left(&self) -> u32 }
impl Opener { pub fn new(key: SessionKey, from: Option<Side>) -> Self; pub fn open<'a>(&mut self, datagram: &'a mut [u8]) -> Result<Opened<'a>, OpenError> }
pub struct Opened<'a> { pub packet: &'a [u8], pub counter: u32, pub newest: bool }
```

- Un seul `Sealer` par session et par côté, gardé lors d'une reprise : un second utiliserait de
  nouveau les mêmes compteurs. Quand il en reste moins de `RENEW_BELOW`, ouvrez une autre session.
- `Opener::new(key, None)` ne sert que pour les serveurs de Discord : leur façon de compter est
  inconnue.
- Un relais ne suit un changement d'adresse que pour un paquet `newest`.
- Rien de ce qu'envoient des inconnus ne provoque de panique, et les listes sont bornées :
  `tests/hostile.rs` essaie 250 000 paquets abîmés à chaque exécution, toujours les mêmes.

### client : une instance

```rust
pub struct Endpoints { pub name: String, pub api: Url, pub gateway: Url, pub cdn: Url, pub quirks: Quirks,
                       pub remote_auth: Option<Url> /* connexion par QR code : Discord seulement */ }   // serde : enregistré par core
impl Endpoints { pub fn discord() -> Self; pub async fn discover(host_or_url: &str) -> Result<Self>; pub fn cdn(&self) -> Cdn; }
pub struct Quirks { pub official: bool, pub bulk_subscriptions: bool, pub cdn_resize: bool, pub gif_search: bool }

pub struct Rest { .. }            // Clone ; détient le token, les limites de débit, l'URL de base
pub enum Error { Unauthorized, Captcha, MfaRequired(MfaChallenge), RateLimited{..}, Api{status, error}, Unsupported, .. }
pub mod auth;                     // connexion, MFA, inscription (serveur auto-hébergé), QR code (remote auth v2), secrets d'authentificateur
pub struct GatewayHandle { .. }   // spawn(rt, endpoints, token, options) -> (handle, mpsc::Receiver<GatewayEvent>)
pub enum GatewayEvent { Status(Status), Event(model::Event), TokenRotated(Token) /* à enregistrer, puis Rest::set_token */ }
pub struct Cdn;                   // construit les URL : avatar, icône, emoji, autocollant, bannière, pièce jointe
/// Échanges REST et trames de la gateway confondus, secrets masqués. Ne coûte rien tant que `enabled()` vaut false.
pub trait Inspector: Send + Sync { fn record(&self, entry: Record); fn enabled(&self) -> bool; }
```

- Un serveur se décrit lui-même : son nom est affiché avec son adresse, son API et sa
  gateway doivent aller ensemble, et aucune des deux ne peut être celle de Discord.
- Les WebSockets sont ouverts par le même client HTTP que REST : le proxy du système (HTTP,
  HTTPS, SOCKS5) et ses certificats valent pour les deux, jamais pour les adresses locales.
- Les requêtes attendent jusqu'à 30 s la fin d'une limite de débit. Les messages d'un même
  salon partent dans l'ordre.
- Les fichiers sont envoyés avant leur message, et supprimés s'il est refusé ou abandonné.
- `GatewayHandle::set_voice_state` rejoint, déplace, coupe le micro et quitte : tout notre état, à
  chaque fois. Il n'est dit qu'une fois : une nouvelle session n'est dans aucun salon tant qu'on
  ne le redemande pas.
- Un token renouvelé (`edit_account`, `enable_totp`...) sert aussitôt dans `Rest` ;
  l'appelant l'enregistre et le transmet à `GatewayHandle::set_token`.

`voice` est une connexion à un serveur vocal : WebSocket, UDP ou le tunnel qui le remplace, chiffrement, reprise. Un salon, un
appel privé, un partage envoyé et un partage regardé sont du même type. Il ne connaît ni carte son
ni codec, et rien de la gateway principale.

```rust
pub fn connect(rt: &Handle, endpoints: &Endpoints, target: Target, options: Options) -> (VoiceHandle, mpsc::Receiver<VoiceEvent>);
pub trait Receive: Send + Sync { fn sound(&self, frame: SoundFrame<'_>); fn video(&self, frame: VideoFrame<'_>) {} }
```

- Les évènements passent par le canal, et aucun n'est perdu. Les trames vont directement à
  `Options::receiver`, et les nôtres partent par un `Sender` : depuis n'importe quel thread, sans
  attendre, abandonnées quand personne ne pourrait les lire.
- `Target::guild`, `call` et `stream` nomment le groupe de chiffrement ; tout autre est refusé. Un
  appel sans chiffrement de bout en bout l'est aussi, sauf sur une scène de Discord officiel.
- `Reason` dit que faire à la fin : `SessionLost` redemande à la gateway principale, une fois ;
  `Disconnected` attend un déplacement pendant quelques secondes ; les autres s'arrêtent là. Les
  coupures se réparent à l'intérieur.
- `Person::state` vaut pour une personne : une clé en retard ou perdue se voit là, et ne met pas fin
  à l'appel.
- Rien ne part tant que personne ne pourrait le lire : `Sender::sound` ne fait alors rien.
- Un `VOICE_SERVER_UPDATE` dont l'endpoint est nul ne le regarde pas : `core` abandonne le
  handle, et se connecte de nouveau quand arrive le suivant.
- La vidéo : `Options::video` dit à quoi sert la connexion, ce qui ne peut pas changer.
  `VoiceHandle::publish` annonce la nôtre, `Sender::video` en envoie les images, abandonnées avec
  celles qui en ont besoin quand le réseau est en retard ou que personne ne regarde cette qualité.
  `want` demande celles de quelqu'un. Elles viennent dans l'ordre, et aucune après un trou jusqu'à
  une image entière, que la connexion demande d'elle-même. `VoiceEvent::KeyframeWanted`, `Bitrate`
  et `Wanted` s'adressent à l'encodeur. Voir
  [Comment voyagent les images](VOICE.md#comment-voyagent-les-images).
- `GatewayHandle::stream` demande à la passerelle principale de partager, de regarder, d'arrêter ou
  de mettre en pause un écran. `Event::StreamCreate` puis `StreamServerUpdate` donnent ce qu'il faut
  à `Target::stream`.
- Le chemin des paquets ne regarde que lui, et peut changer pendant un appel : `Status::Connected`
  et `Measures::route` le disent. `Reason::NoRoute` : le réseau bloque l'UDP, et il n'y a pas de
  tunnel.

### audio : le son d'un appel

```rust
impl Engine {
    pub fn start(backend: Box<dyn Backend>, settings: Settings, controls: Controls, host: Box<dyn Host>) -> Result<Engine>;  // rend la main aussitôt
    pub fn configure(&self, settings: Settings); pub fn control(&self, controls: Controls);   // tout, à chaque fois
    pub fn playback(&self) -> Playback;                                                       // Clone, pour le côté réseau
    pub fn set_volume(&self, source: Source, volume: f32); pub fn levels(&self) -> Levels; pub fn play(&self, cue: Cue);
    pub fn measures(&self) -> Measures;                                                       // ce qui a été inventé pour combler les trous, les délais
}
pub trait Host: Send { fn encoded(&mut self, frame: Encoded<'_>); fn event(&mut self, event: Event); }
pub trait Backend: Send { .. }                      // system() pour les appareils de l'ordinateur, Synthetic pour les tests, file::Files
```

- Un seul thread fait tout le travail, au rythme des haut-parleurs. Un second ne fait qu'ouvrir et
  fermer les appareils, ce qui peut prendre une seconde. Tous deux disparaissent avec les appareils
  quand `Engine` est abandonné. Les `Settings` sont enregistrés, les `Controls` ne valent que pour
  un appel : micro coupé (il se ferme), son coupé (les haut-parleurs aussi), touche tenue, test,
  débit. Micro et son coupés, un appel n'utilise pas le processeur.
- Un appareil en panne, débranché ou devenu muet est rouvert ; celui par défaut remplace un appareil
  choisi qui n'est pas là, jusqu'à son retour. Sous Linux, un flux ne passe jamais de lui-même à un
  autre micro : ce que le serveur prendrait est souvent ce que jouent les haut-parleurs.
- Le moteur décide quand la parole commence et finit, et donne les cinq trames de silence qui
  précèdent une pause. `core` se contente de passer chaque `Encoded` à `Sender::sound`, après un
  seul `Sender::speaking` pour tout l'appel.
- `core` transforme une `SoundFrame` en `Received`, avec comme `Source` la personne et le fait que
  ce soit ou non le son d'un écran : un volume pour chacune.
- Linux : le moteur parle directement à PulseAudio et à PipeWire, ne cherche ALSA que si aucun des
  deux ne répond, et n'est lié à rien. Windows et macOS : `cpal`.
- Dans les tests, `Synthetic` joue une note par personne, et une `Ear` dit ce qui en est sorti. Les
  notes demandent `Synthetic::settings()` : le nettoyage les prend pour du bruit.
- `share::Sharing::start(Heard, bitrate, Box<dyn Listener>)` enregistre ce qui accompagne un écran
  partagé : `Heard::Computer`, ou `Heard::Program` avec le processus d'une fenêtre
  (`video::Offer::process`). Il ne contient jamais ce que joue l'appel ; `Why::Unsupported` dit que
  c'est inévitable, et il n'y a alors pas de son. Ses trames vont au `Sender` du partage, pas à
  celui de la voix. Il peut mettre une seconde à démarrer : pas depuis l'interface.

### video : les images d'un appel

Comment chaque système s'y prend, ce qui a été vu en marche et ce que cela coûte est dans
[VOICE.md](VOICE.md#capturer-et-encoder).

```rust
pub trait Backend: Send + Sync {                    // System pour cet ordinateur, synthetic::Synthetic pour les tests
    fn offers(&self) -> Result<Offers>;             // écrans, fenêtres, caméras ; ou un choix fait par le bureau (Wayland)
    fn preview(&self, source: &Source, size: (u32, u32)) -> Result<Image>;
    fn codecs(&self) -> Codecs;                     // { encode, decode } : System | OpenH264 | None(raison)
    fn record(&self, source: Source, settings: Settings, controls: Controls, host: Box<dyn Host>) -> Result<Box<dyn Recording>>;
    fn watch(&self, viewer: Box<dyn Viewer>) -> Result<Box<dyn Watching>>;
}
pub trait Recording: Send + Sync { fn control(&self, controls: Controls); fn ask_keyframe(&self, layer: u8); }  // abandonné : fermé
pub trait Host: Send { fn encoded(&mut self, picture: Encoded<'_>); fn preview(&mut self, image: Image) {} fn event(&mut self, event: Event); }
pub trait Watching: Send + Sync { fn push(&self, picture: Received<'_>); fn show(&self, size: Option<(u32, u32)>); }
pub trait Viewer: Send { fn image(&mut self, image: Image); fn event(&mut self, event: ViewerEvent); }
pub fn run_decoder();                               // en tout premier dans main : ce processus est peut-être un décodeur
impl OpenH264 { pub fn new(dir) -> Self; pub fn is_installed(&self) -> bool; pub fn install(&self, packed: &[u8]) -> Result<(), InstallError>;
                pub fn library(&self) -> Option<PathBuf>; pub fn remove(&self) -> io::Result<()> }
```

- Capturer et encoder ne font qu'un, pour qu'une image puisse rester sur la carte graphique. Les
  `Settings` valent pour une capture, les `Controls` (débit, qualités voulues, aperçu) changent à
  tout moment.
- `Encoded` et `Received` sont le H.264 que transporte `client::voice`. Une `Image` est prête à
  être dessinée, à la taille de sa vue, et passe de main en main sans copie.
- Rien d'une dépendance ne se voit, et aucun type n'affiche une image.
- Une capture a un thread, qui dort jusqu'à ce que le système ou une commande le réveille, et un
  autre sous X11 et Wayland. Sa première image est prise même quand personne ne regarde, pour
  qu'`Event::Formats` dise ce qui est à annoncer.
- Chaque `Watching` a un thread et un processus, qui dorment entre deux images. Le processus est là
  tant que la vidéo est montrée : la cacher y met fin, la montrer de nouveau en lance un et demande
  une image entière. `image` n'est appelée que quand quelque chose a changé.
- Sans le droit de voir l'écran, macOS donne un écran sans nom et aucune fenêtre : c'est en le
  lançant que l'utilisateur est interrogé, et `Error::Refused` est donnée entre-temps.
- `codecs()` lance un processus et essaie un encodeur la première fois : jusqu'à quelques secondes,
  jamais depuis l'interface.
- Il n'a pas de réseau : l'application télécharge le fichier de Cisco après un accord, avec
  `Build::url`, et `install` ne garde que celui dont l'empreinte est dans le code source.
- `Synthetic` n'a pas d'horloge : un test dessine chaque image avec `Hand::draw`, et chacune dit son
  numéro. Son « H.264 » a la forme du vrai, pour être découpé et transporté, et rien dedans. Pour de
  vrais codecs sans écran, la fonctionnalité `testing` donne `System::built`, avec un OpenH264
  compilé depuis ses sources, et un `testing::Painter` dont les images disent aussi leur numéro, à
  toute taille. Le programme qui s'en sert doit avoir un `main` qui appelle `run_decoder` : voir
  `crates/video/tests/video`. **Cette fonctionnalité n'entre jamais dans ce qui est publié** : seules
  des `dev-dependencies` peuvent la demander.

### core : l'application sans sa fenêtre

```rust
pub struct Core { .. }  // Clone ; se ferme avec son dernier clone
impl Core {
    pub async fn start(config: CoreConfig, hooks: Arc<dyn Hooks>) -> Result<(Core, ChangeReceiver)>;
    pub fn read<R>(&self, f: impl FnOnce(&State) -> R) -> R;   // l'état est verrouillé : n'appeler aucune autre méthode à l'intérieur
    pub fn view(&self, f: impl FnOnce(&mut View));             // ce qui est à l'écran : commande le chargement, la lecture, les abonnements
    // Une méthode async par action de l'utilisateur ; chacune prend une Key (ou un InstanceId) et s'adresse à cette instance.
}
/// `recv().await -> Option<Changes { set: HashSet<Change>, notices: Vec<Notice> }>`, depuis n'importe quel exécuteur. Ce
/// n'est pas un canal : tout ce qui se passe s'accumule dans un seul lot jusqu'à ce qu'il soit pris.
pub struct ChangeReceiver;
/// Une partie de l'état à regarder de nouveau ; envoyé seulement pour ce qui est affiché, sauf les pastilles.
pub enum Change { Instances, Connection(InstanceId), Guilds, Guild(Key), Channels(Key), PrivateChannels, Messages(Key), Unread(Key), Typing(Key), Members(Key), AutoMod(Key), Integrations(Key), Presence, Relationships, Settings, Tabs, Call, Secrets }
/// Ce qui n'arrive qu'une fois : une notification, une connexion expirée, un formulaire à remplir...
pub enum Notice { Notify(Notification), LoginExpired(InstanceId), Form(Box<Form>), CallEnded { channel: Key, why: CallEnd }, .. }

/// Appelés de façon synchrone côté réseau, sans aucun verrou ; doivent répondre vite. Tous ont une implémentation par défaut.
pub trait Hooks: Send + Sync {
    fn before_send(&self, channel: Key, content: String) -> String;           // pour l'application elle-même : les extensions n'y ont pas droit
    fn on_event(&self, instance: InstanceId, event: &Event);                   // avant que l'état change
    fn on_edited(&self, before: &Message, after: &Message, channel: Key);      // avant que le texte soit remplacé
    fn on_edit(&self, before: &Message, channel: Key) -> bool;                 // faut-il garder l'ancien texte
    fn on_delete(&self, message: &Message, channel: Key) -> DeleteDecision;    // Remove | Keep
    fn on_typing_stop(&self, channel: Key, user: Snowflake);                   // message envoyé, abandon ou connexion perdue
    fn wants_recent_messages(&self) -> bool;                                   // en retenir 1000 pour les salons fermés
}
```

`State` contient les instances, les guildes, les salons, des fenêtres de messages bornées,
les membres vus, les présences, les états de lecture, les relations, les réglages de
notification, les saisies en cours, les onglets et leurs volets. Il en déduit les pastilles
de non-lus, les permissions, les arborescences de salons triées et les notifications à
envoyer ou non. Il ne contient jamais de token.

Une fenêtre de messages est une suite continue. Tout ce qui a pu être manqué après sa fin
(une nouvelle session, une guilde qui a seulement annoncé qu'un salon avait avancé) est
rechargé, et les messages reçus entre-temps ne passent jamais pour ceux qui suivent. Ce dont
le raccord n'est pas certain est abandonné, et revient en faisant défiler. Un salon compte
comme lu une fois que l'interface a signalé que sa fin est à l'écran et que rien ne la
recouvre (`View`).

`Tabs` contient les volets (`PaneId`, six au plus), les onglets de chacun, et l'arbre qui
dit comment ils se partagent la fenêtre (`Layout` : des lignes et des colonnes de parties
avec leur proportion, jamais deux du même axe l'une dans l'autre). C'est du code pur :
partager, déplacer, copier, fermer et restaurer depuis `state.json`, tout se passe là. Un
seul volet est actif. Les méthodes qui ne nomment aucun volet portent sur lui, tout comme
`shown_channel` et `shown_guild` : la barre latérale, les membres, les extensions. Ce qui est
chargé, suivi par abonnement et lu, c'est ce que montre *n'importe quel* volet,
`shown_channels` : une action qui se termine plus tard va au volet d'où elle vient, pas au
volet actif, et laisse le focus du clavier où il est. `View::alone` indique qu'il n'y a de
place que pour le volet actif, `View::at_bottom` quels volets montrent la fin de leur
conversation. Les onglets enregistrés restent une seule liste, avec la disposition à côté :
ainsi, une version sans volets, ou une disposition abîmée, les montre tous dans un seul
volet.

Un salon ouvert dans deux volets a une seule fenêtre de messages, qui suit le dernier volet
utilisé, ou celui qu'on a fait défiler en dernier, quand il faut en charger davantage, et un
seul brouillon, le texte d'un seul volet.

Tout marquer comme lu se voit aussitôt, et les serveurs ne l'apprennent que lorsqu'on ne peut
plus l'annuler : `read_everything` et `undo_read_everything`. Ce qu'un serveur n'a pas pu
apprendre redevient non lu. Un texte long part par `send_in_turn`, découpé par `split` : chaque
message attend le précédent, et ce qui n'est pas parti revient dans le champ, ou devient le
brouillon si vous quittez.

Ce que sait le compte l'emporte sur cet ordinateur. Une mise en sourdine prend fin à la date
prévue, où qu'elle ait été réglée, et un statut personnalisé aussi. Un statut choisi ailleurs
s'applique ici. L'ordre des guildes est envoyé au compte, sauf sur Discord officiel, où il
reste local : son format de réglages actuel n'est pas implémenté, et une erreur déferait les
dossiers de l'utilisateur. Les résultats des fournisseurs de GIF ne sont jamais mélangés : les
règles de KLIPY exigent une section à part, sans mise en cache.

Les identifiants d'une instance ne veulent rien dire sur une autre. Un message transféré
ailleurs passe par `markup::portable`, qui écrit les mentions, les salons, les rôles et les
emojis personnalisés par leur nom, et il part sans le droit de notifier qui que ce soit.

**L'appel.** Il y en a un au plus, quel que soit le nombre de comptes et de volets. Une seule tâche
(`core::call`) le détient : elle demande une place à la gateway principale, puis relie
`client::voice` au moteur de son. Elle dort quand il n'y a pas d'appel, et ne sait rien de la
fenêtre : la fermer n'y change rien.

```rust
impl Core {
    pub fn join_call(&self, channel: Key) -> Result<()>;      // quitte l'appel précédent, sur n'importe quelle instance ; sert aussi à se déplacer
    pub fn leave_call(&self);
    pub async fn start_call(&self, channel: Key) -> Result<()>;   // privé : rejoint, et appelle les autres s'il n'y avait pas d'appel
    pub async fn refuse_call(&self, channel: Key) -> Result<()>;  // sur tous les appareils ; muet ici aussitôt
    pub async fn ring(&self, channel: Key, person: Option<Snowflake>) -> Result<()>; pub async fn stop_ringing(&self, channel: Key, person: Snowflake) -> Result<()>;
    pub fn mute_self(&self, muted: bool); pub fn deafen_self(&self, deafened: bool);   // gardés d'un appel à l'autre
    pub fn hear_person(&self, sound: PersonSound);            // { person: Key, volume: 0 à 4, muted }, pour vous seul
    pub fn push_to_talk(&self, held: bool); pub fn test_microphone(&self, on: bool);   // le test marche aussi sans appel
    pub async fn sound_devices(&self) -> Result<Devices>;
    pub fn sound_levels(&self) -> Option<Levels>; pub fn call_measures(&self) -> CallMeasures;   // demandés tant qu'ils sont affichés
}
pub struct Call { pub channel: Key, pub guild: Option<Key> /* None dans une conversation */, pub status: CallStatus /* Joining | Connected | Reconnecting */,
                  pub since: Option<u64> /* ms Unix : le chronomètre */, pub encrypted: Option<bool>, pub code: Option<String>,
                  pub people: BTreeMap<Snowflake, InCall /* { state, speaking } */>, pub speaking: bool }
```

- À lire : `State::call`, `State::sound` (vos appareils, et si l'un est en panne), `Saved::muted` et
  `deafened`, `Settings::voice` (appareils, nettoyage, seuil ou touche pour parler, volumes, le tout
  dans `config.toml` ; à changer par `update_settings`, l'appel suit aussitôt). `Change::Call`
  annonce tout cela, sauf les réglages. `State::voice_states` dit qui est dans un salon ou dans un
  appel privé, et qui a son micro coupé.
- `State::private_call` est l'appel en cours dans une conversation, que l'on y soit ou non, avec ceux
  que l'on appelle. `State::incoming` donne ce qui sonne ici, sur toutes les instances : on y répond
  par `join_call`. `core` fait sonner lui-même, avec ou sans fenêtre, et le signale par un
  `Notice::Notify` quand la fenêtre n'est pas devant (`NotificationKind::Call`, puis `MissedCall`).
- `since` part du moment où vous êtes connecté à un salon. Une coupure ou un autre serveur vocal n'y
  change rien, un autre salon si. Il ne dit pas depuis quand les autres sont là : aucun des
  évènements lus ne l'indique.
- `State::call_refused` dit d'avance pourquoi un salon ne peut pas être rejoint. Ensuite, c'est un
  `Notice::CallEnded`, jamais envoyé pour ce que l'utilisateur a fait lui-même.
- `people` contient les personnes du groupe de chiffrement, qui peuvent différer de celles que montre
  le serveur. `encrypted: Some(false)` et `PersonState::Unreadable` sont à montrer comme des problèmes.
- Une personne rendue muette par le serveur, ou qui n'a pas la permission de parler, n'est pas
  enregistrée non plus : son micro se ferme.
- Quand une connexion est perdue : `client::voice` répare ce qu'il peut ; une session perdue est
  redemandée, trois fois de suite au plus ; une nouvelle session de la gateway principale redemande
  la place. Après cinq minutes sans connexion, l'appel est terminé. Un autre appareil du compte qui
  rejoint un appel met fin à celui-ci.
- `CoreConfig::backends` donne les appareils de son : ceux de l'ordinateur, ou `Synthetic`. Les tests
  d'appels entiers sont dans `crates/core/tests/calls`, à travers un réseau que l'on coupe et qui
  perd des paquets.

**Ses vidéos.** `core::shows` les tient dans la tâche de l'appel : ce que l'on capture, une connexion par
partage, le nôtre ou ceux que l'on regarde, et un décodeur par vidéo à l'écran. Rien n'en survit à
l'appel, ni ne nous suit dans un autre salon.

```rust
impl Core {
    pub async fn video_offers(&self) -> Result<Offers>; pub async fn video_preview(&self, source: Source, size: (u32, u32)) -> Result<Image>;
    pub async fn video_codecs(&self) -> Result<Codecs>;
    pub fn start_sharing(&self, share: Share) -> Result<()>; pub fn stop_sharing(&self);   // Share { channel, source, name, settings, sound: Option<Heard> }
    pub fn turn_camera(&self, camera: Option<(Source, Settings)>) -> Result<()>;
    pub fn watch(&self, person: Key) -> Result<()>; pub fn stop_watching(&self, person: Key);
    pub fn video(&self, video: VideoId, size: (u32, u32)) -> Result<VideoFeed>;   // VideoId { person: Key, screen: bool }
    pub fn try_camera(&self, camera: Option<SourceId>, size: (u32, u32)) -> Result<CameraTest>;   // pour nous seuls, sans appel
    pub fn codec(&self) -> &OpenH264; pub async fn install_codec(&self, packed: Vec<u8>) -> Result<(), InstallError>; pub async fn remove_codec(&self) -> io::Result<()>;
}
impl VideoFeed { pub async fn next(&mut self) -> Option<Image>; pub fn resize(&self, size: Option<(u32, u32)>); }   // abandonné : plus rien n'est reçu
pub struct Videos { pub screen: Option<Sent>, pub camera: Option<Sent>, pub watched: BTreeMap<Key, Watched>, pub cameras: BTreeMap<Key, Option<(u32, u32)>>,
                    pub failed: BTreeMap<VideoId, video::Error> }
```

- À lire : `State::videos`, annoncé par `Change::Call`. Les images ne le sont pas : elles ne
  réveillent que la vue qui tient leur `VideoFeed`. Qui partage quelque chose est dans
  `GuildState::voice`.
- `State::sharing_refused` et `watching_refused` disent d'avance ce qui l'empêche. Ensuite, c'est un
  `Notice::VideoEnded`, jamais envoyé pour ce qu'a fait l'utilisateur, et l'appel continue. Seul
  `VideoEnd::wants_codec` invite à proposer le codec de Cisco.
- `Instance::video_limits` est le mieux qu'on puisse y envoyer, et `allowed_video` ce que deviennent
  les choix de l'utilisateur.
- Un écran est d'abord capturé, et le partage demandé au serveur seulement quand il y a une image :
  personne n'est averti d'un écran que l'utilisateur n'a finalement pas choisi. La caméra est annoncée dans
  notre état vocal, pour la même raison, quand elle donne quelque chose. Une autre source passe dans le même
  partage.
- Un partage a ses propres délais et ses propres tentatives. Après une nouvelle session de la gateway
  principale, il est redemandé quand notre place est confirmée, et ceux que l'on regardait quand leur
  auteur partage de nouveau : un serveur redémarré ramène tout. Sans connexion pendant 90 s, il est
  terminé.
- Les réponses ne disent pas à quoi elles répondent : seule compte la dernière attendue (`owed`).
- Un décodeur est là tant qu'un `VideoFeed` a une taille, 25 au plus. Celui qui échoue est dans
  `Videos::failed`, son audio continue, et un autre flux ou un autre codec essaie de nouveau.
- Le son d'un écran que l'on regarde s'entend, qu'il soit affiché ou non, avec un volume à lui
  (`PersonSound::stream`). Il ne montre personne en train de parler.
- Gardés dans `config.toml` (`Settings::video`) : taille, images par seconde, pointeur, son, et quelle
  caméra. Jamais qu'un écran était partagé, ni que la caméra était allumée.
- `CoreConfig::video` donne les appareils, `shared_sounds` ce que joue l'ordinateur.

Dossier de données : `config.toml` (réglages, instances, aucun secret), `state.json`
(onglets et volets, derniers salons, brouillons, GIF favoris, micro et son coupés ou non), `plugins/`, `themes/`,
`translator/` (packs de langue), `speech/` (modèles de la transcription), `notes/` (un fichier JSON par note de vocal), `codecs/` (le codec H.264 de Cisco, si l'utilisateur l'a téléchargé), `cache/` (images déjà vues, les plus anciennes partent d'abord, dans la limite de taille
choisie dans les réglages).

### plugin-host et plugin-sdk

Le modèle de composants de wasmtime ; le « world » WIT se trouve dans
`wit/turbocord-plugin.wit`. Une extension est un unique `plugin.wasm` qui embarque son
manifeste, si bien qu'une seule empreinte couvre le code et ses permissions. Les extensions
réagissent à des évènements et sont déclaratives : elles ne reçoivent que les évènements
couverts par leurs permissions, et répondent par des actions et des décorations que
l'application dessine ; elles ne modifient jamais un message sortant. Pas de WASI, des
limites de mémoire et de temps par appel, rien ne tourne au repos. La compilation se fait
dans un processus enfant (`run_compiler()` en tout premier dans `main`).

### packs et speech

`packs::Store` télécharge des fichiers dont la taille et l'empreinte sont écrites dans le programme, reprend là où il
s'était arrêté et ne garde jamais un fichier qui n'est pas celui attendu. `translate` et `speech` ont chacun leur
dossier.

`Listener::ask(sound, languages) -> receiver`, comme `Translator` : un thread qui démarre avec le premier son et se
termine après une minute sans rien à faire, avec deux modèles en mémoire au plus. Le moteur est `vendor/tinyasr`,
inchangé, et ses modèles viennent de son dépôt, au commit écrit dans `packs.tsv`. Une langue que personne ne parle
d'habitude ici doit être évidente : une erreur téléchargerait un modèle pour rien. Les licences sont créditées dans
`crates/speech/NOTICE.md`.

Ce que les gens disent dans un appel vient de `Core::write_down(wanted)` : `audio::Sentences` décode chaque personne à
part, à 16 kHz, et coupe aux pauses. Rien n'est copié ni décodé sans avoir été demandé, et cela ne dépend pas de ce
qui est joué ; ceux qu'on a rendus muets ne sont pas entendus, puisque le serveur ne les envoie pas.

### shrink

`shrink(source, kind, wish, folder, control)` bloque, sur un thread à elle, et donne un fichier plus léger ou dit
pourquoi non. Les images deviennent du WebP avec libwebp, en C et compilée avec le programme, car `image` ne l'écrit
que sans perte ; JPEG et PNG peuvent être demandés. Les sons deviennent de l'Opus (`audio::convert`). Les vidéos
deviennent du H.264 en MP4 avec ce qu'a le système, car les encodeurs sont gros et les siens utilisent la carte
graphique : Media Foundation sous Windows, `avconvert` sous macOS, `ffmpeg` là où il est installé, ce qu'il faut sous
Linux. Avec une limite, la qualité baisse d'abord, puis la taille. Aucune métadonnée ne suit. L'application garde les
résultats dans `lighter/`, vidé à chaque démarrage.

### translate

`Translator::ask(texts, languages) -> receiver`, sur un thread qui démarre avec le premier texte
et se termine après une minute sans rien à faire. Abandonner le receveur annule la demande.
`Packs` télécharge, vérifie et supprime les modèles listés dans `packs.tsv` ; `Language::of` donne
la langue, ou `None`.

- **Modèles** : ceux de Firefox Translations (MPL-2.0, comme le moteur), à l'adresse où Mozilla
  les publie. Un pack correspond à une langue, dans les deux sens avec l'anglais, par lequel
  passent les autres : 26 à 68 Mo. Chaque fichier est comparé au SHA-256 de la liste avant
  chaque utilisation. Cette adresse est publique mais prévue pour Firefox : avec beaucoup
  d'utilisateurs, il serait plus correct d'héberger nos propres copies (`PUBLISHER` dans
  `packs.rs`).
- **Moteur** : `fxtranslate`, la même inférence réécrite en Rust, compilée en module WebAssembly
  (`engine/`, 167 Ko, versionné sous le nom `engine.wasm`) et exécutée par le wasmtime dont les
  extensions ont déjà besoin. Aucun import, 256 Mo au plus, arrêt après 30 s. Au pire, le texte
  d'un inconnu échoue.
- **Pourquoi pas** les autres, mesurés du français vers l'anglais avec le même modèle
  (10 messages, 700 caractères, sur 4 cœurs occupés d'un Xeon à 2,6 GHz) :

  | | Temps | Mémoire | |
  |---|---|---|---|
  | Celui-ci | 2,4-2,7 s | 100 Mo | 0,3 s de compilation, au premier texte |
  | Le même, natif, sans SIMD | 3,2 s | 65 Mo | un panic arrêterait l'application |
  | Le même, natif, avec son C++ | 0,7 s | 66 Mo | exige AVX2 ou i8mm sans vérifier leur présence : les PC anciens et l'Apple M1 n'ont ni l'un ni l'autre |
  | Bergamot de Firefox, WebAssembly | 1,8 s | 300 Mo avec Node | 5 Mo, et exige ses 100 Ko de JavaScript |

  Une fois la machine libre, un message ordinaire prend 0,1 à 0,2 s, le double en passant par
  l'anglais. Ses traductions valent celles de Bergamot, ou mieux puisqu'il considère tout le
  vocabulaire. CTranslate2 et ONNX Runtime ont été écartés sans mesure : du C++ à compiler sur
  trois systèmes, pour des modèles plus gros.
- **Mémoire** : 100 Mo pour un sens, 230 Mo en passant par l'anglais, plus rien après une minute.
- **Mise en forme** : une phrase part entière, avec `[1]` à la place de ce qui ne doit pas
  changer. Si quelque chose se perd, les parties qui ont un style sont traduites à part, puis
  chaque groupe de mots : ce qui est gardé ressort toujours intact. Les textes masqués et les
  liens le sont toujours, pour qu'aucun mot n'en sorte ni n'y entre, et une phrase qui gagnerait
  une mention ou un lien reste comme elle a été écrite.
- **Licences** : créditées dans `crates/translate/NOTICE.md`.

### update

`turbocord.json` (version, url + taille + sha256 par cible, version minimale de l'hôte) et
`turbocord.json.minisig`, récupérés depuis
`github.com/<owner>/<repo>/releases/latest/download/`, jamais depuis l'API au débit limité.
Le même module sert à l'application et à ses extensions. Un dépôt peut contenir plusieurs
extensions : `owner/repo#name` lit `name.turbocord.json`. La clé publique d'une extension est
publiée sous le nom `turbocord.pub` ou `name.turbocord.pub`, et retenue définitivement à la
première installation. L'application se remplace elle-même par renommage, garde la version
précédente, et y revient si la nouvelle ne démarre pas.

### theme et ui

Un thème est un seul fichier TOML : couleur de la graine, variante, contraste, rôles à
remplacer au besoin en clair et en sombre, formes, polices. `theme` le lit et contient les
mesures de chaque densité ; `ui` en fait des composants Material 3.

### app : la fenêtre, et ce qui continue sans elle

- `shell` dessine les volets de core, chacun étant un `shell::pane::Pane` avec ses onglets,
  son en-tête, sa liste de messages et son champ de message. Un raccourci les déplace
  aussitôt (`Shell::catch_up`), avant que core ne l'annonce : ce qui est tapé ensuite est
  pour le volet qu'on vient d'atteindre. Ce qu'un volet laisse derrière lui (une réponse, des
  fichiers, une position de défilement) attend dans `chat::Desk` le prochain volet qui
  montrera la conversation. Ce qui concerne un message passe par
  `with_composer_of(channel)`, jamais par le volet actif.
- `calls` montre l'appel et n'y change rien : il continue sans fenêtre. L'appel d'une conversation est
  la page d'un salon vocal (`VoicePage`), au-dessus des messages, tant qu'il dure.
  `calls::IncomingCalls` passe devant tout le reste, boîtes de dialogue comprises, et ne prend jamais
  le clavier. Quelqu'un dans un appel
  est une `PersonView`, et chaque salon de la barre latérale est aussi une vue : `Change::Call`
  arrive plusieurs fois par seconde quand on parle, et seule la personne concernée est redessinée.
  Les autres comparent ce qu'elles montreraient à ce qu'elles montrent, et ne bougent pas. Avant
  de rejoindre un appel du Discord officiel sur un ordinateur qui a un proxy, `calls::join` dit que
  le son le contourne.
- `calls::show` a un `Show` par vidéo à l'écran, quel que soit le nombre d'endroits qui la montrent : il
  demande la taille du plus grand. Un endroit où une image attend d'être peinte depuis 1,5 s n'est pas vu
  (une autre page, une fenêtre cachée, plus haut dans la liste) : s'il n'y en a pas d'autre, la vidéo n'est
  plus reçue, et revient à la prochaine peinture. Chaque image est une nouvelle `RenderImage`, et la
  précédente est rendue aussitôt. Seul le `Screen` qui la montre est redessiné ; sans carte graphique, toute
  la fenêtre est repeinte à chaque fois, d'où 12 images par seconde au plus.
- `calls::stream` est la tuile d'un écran partagé, `calls::cinema` une vidéo dans toute la fenêtre,
  `calls::picker` le choix de ce que l'on partage, `calls::codec` la question avant de télécharger chez
  Cisco.
- `plugins::Bridge` est l'implémentation de `Hooks` donnée à core : il convertit les
  évènements en ceux de `plugin-host`, seulement quand une extension en marche les veut. Ce
  que demandent les extensions revient en un seul lot, de leur thread vers l'interface.
- Les requêtes des extensions ont leur propre client : HTTPS seulement, ni redirection ni
  proxy, aucune adresse non publique une fois le nom résolu, 1 Mo, 20 s.
- `popups::viewer` montre les images, `popups::album` choisit lesquelles : celles de la
  conversation en mémoire, puis ce que donne une recherche du serveur, une page à la fois et
  seulement quand on avance. La copie à la taille de la fenêtre est décodée, avec ses deux
  voisines ; l'original seulement quand on zoome, jamais au-delà du budget des images. Ce qu'on
  quitte est libéré aussitôt (`Media::forget`).
- `popups::reverse` n'envoie jamais d'image : il ouvre la page d'un service dans le navigateur,
  avec une adresse qui doit être publique (`net::is_reachable`). Pour une conversation privée,
  l'accord est demandé d'abord.
- `net::Fetcher` récupère les images et les fichiers des messages : en HTTPS, depuis des
  adresses publiques, sauf pour les serveurs ajoutés par l'utilisateur.
- `translate` détient les traductions, en mémoire seulement (300), et ce qui a été choisi pour
  chaque conversation. Rien n'est traduit sans un bouton, sauf dans les conversations où
  l'utilisateur l'a demandé, et alors seulement ce qui est à l'écran. Un texte à envoyer est
  remplacé dans le champ : il ne part qu'avec Entrée.
- `speech` détient le moteur, ses téléchargements et ce que disent les messages vocaux, en mémoire seulement (200).
  `notes` écoute l'appel tant qu'une note est en cours, l'écrit toutes les quelques secondes, et la termine avec lui.
- `background` garde core en marche quand la fenêtre est fermée, l'affichage étant rendu au
  système. L'icône et les notifications de Linux lui sont propres (D-Bus) ; ailleurs,
  `tray-icon` et GPUI s'en chargent. Un appel y continue : une notification le dit à chaque
  fermeture de la fenêtre, l'icône coupe le micro et raccroche, et un appel qui se termine sans nous
  est notifié aussi. Une personne qui appelle est une notification avec deux boutons, retirée quand
  cela ne sonne plus ; l'icône répond et refuse.
- `player` montre ce qui est en lecture sur cet ordinateur, quand son réglage est activé : par
  MPRIS sous Linux, par les sessions multimédias de Windows, pas du tout sous macOS, qui n'offre
  aucun moyen public de le savoir. Il n'écoute que des signaux, calcule lui-même où en est le
  morceau, et s'arrête avec la fenêtre. Les lecteurs sont aussi des inconnus : leurs textes sont
  coupés, leurs nombres vérifiés, et leurs pochettes sont des fichiers ou des adresses HTTPS
  publiques, jamais les serveurs de l'utilisateur.
- `voice` est ce qu'il faut à un appel autour de la fenêtre. La touche pour parler s'entend à la
  racine de la fenêtre, avant les raccourcis, et se relâche quand la fenêtre perd le clavier ou se
  ferme. Au moindre doute (`voice::talk`), le micro se ferme. Avec le réglage activé, et seulement
  sur la page des paramètres ou pendant un appel où l'on n'a pas coupé son propre micro,
  `voice::everywhere` demande au système l'état de cette seule touche : il n'y a pas de crochet
  (« hook »), et rien de ce qui est tapé n'est gardé ni journalisé. X11 ne répond que pour tout le
  clavier : le reste est jeté aussitôt. Sous Wayland, c'est le bureau qui s'en charge (portail
  GlobalShortcuts). `voice::awake` repousse la mise en veille automatique, pas l'extinction de
  l'écran, tant qu'il y a un appel.
- `updates` dort entre deux vérifications, espacées d'un jour environ. Sans clé dans
  `crates/update/keys/app.pub`, rien n'est demandé. Rien ne redémarre l'application pendant un appel.
- `dev` ne mesure et n'écoute que pour ce qui est à l'écran.

### server

axum et SQLite (WAL, un écrivain, trois lecteurs) dans un seul binaire ; le schéma est dans
`src/db/NNN.sql`, appliqué dans l'ordre au démarrage et jamais modifié ensuite.

- Les évènements sont publiés pendant que l'écrivain est retenu : chaque client voit les
  changements dans l'ordre où ils ont été faits, et READY est cohérent avec ce qui suit.
- Les permissions viennent d'un instantané en mémoire de chaque guilde, remplacé après chaque
  changement. Un salon caché répond comme un salon qui n'existe pas.
- Aucun minuteur : la fin des mises en sourdine, des archives et des évènements se calcule à
  la lecture. Les appels font exception : quelques attentes uniques (une réponse, une reprise),
  aucune qui se répète, et rien du tout sans appel.
- `voice` n'existe qu'en mémoire : un redémarrage met fin aux appels. Des appels privés
  (`voice::calls`), seul ce que dit leur message est enregistré, avec les participants à mesure
  qu'ils arrivent. Les places dans les salons
  (`voice::states`) changent pendant que l'écrivain est retenu, comme le reste, et sont jugées de
  nouveau chaque fois que leur guilde change. Un thread attend les paquets (`voice::relay`) et
  jamais une base de données : l'autre côté écrit les permissions dans sa table. Un second, endormi
  tant que personne n'envoie de vidéo, étale les images dans le temps (`voice::video`).
  `voice::streams` fait d'un écran partagé un appel à côté de celui de son salon. `voice::dave`
  décide du chiffrement sans réseau ni horloge. `voice::tunnel` est un autre chemin vers le relais,
  jamais d'autres règles. Les verrous se prennent dans l'ordre : l'écrivain,
  le hub, les appels, puis le relais, jamais à rebours.
- Toute action sur une guilde passe par `Tx::audit` ou `Tx::audit_change`, conservée 90 jours.
- Une action sensible appelle `Ctx::require_mfa`. Les tickets et les preuves sont signés, pas
  stockés.
- Il n'interroge jamais une adresse trouvée dans un message : pas d'aperçu des liens, et les
  embeds des webhooks perdent leurs images.
- L'annuaire ne liste que les guildes dont le propriétaire l'a demandé (fonctionnalité
  `DISCOVERABLE`) ; on les rejoint comme celles de Discord, avec
  `PUT /guilds/{id}/members/@me`.
- Un compte supprimé devient une ligne sans nom, pour que ses messages restent.

## Conventions

- Erreurs : `thiserror` dans les bibliothèques dont les appelants distinguent les cas,
  `anyhow` ailleurs.
- Les commentaires expliquent pourquoi, en anglais. Le texte destiné à l'utilisateur passe
  par les traductions.
- Mise en forme : `cargo fmt` (voir `rustfmt.toml`). `cargo clippy` ne doit rien signaler.
