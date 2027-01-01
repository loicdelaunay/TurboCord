# Voix, appels et vidéo

[English](../VOICE.md)

État : plan du 29 décembre 2026, corrigé après relecture et au fil de la construction. Les étapes 1 à 8 sont faites : salons vocaux, appels privés et de groupe, écrans partagés avec leur son, caméras, dans l'application et dans `turbocord-server`. Tout cela a été vu en marche entre des applications sous Linux, dans des écrans virtuels, avec des voix et des images inventées. **Personne ne l'a essayé sur Discord, sous Windows, sous macOS, ni avec une vraie caméra ou un vrai micro.** **(U)** marque ce qui n'est connu que par une documentation non officielle et par d'autres clients.

## Décisions

| Sujet | Décision | Raison |
|---|---|---|
| Protocole | Celui de Discord, natif, des deux côtés : gateway vocale v8, RTP sur UDP, sans WebRTC | Une seule implémentation, testée sur notre propre serveur |
| Chiffrement | DAVE v1 (de bout en bout) obligatoire ; seule exception, un salon de scène sur Discord, affiché comme « non chiffré » | Discord l'exige depuis mars 2026 |
| Bibliothèques DAVE | Client : `davey` au commit 7ef629c, copié dans [vendor/davey](../../vendor/davey/README.md) jusqu'à ce qu'une version suive la 0.2.1. Serveur : notre propre service de distribution sur `aws-lc-rs`, qui ne détient aucune clé du groupe | La 0.2.1 échoue à notre `cargo deny` avec 5 avis de sécurité ; ce commit passe |
| Relais | Le nôtre, dans `turbocord-server`, un port UDP, un thread bloquant | Un seul programme, aucun travail quand personne ne parle |
| Son | `opus`, `neteq`, `sonora` (écho), `nnnoiseless` (bruit), `earshot` (voix) | Mesuré ; seule libopus est en C |
| Appareils | `cpal` sous Windows et macOS. Sous Linux, le protocole de PulseAudio par nos soins (PipeWire le parle aussi), sinon ALSA, cherché à l'exécution | `cpal` nous lierait à ALSA, sans lequel l'application ne démarrerait pas ; il ne peut pas dire que le serveur nous a branchés sur le son de nos propres haut-parleurs, et il efface 1 Mio à chaque réveil |
| Vidéo | H.264 seulement au début : le codec du système là où il marche, sinon [OpenH264 de Cisco](#le-codec-de-cisco), téléchargé avec votre accord, sinon pas de vidéo, et la raison | Le choix par défaut de Discord, que les trois systèmes connaissent. Compiler un codec nous-mêmes nous laisserait ses droits de brevet à payer |
| Décodage | Un processus par vidéo, sans droits : [notre propre programme](#le-processus-qui-décode), lancé avec un argument | La vidéo d'un inconnu ne doit ni planter l'application ni en prendre le contrôle |
| Affichage | Une nouvelle `RenderImage` par image, une modification de GPUI seulement plus tard | Marche dès aujourd'hui sur les trois systèmes |
| Appels simultanés | Un seul pour toute l'application, plus les partages regardés | Un seul micro |

## Crates

```
model, rtp ──┬── client (voice) ──┐
             └── server (voice)   ├── core (call) ── app
                  audio, video ───┘
```

- **`model`** : opérations et évènements de la gateway décrits plus bas, messages de la gateway vocale (`voice` : JSON, et binaires pour DAVE), et `suppress`, `request_to_speak_timestamp`, `member` dans `VoiceState`.
- **`rtp`** (les deux côtés, ni réseau ni horloge, ne connaît pas `model`) : découverte, ping, RTP, RTCP, extensions, scellement, fenêtre anti-rejeu, SSRC.
- **`client::voice`** détient *une connexion* : WebSocket, UDP, DAVE, retransmission, rapports, reprise. Il transporte des trames encodées et ne connaît ni carte son ni codec. Un salon, un appel, un partage envoyé et un partage regardé sont du même type :

```rust
pub struct Target { server: Snowflake, channel: Snowflake, group: u64, stage: bool, access: Access }  // Target::guild, ::call, ::stream
pub struct Access { user: Snowflake, session: Secret, token: Secret, endpoint: String }                // pour une seule session
pub fn connect(rt: &Handle, endpoints: &Endpoints, target: Target, options: Options) -> (VoiceHandle, mpsc::Receiver<VoiceEvent>);
// Options : receiver: Arc<dyn Receive>, video: None | Watch | Camera | Screen, udp: bool, inspector
// VoiceHandle : sender(), publish(&[VideoFormat]), want(user, Want { sound, video, pixels }), ask_keyframe(user), poke(), measures(). L'abandonner raccroche.
// Sender (Clone, depuis tout thread, n'attend jamais) : speaking(flags), sound(timestamp, opus), video(layer, Picture { timestamp, keyframe, data })
pub trait Receive: Send + Sync { fn sound(&self, frame: SoundFrame); fn video(&self, frame: VideoFrame) {} }
pub enum VoiceEvent { Status(..), People(Vec<Person>), Speaking { user, flags }, Code(Option<String>), KeyframeWanted { layer }, Bitrate(u32), Wanted([bool; 2]), Closed(Reason) }
```

  Les trames ne voyagent pas avec les évènements, contrairement à la première version de ce plan : elles arrivent par centaines chaque seconde et mieux vaut les perdre que les recevoir en retard, alors qu'aucun évènement ne doit se perdre. `Receive` est appelé directement depuis le réseau.

  Deux tâches : l'une détient le WebSocket, l'autre tout le reste, pour qu'un WebSocket bloqué ne retienne jamais le son. Une troisième transporte les paquets tant qu'un tunnel est ouvert. Ce que fait `client::voice` quand quelque chose va mal :

  - Coupure : il reprend de lui-même, le son continuant pendant ce temps, et abandonne au bout de deux minutes (`Unreachable`), ou de 30 s s'il n'a jamais eu de session. Trois pings perdus de suite : il continue depuis un autre port UDP, et [par un tunnel](#là-où-ludp-est-bloqué) avec notre serveur ; toujours rien après 30 s : `SessionLost`. Un ping qui suit un doute est accompagné d'un rapport vide et scellé, pour notre serveur seulement : une personne dont le micro est coupé n'envoie rien d'autre qui dise où elle est.
  - Une clé qui n'arrive pas en 10 s, ou une personne illisible pendant une seconde, se voit sur cette personne (`Unreadable`). La connexion rejoint alors le groupe avec un nouveau KeyPackage, après une op 31 s'il s'agissait du son de quelqu'un : au plus une fois toutes les 10 s, puis 20, 40, jusqu'à 10 minutes, car n'importe qui peut envoyer du bruit.
  - Une op 4 sans clé utilisable, un mode de scellement inconnu, une adresse absurde : `Incompatible`. La version 0 : `Unencrypted`.
  - Toute personne qui peut nous lire figure dans `People`, même quand le serveur dit qu'elle est partie. Seules les personnes qu'il a annoncées un jour entrent dans le groupe.
  - Un serveur qui ne répond pas aux pings (U) est mesuré par ses heartbeats. `Measures` contient l'aller-retour, la gigue, les paquets et les octets, les pertes et les trames illisibles ; l'inspecteur montre les opérations et leur taille, jamais leur contenu.

- **`audio`** (nouveau) : appareils derrière un trait (réels, ou synthétiques pour les tests), nettoyage, Opus, un tampon de gigue par personne, volume de 0 à 400 %, limiteur. Un thread qui travaille, et un autre qui ne fait qu'ouvrir les appareils, car cela peut prendre une seconde ; tous deux disparaissent à la fin de l'appel. `Engine` reçoit des `Settings` (enregistrés) et des `Controls` (propres à l'appel), dit à un `Host` ce qu'il a encodé et ce qui arrive, et reçoit les autres par un `Playback`. C'est lui qui décide quand la parole commence et finit, et qui ajoute les trames de silence. Être sûr d'entendre une voix prend jusqu'à 100 ms : un son qui se détache part donc tout de suite, et s'arrête si ce n'est toujours pas une voix 200 ms plus tard.
- **`video`** (nouveau) : capture, H.264, conversion, processus qui décode. `moq-video` reste derrière nos propres types. Voir [Vidéo](#vidéo).
- **`core::call`** : rejoindre, se déplacer, sonner, couper le micro, se reconnecter. L'état montre qui est là, qui parle, depuis quand, et si l'appel est chiffré. Un appel continue fenêtre fermée, et aucune mise à jour ne doit redémarrer l'application pendant ce temps. Ce que la fenêtre lit et appelle est dans [ARCHITECTURE.md](ARCHITECTURE.md). Les règles suivies :

  - Seuls comptent les évènements qui nomment notre propre session de la gateway principale. Tant que le serveur n'a pas confirmé la place demandée, ce qu'il dit d'un autre salon concerne la précédente.
  - Une seule question à la fois pour chaque gateway principale : les réponses ne disent pas à quoi elles répondent. Changer d'avis avant la réponse attend celle-ci, 2 s au plus ; quitter n'attend jamais.
  - Couper le micro n'est pas annoncé pendant que la gateway principale est coupée, mais le micro se ferme aussitôt. Notre serveur prend une opération 4 qui ne change rien pour la demande d'une nouvelle connexion.
  - Une réponse est attendue 10 s (un salon plein n'en donne aucune), un déplacement 5 s après un 4014, un autre serveur 60 s après un endpoint nul. Cinq minutes sans connexion mettent fin à l'appel.
  - Une nouvelle session de la gateway principale redemande la place, et le son continue pendant ce temps s'il le peut. Une session vocale perdue est redemandée, trois fois de suite au plus. Après un token refusé (4004), ce que la gateway a déjà envoyé est d'abord attendu, 0,5 s au plus : un déplacement a pu croiser notre question, et redemander aussitôt rendrait inutile le token en route.
  - Une personne à qui le serveur coupe le micro le garde fermé jusqu'à ce que le serveur dise le contraire, même pendant qu'il est absent.
  - Aller sur une autre instance démarre un autre moteur de son : les numéros des personnes se mélangeraient.
  - Un appel privé se lance comme on rejoint un salon ; les autres ne sont appelés qu'une fois que nous y sommes et que le serveur dit qu'il y a un appel. Rejoindre un appel en cours n'appelle personne, y revenir après une coupure non plus.
  - Ce qui sonne vient de toutes les instances à la fois, et s'arrête aussitôt ici quand on refuse, quoi que dise le serveur. Cela s'arrête aussi pendant que son serveur est absent, et après 60 s quoi qu'il arrive. Un appel qui ne doit pas s'entendre (*Ne pas déranger*, notifications coupées, conversation ou serveur en sourdine) est quand même montré dans la fenêtre ; une personne bloquée n'est pas montrée du tout.
  - Sans appel en cours, sonner n'ouvre que les haut-parleurs.
- **`app`** dessine et demande. Les extensions ne reçoivent ni son, ni image, ni clé.
- **`server::voice`** : `states` (qui est où, dans le hub), `socket` (WebSocket vocal), `dave` et `mls` (service de chiffrement), `relay`, `tunnel`. Il ne décode ni ne mélange jamais. Tout le monde a la vidéo et la détection de la voix dans les nouvelles guildes (`DEFAULT_EVERYONE`), et dans celles qui existaient (`005.sql`).

## Entre le client et le serveur

**Gateway principale**, du client au serveur : 4 `{guild_id?, channel_id?, self_mute, self_deaf, self_video}` ; 13 `{channel_id}` (U) ; partages : 18 créer, 19 arrêter, 20 regarder, 21 le serveur ne répond pas, 22 mettre en pause (U).
Du serveur au client : `VOICE_STATE_UPDATE` ; `VOICE_SERVER_UPDATE {token, guild_id | channel_id, endpoint}` (`endpoint: null` : partir et attendre le suivant) ; `CALL_CREATE`, `CALL_UPDATE`, `CALL_DELETE`, `STREAM_CREATE`, `STREAM_SERVER_UPDATE`, `STREAM_UPDATE`, `STREAM_DELETE` (U).
Un partage se nomme `guild:G:C:U` ou `call:C:U` (U). Le bit de capacité 12 annonce les appels déjà en cours (U).
Notre serveur répond à l'opération 4 par les deux évènements, dans cet ordre. Le même état envoyé deux fois, ou tout état avant que la connexion vocale soit faite ou une fois qu'elle est perdue, demande une autre connexion. Ce qui est refusé (pas de permission, salon plein, conversation où un message serait refusé) ne reçoit pas de réponse. Une seule place par compte : un autre appareil la prend. Une personne qui va dans une autre guilde est d'abord annoncée comme quittant la première, avec la session de l'appareil qui a pris la place.
**Un appel privé** (U) n'a pas de guilde : `VOICE_SERVER_UPDATE` et le `server_id` vocal nomment le salon. Avec notre serveur, il commence avec la première personne qui le rejoint : un message de type 3 est écrit, avec `call {participants, ended_timestamp}`, puis `CALL_CREATE {channel_id, message_id, ringing, voice_states}` part aux personnes de la conversation et à personne d'autre. `CALL_UPDATE` dit qui est appelé ; `VOICE_STATE_UPDATE` sans guilde dit qui est là, et sans salon qui est parti. La dernière personne qui part y met fin : le message est complété (`MESSAGE_UPDATE`), puis vient `CALL_DELETE`. Rejoindre, sur n'importe quel appareil, arrête la sonnerie sur tous. Fermer la conversation, quitter le groupe ou bloquer l'autre personne fait quitter l'appel. Une personne ajoutée à un groupe apprend qu'il y a un appel, sans être appelée. Qui se connecte avec le bit de capacité 12 reçoit les `CALL_CREATE` des appels en cours juste après `READY`, sonnerie comprise ; les autres les demandent (13).
**REST** (U) : `GET /channels/{id}/call` répond `{ringable}`, demandé avant d'appeler, puisque l'opération 4 est refusée en silence ; `POST …/call/ring {recipients}`, tous les autres quand c'est `null`, seulement depuis l'appel ; `…/stop-ringing {recipients}`, soi-même quand c'est `null`, d'autres seulement depuis l'appel. Notre serveur ne sonne que chez les amis, chez ceux qui ont écrit au moins une fois dans la conversation, et dans les groupes : n'importe qui d'un serveur commun peut écrire à quelqu'un, pas faire sonner chez lui. Il sonne pendant `voice.ring_seconds` (30), ne dit à personne qu'on a bloqué celui qui appelle, et accepte 6 nouveaux appels par minute, 15 sonneries en cinq minutes, et 4 en deux minutes pour la même personne. Officiel : `PATCH /guilds/{id}/members/{id} {mute, deaf, channel_id}`.

**WebSocket vocal** : `wss://{endpoint}?v=8`. Le nôtre est `host/voice`, sur le port HTTPS.

| Sens | Opérations JSON |
|---|---|
| Client → serveur | 0 identification `{server_id, user_id, session_id, token, max_dave_protocol_version: 1}`, plus `channel_id`, `video`, `streams` (U), que notre serveur n'exige jamais (sans `video: true` il n'envoie aucune vidéo, dont n'importe qui pourrait sinon remplir la ligne des autres, et il ne donne de numéros qu'aux `streams` proposés) ; 1 choix `{protocol: "udp", data: {address, port, mode}}`, plus `codecs` (U), H.264 étant la seule vidéo que transmet notre serveur ; 3 heartbeat `{t, seq_ack}` ; 5 parole `{speaking, delay, ssrc}` ; 7 reprise `{server_id, session_id, token, seq_ack}` ; 12 vidéo (U) ; 15 souhaits `{any, "<ssrc>": 0–100}` ; 23 et 31 `{transition_id}` |
| Serveur → client | 8 `{v, heartbeat_interval}` ; 2 `{ssrc, ip, port, modes, streams}` ; 4 `{mode, secret_key, dave_protocol_version, …}` ; 5 ; 6 `{t}` ; 9 ; 11 `{user_ids}` ; 12, 14, 15 (U) ; 13 `{user_id}` ; 21 `{transition_id, protocol_version}` ; 22 `{transition_id}` ; 24 `{protocol_version, epoch}` |

**Les messages DAVE** sont binaires. Serveur : `u16 séquence, u8 op, contenu` ; client : `u8 op, contenu`.
25 expéditeur externe ; 26 KeyPackage nu ; 27 `u8` 0 ajouter ou 1 révoquer, puis un vecteur ; 28 commit, puis welcome s'il y en a un ; 29 `u16 transition`, commit ; 30 `u16 transition`, welcome.

- Après l'op 1, le serveur envoie 4, 11 et 25, dans cet ordre, puis les dernières op 5 et 12 des autres. Il n'envoie ni son ni image à qui n'a pas encore de clé.
- Le premier commit qui nomme exactement les propositions ouvertes gagne. L'op 22 part quand tous ont répondu 23 ou 31, ou au bout de 2 s.
- **Une seule transition à la fois** : les arrivées et les départs attendent l'op 22 en cours, puis partent ensemble. Une transition déjà annoncée n'est jamais abandonnée.
- Une révocation ne va qu'à ceux qui ont reçu la proposition.
- **Un commit refusé** : op 31 avant l'op 23. S'il vient de moins de la moitié des autres : seule la personne qui le signale est retirée puis ajoutée de nouveau. De la moitié ou plus, ou sans commit valable en 5 s : un nouveau groupe pour tous (24, epoch 1), proposé quand tous ont envoyé un KeyPackage, ou au bout de 2 s. Son auteur, ou les personnes à qui un commit était demandé et qui n'en ont pas donné, sont alors les dernières dont les commits sont pris, sans être expulsées. Entre trois personnes, une seule est exactement la moitié des autres : la dernière en faute n'est pas crue à elle seule. Une op 31 après l'op 23 veut seulement dire « je ne peux pas déchiffrer » et n'accuse personne. Quand quelques personnes seulement refusent, un autre auteur est préféré une fois. Chacun a droit à 6 refus par minute ; les suivants ne comptent que comme une réponse.
- **Les KeyPackages sont comptés** : un est dû en arrivant, après une op 24 et après une op 31. Un ancien peut être encore en route quand on en demande un autre : seul le dernier sert, ou ce qu'il y a au bout de 2 s.
- **Un KeyPackage que les membres ne pourraient pas ajouter est refusé** : une clé qui n'est pas un point de la courbe ou que quelqu'un d'autre a déjà, des capacités tronquées ou sans les nôtres. Un seul dans une proposition empêcherait tout le monde de faire un commit. La clé de la personne qui a créé le groupe n'est connue que de ses membres : en envoyer une copie coûte une attente de 5 s.
- Ce que quelqu'un dit de son son et de sa vidéo (5, 12) est transmis 60 fois d'affilée, puis deux fois par seconde. Le reste est jeté : il remplirait ce qui est gardé pour les autres, qui devraient entrer de nouveau.
- S'il ne reste qu'une personne : 24 avec epoch 1, puis 21 avec la transition 0.
- Le groupe MLS est le salon ; pour un partage, `rtc_server_id - 1` (U).
- Un token attend 60 s, une connexion interrompue 30 s, pendant lesquelles le son continue. Une personne affichée dans un salon sans y être connectée le quitte au bout de 60 s.
- Reprenez en dessous de 4000 et sur 4015 ; redemandez à la gateway principale sur 4006 et 4009 ; attendez un déplacement sur 4014 ; arrêtez sur 4004 (après les trois essais ci-dessus), 4011, 4012, 4016, 4017, 4020, 4021 et 4022. Tout autre code : reprenez. Une coupure entre l'op 1 et l'op 4 perd la session, car aucune des deux n'est dite deux fois.
- Notre serveur dit ce qui fait partir quelqu'un (une permission, un salon ou une guilde de moins) avant de dire que cette personne est partie.
- Un serveur qui ferme avec un code lit d'abord jusqu'au bout : s'il part en laissant quelque chose de non lu, le système jette le code et le client reprend.

**UDP**, 443 par défaut (`voice.port`, `voice.address`) :
`en-tête RTP + CSRC + préambule d'extension de 4 octets (en clair) | extensions + trame DAVE (scellées) | étiquette 16 | compteur u32`

- Modes `aead_aes256_gcm_rtpsize` (préféré) et `aead_xchacha20_poly1305_rtpsize` ; nonce = compteur, puis des zéros. D'un paquet RTCP, 8 octets restent en clair.
- Les deux sens partagent `secret_key` : notre serveur compte à partir de 2³¹ et les clients en dessous, pour qu'un nonce ne serve jamais deux fois. La session est renouvelée avant la fin de l'une ou l'autre moitié. Entre nous, un compteur de la mauvaise moitié ou déjà vu est refusé. La façon de compter de Discord est inconnue : là, le client accepte tout compteur et laisse les répétitions aux numéros de séquence RTP.
- Découverte de 74 octets, ping de 8 (U) ; huit octets qui ne nous disent rien reviennent tels quels. Opus 48 kHz stéréo, type 120, 20 ms ; cinq trames `F8 FF FE` avant un silence.
- Vidéo (U) : SSRC propre et SSRC de retransmission pour chaque qualité, NACK, PLI, rapports de réception, retour sur le transport toutes les 100 ms. Voir [Comment voyagent les images](#comment-voyagent-les-images).

**À nous seulement**, utilisé quand l'op 2 l'annonce dans `turbocord: {proof, tunnel_token}`, jamais envoyé à Discord :

- `any_video` dans l'op 15 : la même chose que `any`, pour les seules vidéos. Nous envoyons 0 : sinon, une caméra qui s'allume serait envoyée à tout le monde jusqu'à la réponse de chacun ;
- une preuve de 16 octets, différente pour chaque adresse, à la fin du champ d'adresse de la réponse de découverte répétée dans l'op 1 sous le nom `data.proof` (en hexadécimal). Seulement pour une question qui la demande, avec un 1 à la place de la preuve : certains clients retirent les zéros à la fin de l'adresse au lieu de s'arrêter au premier ;
- un tunnel, ci-dessous.

### Là où l'UDP est bloqué

Un WebSocket sur `{endpoint}/tunnel`, sur le port HTTPS, transporte les mêmes datagrammes, scellés de la même façon, découverte comprise, un par message binaire. Son premier message est le texte de `tunnel_token`, qui n'ouvre que le tunnel de cette session. Il y en a un par session : un nouveau ferme l'ancien. Pour le relais, ce n'est qu'une autre adresse : il applique les mêmes règles à chaque paquet, et n'y répond aux pings qu'une fois que les paquets y vont. La découverte y répond `0.0.0.0` et le port 0 : une op 1 avec le port 0 désigne le tunnel.

- **Quand.** En rejoignant : après trois questions sans réponse, 1,4 s, l'UDP étant toujours interrogé ; le premier chemin qui répond est pris, et rien au bout de 15 s donne `NoRoute`. Pendant un appel : notre serveur est interrogé toutes les 2 s au lieu de 5, et trois réponses manquantes ouvrent un tunnel, donc au bout de 5 s au plus. Le serveur envoie là d'où vient le dernier paquet scellé : aucun message ne dit que le chemin a changé, et l'appel, ses clés et ses compteurs restent les mêmes.
- **Revenir à l'UDP : oui.** Un tunnel livre dans l'ordre : un paquet perdu retarde tous les suivants ; et un ordinateur portable va du bureau à la maison. Depuis le tunnel, l'UDP est interrogé au bout de 30 s, puis deux fois plus rarement à chaque fois, jusqu'à 5 minutes, et aussitôt quand le réseau change ou que l'ordinateur se réveille. Il faut cinq réponses de suite ; le tunnel reste jusqu'à ce que quelque chose revienne par l'UDP. Un UDP qui ne tient pas est redemandé de plus en plus tard, pour que le son n'aille pas de l'un à l'autre.
- **Le son en retard est abandonné, pas mis en attente.** Ce qui attend plus de 0,2 s quitte la file, le plus ancien d'abord (`rtp::tunnel`). Cela ne suffit pas : le système, et un proxy en chemin, prendraient des secondes de son impossibles à reprendre. Chaque côté envoie donc un ping du WebSocket toutes les 0,1 s de son ; quand l'un d'eux met 0,25 s de plus que d'habitude à revenir, plus rien ne part tant qu'ils ne sont pas tous revenus, puis ce qui est encore frais part.
- **La vidéo** y passe aussi, à 1,5 Mb/s au plus dans chaque sens, sans compter le son : assez pour un écran lisible. Elle n'est pas refusée, car ceux qui n'ont que ce chemin ne verraient rien du tout ; elle est plus légère parce que chaque paquet traverse TLS et tout ce qui se trouve en chemin, et parce qu'un paquet en retard retarde le son qui le suit.
- **Limites.** Le son et la vidéo sont comptés par le relais comme en UDP. Un tunnel accepte 1000 messages par seconde et se ferme au-delà, de 2048 octets chacun ; il se ferme après 30 s de silence, et avec l'appel. En ouvrir un compte parmi les connexions de son adresse.
- **Discord n'en a pas** : `NoRoute` y dit que le réseau bloque la voix.
- **Avec un proxy dans le système**, que l'UDP contournerait, seul le tunnel sert, dès le début. Sur Discord, `Endpoints::is_behind_proxy` dit que le son n'y passera pas : annoncé avant de rejoindre, jusqu'à ce que l'utilisateur l'accepte une fois.

## Vidéo

Fait dans `turbocord_video`, `client::voice`, `server::voice` et `core::shows`, et dessiné par `crates/app/src/calls`. **Les tableaux ci-dessous disent ce qui a été essayé, et ce qui n'a été que compilé.**

**Un seul chemin pour toutes les images.** `Recording` (capture et encode) → `Sender::video` → le serveur → `Receive::video` → `Watching` (décode) → `VideoFeed`, que dessine une vue. Les types passent de l'un à l'autre champ par champ ; `crates/core/tests/video.rs` les tient ensemble avec un écran et un codec inventés, et `crates/core/tests/calls/shows.rs` avec des appels entiers.

- **Les images** sont en H.264, aucune ne renvoyant à une suivante, au profil « constrained baseline » avec le codec de Cisco, jusqu'à « High » avec ceux des systèmes, en unités séparées par des codes de départ, avec les paramètres dans chaque image entière, 1 Mio au plus. Le temps se compte en 1/90000 de seconde.
- **Les pertes regardent la connexion.** Elle redemande ce qui manque, puis une image entière, et ne donne rien après un trou tant qu'elle n'est pas venue. Un décodeur ne voit donc que des images dans l'ordre. Il demande lui-même une image entière quand il commence, ou quand ce qu'on lui a donné est abîmé (`ask_keyframe`) ; la connexion répète la demande jusqu'à ce qu'il en vienne une.
- **Ce qui ne se voit pas n'est pas reçu.** Une vue tient un `VideoFeed` avec la taille à laquelle elle dessine ; sans lui, le souhait (op 15) vaut 0, aucun paquet n'arrive, et le décodeur est abandonné. Quand personne ne regarde ses qualités (`VoiceEvent::Wanted`), celui qui envoie garde son écran ou sa caméra ouverts, n'encode rien et n'envoie rien.
- **Deux qualités** pour une caméra, une pour un écran. La petite est deux fois moins large et moins haute, pour un cinquième du débit. Le serveur passe à chacun celle qu'il a demandée, et change sur une image entière.
- **Débit.** `VoiceEvent::Bitrate` dit ce que porte le réseau ; `core` le ramène aux limites ci-dessous et le donne à `Controls::bitrate`. L'encodeur obéit aussitôt. Quand cela ne suffit pas, un écran donne moins d'images (le texte reste net), une caméra de plus petites.
- **Un partage** (voir [plus bas](#les-partages)) est une connexion à part (`Target::stream`), à côté de celle du salon, qui doit rester. Sa perte ne met pas fin à l'appel. Le son d'un écran relève d'`audio`, comme seconde source à côté du micro, et part sur la connexion du partage avec le drapeau 2 de l'op 5.
- Un op 12, même vide, précède tout envoi et toute réception de vidéo (U) : sinon Discord ferme la connexion.

**Limites** (`Instance::video_limits`), toujours appliquées par le client, et comptées aussi par notre serveur :

| | Écran | Caméra |
|---|---|---|
| Notre serveur | Ce que décide son propriétaire, dit dans `READY` par `video_limits {width, height, framerate, bitrate}` ; sans cela 1920×1080, 30 par seconde, 4 Mb/s | Pareil, au plus 1280×720, 30 par seconde, 2,5 Mb/s |
| Discord officiel | Ce qui a été payé, voir plus bas : de 1280×720, 30 par seconde, 2,5 Mb/s, à 2560×1440, 60 par seconde, 12 Mb/s | 1280×720, 30 par seconde, 2,5 Mb/s |

Pour Discord, la taille est celle que son aide donne à tout le monde (« [all users can stream up to 720p/30fps](https://support.discord.com/hc/en-us/articles/360040816151-Go-Live-and-Screen-Share) »), et ce que sa documentation pour développeurs appelle la pleine qualité d'une caméra. Nous n'y avons trouvé aucun débit : ceux d'ici sont notre choix, suffisants pour chaque taille. Au-delà, c'est ce que Discord vend, et cela ne vient qu'avec ce qui a été payé pour le compte (`premium_type`) ou pour le serveur de l'appel (`premium_tier`), le meilleur des deux :

| | Écran |
|---|---|
| Rien, ou Nitro Basic | 720p, 30 par seconde |
| Serveur de niveau 1 | 720p, 60 par seconde |
| Serveur de niveau 2 ou 3, Nitro Classic | 1080p, 60 par seconde |
| Nitro | 1440p, 60 par seconde |

Seule la première ligne vient de l'aide de Discord. Les boosts sont tels que les citent des membres de son forum, et Nitro parle de « HD video streaming » sans nombre : 1440p est une estimation prudente. La permission est `STREAM`, pour les écrans comme pour les caméras ; les appels privés n'en ont pas.

### Les partages

Un écran partagé est un appel à côté de celui du salon : ses propres numéros, son propre groupe de chiffrement, et son auteur seul à y être entendu et vu. `server::voice::streams` les crée, de la même façon dans une guilde et dans un appel privé : `may_share` est le seul endroit qui les distingue, et tout le monde peut partager dans un appel privé.

- **Qui peut.** Pour partager, il faut être dans le salon, depuis cette même connexion à la passerelle principale, avec la permission `STREAM`. Pour regarder, il faut être dans le salon. Les deux sont revus chaque fois qu'une place, un rôle ou un salon change : qui quitte le salon quitte ses partages, et un partage prend fin quand son auteur part, change de salon ou perd la permission.
- **Les réponses.** Les opérations 18 et 20 donnent `STREAM_CREATE` puis `STREAM_SERVER_UPDATE`, ou `STREAM_DELETE` avec une raison : `invalid_channel`, `unauthorized`, `stream_ended`, `stream_full`. Demandées deux fois, elles donnent une autre entrée au même partage. `STREAM_UPDATE` dit à l'auteur et aux spectateurs qui regarde et s'il est en pause. `self_stream`, dans les états vocaux, le dit aux autres.
- **Le silence.** Un partage auquel personne ne se connecte en 60 s, ou dont la connexion ne revient pas en 90 s, prend fin. Quelqu'un à qui un modérateur a coupé le micro n'est pas entendu non plus par le son de son écran.
- `rtc_channel_id` est notre groupe de chiffrement, un de moins que `rtc_server_id` (U) : les deux façons de le trouver s'accordent.

### Comment voyagent les images

**Couper et recoller** (`rtp::h264`). RFC 6184, mode 1 : les petites unités partent ensemble, les grandes en morceaux de 1120 octets, pour qu'un datagramme reste sous 1200. Une image est d'abord chiffrée, entière. DAVE laisse en clair les paramètres et les premiers octets de chaque tranche, ce qu'il faut pour couper, recoller et trouver une image entière. La bibliothèque de chiffrement n'a pas la place pour une image de plus d'une quinzaine de tranches, qui n'est alors pas envoyée : les encodeurs doivent en faire peu.

**Les pertes se réparent de chaque côté du relais**, et non d'un bout à l'autre. Ce qui manque est redemandé 10 ms après que cela se voit, jusqu'à 40 là où les paquets se dépassent souvent, puis tous les un aller-retour et demi. Le relais demande à l'auteur une fois pour tout le monde, garde les 1024 derniers paquets de chaque qualité, et les renvoie, sur le SSRC des réparations, à qui les demande. Le client renonce après 0,45 s et demande une image entière. Le dernier paquet d'une image part deux fois quand rien ne suit dans les 0,1 s : sur un écran immobile, personne ne saurait qu'il s'est perdu.

**Les images entières** coûtent dix fois les autres. Une seule est demandée par seconde pour chaque qualité, qui que ce soit qui demande, par le relais comme par le client. Qui arrive moins d'une demi-seconde après la dernière la reçoit de la mémoire du relais.

**Les numéros sont réécrits pour chaque spectateur.** Ce qui n'a volontairement pas été envoyé, une autre qualité ou une vidéo que l'on ne regarde pas, n'est pas pris pour une perte.

**Débit** (`rtp::Estimator`, le même chez le client et sur le serveur). Chaque côté dit toutes les 0,1 s quand chaque paquet est arrivé. Le délai le plus court de chaque rapport est comparé à l'habituel : une file d'attente retarde tous les paquets, un thread en retard ou un réseau en désordre seulement quelques-uns. Au-delà de 50 ms de plus, ou de 10 % de pertes, le débit baisse aussitôt ; il remonte d'un tiers par seconde, de 6 % près du débit qui était de trop. Un écran immobile ne prouve rien, et ne change rien. Les paquets partent à 2,5 fois ce débit au plus, pour qu'une image entière ne remplisse pas les files où passe le son.

**Le relais s'adapte à chaque spectateur :**

- une caméra a deux qualités. La meilleure va à qui demande plus de 50, la dessine plus grande que la petite, et a la ligne pour cela. Quand il a fallu se contenter de la petite, la meilleure est réessayée après 10 s, puis deux fois plus rarement à chaque fois ;
- un écran n'en a qu'une. Son auteur apprend (REMB) combien il vaut la peine d'envoyer : ce que supporte le spectateur le plus lent, mais jamais moins de la moitié de ce que supporte le plus rapide. Un spectateur plus lent encore voit des images sauter jusqu'à la prochaine entière, qui n'est pas demandée pour lui plus d'une fois toutes les 3 s ;
- chaque spectateur a une file d'une seconde au plus. Au-delà, elle est jetée tout entière, et il repart de la prochaine image entière ;
- toutes les vidéos réunies peuvent prendre neuf dixièmes de `total_mbps`, partagés entre ceux qui regardent. Qui a besoin de moins laisse le reste aux autres. Un nouveau spectateur d'un écran est refusé quand il ne resterait pas 0,6 Mb/s à chacun ; les caméras sont seulement vues moins bien.

**Le son d'abord.** Il n'attend jamais dans les files des vidéos, et le dernier dixième de `total_mbps` leur est refusé. Un second thread, `voice-video`, étale les paquets et répète les demandes. Il dort tant que personne n'envoie de vidéo.

**Supposé pour Discord (U), jamais essayé là-bas :** les numéros des extensions d'en-tête ; un délai de lecture vide sur chaque paquet ; H.264 avec les types 103 et 104 ; `content_type` 1 pour un écran ; que ses serveurs réécrivent les numéros comme les nôtres. Le débit annoncé à la manière des navigateurs (REMB) est suivi quand il vient.

### Le codec de Cisco

Cisco paie les droits de brevet de H.264 pour le fichier qu'il compile lui-même, à quatre conditions : chaque utilisateur le télécharge chez Cisco, peut l'activer et le désactiver, lit à cet endroit « OpenH264 Video Codec provided by Cisco Systems, Inc. », et y trouve toute sa licence. D'où :

- **Demandé d'abord, jamais de lui-même** : seulement quand une vidéo ne peut être ni montrée ni envoyée faute de codec, ou depuis les paramètres. La question nomme Cisco, l'hôte et la taille (0,5 à 0,6 Mo), et montre cette phrase. Refuser ne change rien d'autre : le volet dit pourquoi il n'y a pas d'image.
- **Être sur le disque, c'est être activé.** L'interrupteur des paramètres télécharge ou supprime le fichier, dans `codecs/` du dossier de données. Il ne fait jamais partie de nos paquets.
- **D'où il vient** : `https://ciscobinary.openh264.org`, aucun autre hôte. Cela en fait un de plus dans la règle 6 d'[ARCHITECTURE.md](ARCHITECTURE.md).
- **Quel fichier** : la version 2.7.0, un fichier pour chaque sorte d'ordinateur pour laquelle nous publions. Les SHA-256 de l'archive et de son contenu sont dans le code source (`crates/video/src/openh264.rs`) ; le contenu est vérifié de nouveau avant chaque utilisation. Une nouvelle version de Cisco attend une des nôtres : si une faille y est trouvée, il faut en publier une aussitôt.
- Essayé ici : les quatre archives ont été téléchargées et ont bien ces empreintes, celles du contenu étant les mêmes que dans le crate `openh264-sys2`. Celle de Linux a été téléchargée par l'application elle-même, après sa question, et le partage qui l'attendait a démarré aussitôt ; puis supprimée depuis les paramètres, et la question est revenue.

Ce qui reste des brevets de H.264 permet-il d'utiliser les codecs des systèmes depuis un programme libre ? Aucun juriste ne l'a regardé. C'est ce que font les navigateurs.

### Le processus qui décode

**Notre propre programme avec un argument** (`--turbocord-decode-video`), comme pour compiler les extensions, et non un second. Une mise à jour renomme un seul fichier, une AppImage et un bundle macOS n'en contiennent qu'un, et deux programmes de versions différentes ne peuvent jamais se rencontrer : la version accompagne l'argument. Sous Linux, c'est `/proc/self/exe` qui est lancé, le fichier même qui tourne, y compris si un paquet l'a remplacé. En échange, chaque processus charge un gros programme, dont les pages sont partagées. À partir d'un exemple de 6 Mo, un décodeur prend 19 Mo pour lui seul en 720p et 37 Mo en 1080p ; à partir de l'application elle-même, 20 Mo en 720p.

Un processus par vidéo, pour qu'une vidéo hostile ne puisse ni arrêter ni lire les autres. Il reçoit deux tubes, ouvre son codec, **renonce à ses droits, et seulement ensuite lit le premier octet d'un inconnu**. S'il ne peut pas renoncer à un droit, il s'arrête : pas de vidéo plutôt qu'un décodeur sans protection. Il est relancé s'il meurt, trois fois par minute au plus, puis le volet dit que la vidéo ne peut pas être décodée. Il est arrêté quand une image prend plus de 5 s. L'application vérifie la taille de chaque image qui revient, et rien d'autre. Il s'arrête avec son volet, ou dès que celui-ci est caché.

**Il s'essaie d'abord.** Avant de renoncer à ses droits, il décode une petite image que contient ce programme, pour que le codec charge tout ce qu'il lui faut ; après, une autre, plus grande. Alors seulement il se dit prêt. Le codec d'un système qui ne marcherait pas sans ces droits n'est donc jamais choisi : c'est celui de Cisco qui l'est. Les paramètres du flux sont lus avant qu'aucun codec ne les voie : une taille au-delà de 3840 × 2160, ou plus de 8 bits, est refusée.

**Ce qui revient** passe par un tube, en trois plans (moins de la moitié des octets de ce qui est dessiné), déjà à la taille montrée, et seulement quand quelque chose a changé. L'application en fait ce que dessine GPUI. Une mémoire partagée économiserait une copie, et laisserait un décodeur changer une image pendant qu'elle est lue.

| Système | Ce qu'il peut encore faire |
|---|---|
| Linux | Lire son premier tube, écrire dans le second, prendre de la mémoire jusqu'à 768 Mo, jamais exécutable. Tout le reste y met fin : seccomp a la liste d'une vingtaine d'appels, dont aucun n'ouvre quoi que ce soit, si bien que Landlock n'interdirait rien de plus. Avec le codec de la carte graphique (VA-API), également les appels aux appareils qu'il a déjà ouverts, une erreur au lieu de sa fin, et deux fois cette mémoire, sans compter celle qu'il partage avec le pilote |
| Windows | Dans un AppContainer sans aucune capacité : ni nos fichiers ni le réseau, sauf ce programme et la bibliothèque de Cisco, qui lui sont ouverts nommément (une ligne ajoutée aux droits de ces deux fichiers ; Windows garde aussi un dossier au nom du conteneur dans le profil de l'utilisateur). Dans un job d'un seul processus et de 768 Mo ; aucune mémoire exécutable. Là où le conteneur ne peut pas être créé, il s'abaisse lui-même : aucun privilège, l'intégrité la plus basse, le même job. Il n'écrit alors nulle part et ne lance rien, mais **peut encore lire et utiliser le réseau** |
| macOS | `sandbox_init` où rien n'est permis que calculer. Avec VideoToolbox, également ses services (`com.apple.coremedia.videodecoder`). La fonction est annoncée comme dépassée, et les navigateurs s'en servent encore. **Sa mémoire n'est pas limitée** |

Vu en marche : Linux avec OpenH264, où un test demande au processus de lire un fichier, d'en écrire un, de se connecter et de lancer un programme, le tout refusé. **Windows et macOS sont seulement compilés** ; le même test est là pour que la CI l'y fasse tourner, et dit ce qui reste. VA-API n'a jamais tourné : cette machine n'a pas de carte graphique. L'encodage reste dans l'application : il ne lit que nos propres images.

### Capturer et encoder

| | Comment | Essayé |
|---|---|---|
| X11 | Notre propre code : le serveur dit quand quelque chose a été dessiné (Damage), et l'image n'est lue qu'alors, par une mémoire partagée avec lui. Les fenêtres sont lues même derrière d'autres (Composite), et reconnues à leur numéro et à leur programme : une fois un programme parti, le serveur donne ses numéros à un autre | Dans un écran virtuel : déplacée, cachée, redimensionnée, réduite, fermée |
| Wayland | Le portail du bureau, qui demande à l'utilisateur, puis PipeWire, cherché à ce moment-là seulement. Les images viennent par une mémoire partagée, non de la carte graphique | Face à un portail écrit pour les tests et à un vrai PipeWire 1.0 ; aucun bureau |
| Windows | Graphics Capture (Windows 10 2004), par `moq-video`. Sans Media Foundation (éditions N), rien | Compilé seulement |
| macOS | ScreenCaptureKit à partir de macOS 13, les caméras à partir de 14, par `moq-video`. Les plus anciens ne font que regarder | Compilé seulement |
| Caméras | V4L2, AVFoundation, Media Foundation, par `moq-video` | Jamais : pas de caméra ici |

- **Encodeurs** : VideoToolbox, Media Foundation, NVENC ou VA-API si l'un d'eux encode une image grise, sinon celui de Cisco. Seul celui de Cisco a tourné. Pas d'image entière, sauf si on en demande une ou si une page est remplacée.
- **Pour un écran, le mode d'OpenH264 fait pour cela** : sur une page qui défile à 1 Mb/s, 37 dB au lieu de 28, pour deux fois plus de travail. Sur un film, les deux se valent.
- **Moins d'images, ou de plus petites**, en dessous de 0,045 bit par point : le 1080p quitte les 30 par seconde sous 2,8 Mb/s, sans descendre sous 5. Une caméra passe aux trois quarts, à la moitié, puis aux trois huitièmes, après une seconde de trop peu ; elle revient après cinq secondes de suffisamment.
- **Ce qui ne bouge pas** est encodé de nouveau quatre fois par seconde pendant une seconde et demie, pour devenir net, puis une fois par seconde, pour que celui qui a perdu le dernier paquet l'apprenne. Cela prend 1,3 % d'un processeur en 1080p, et rien n'est dessiné à l'autre bout.
- **Une fenêtre que l'on redimensionne** garde sa dernière image jusqu'à rester la même pendant un quart de seconde : chaque taille demande un autre encodeur et une image entière.
- **`moq-video`** (=0.22.11, MIT ou Apache-2.0) change tous les quelques jours : une seule version, à l'intérieur de `crates/video` seulement. Il ne se compile pas sans `jpeg-encoder`, dont `deny.toml` n'admet pas la licence et que nous n'appelons jamais : [un crate vide](../../vendor/jpeg-encoder/README.md) en tient lieu. Son propre chemin vers PipeWire serait lié à cette bibliothèque, sans laquelle l'application ne démarrerait pas : le nôtre la cherche.
- **L'application démarre partout où elle démarrait** : rien de PipeWire, de VA-API ni de NVIDIA n'est lié ; sous macOS trois frameworks peuvent manquer, sous Windows Media Foundation aussi (`crates/app/build.rs`).

### Le son d'un écran

`turbocord_audio::share` : un programme, ou tout l'ordinateur, **toujours sans ce que joue l'appel**. Là où c'est impossible, il n'y a pas de son et la raison est dite, plutôt qu'un écho.

| Système | Comment | Essayé |
|---|---|---|
| Linux | Chaque programme qui joue est enregistré à part, à l'entrée de son haut-parleur, par PulseAudio ou la porte que PipeWire lui garde, puis mélangé ; le nôtre n'est pas demandé. Sans serveur de son, rien | Avec PulseAudio 16 (dans les tests) et PipeWire 1.0 (à la main) : deux programmes sur deux haut-parleurs, et un appel que l'on n'entend pas |
| Windows | Le « process loopback », dont nous sommes exclus avec les programmes que nous avons lancés. Windows 10 2004, documenté à partir de Windows 11 | Compilé seulement |
| macOS | ScreenCaptureKit à partir de macOS 13, qui nous laisse de côté | Compilé seulement, à part du reste |

`Offer::process` dit à quel programme est une fenêtre. Un bureau sous Wayland ne dit pas laquelle a été choisie : seul tout l'ordinateur peut alors être entendu, ce qui se demande et ne se suppose jamais. Opus, stéréo, 128 kb/s ; cinq trames de silence, puis rien, quand rien ne joue.

## Sécurité

1. Un token vocal ne va qu'à l'hôte de l'instance, ou à `*.discord.media` pour Discord, toujours en `wss` dans ce cas. Il ouvre une seule session dans les 60 s, pour une personne et un salon, puis ne fait que reprendre cette session. C'est l'exception de la règle 1 de [ARCHITECTURE.md](ARCHITECTURE.md).
2. Rien n'est capturé sans un clic. Couper le micro le ferme. Ce qui est partagé reste visible, et s'adresse aux personnes d'un salon : cela s'arrête avec l'appel, quand nous allons ou sommes déplacés dans un autre salon, et quand l'ordinateur se met en veille, alors que l'appel, lui, revient.
3. Aucun son ne part avant que la clé DAVE soit prête. La version 0 est refusée, quoi que dise le serveur. La liste des personnes vient du groupe MLS.
4. **Ce que le chiffrement ne promet pas** : la personne qui tient un serveur peut toujours ajouter un participant visible ou répondre à la place de quelqu'un. Seule la comparaison du code de 30 chiffres, par un autre moyen, le révèle. Le code change à chaque arrivée et à chaque départ.
5. Le relais applique Se connecter, Parler, Vidéo, la coupure du micro, le débit et le SSRC à chaque paquet. Il reconstruit les extensions d'en-tête, ne transmet aucun RTCP, et limite les entrées et les op 5, 12 et 31. Ce qu'un spectateur peut lui faire renvoyer se limite à la moitié de ce qu'il regarde (ou de 2 Mb/s, si c'est plus), quoi qu'il demande et quoi qu'il dise de sa ligne, et à une image entière par seconde ; 200 rapports par seconde sont lus. Qui envoie dispose d'une fois et demie `video_kbps`, et du nombre de paquets qu'il faut pour cela : les petits coûtent autant de travail que les grands. La taille d'une vidéo n'est que ce qu'en dit son auteur : le relais ne peut pas la voir, et c'est le débit qui coûte. Sans token, ou pour un salon que l'on ne voit pas, rien ne dit qui s'y trouve.
6. Il n'envoie qu'à une adresse de même IP que le WebSocket, ou qui a répété la preuve. Cela vaut aussi quand une adresse change. Les inconnus ne reçoivent que du silence, les compteurs répétés sont rejetés.
7. Le client n'envoie du son qu'à une adresse qui a répondu à sa découverte, et borne chaque nombre donné par un serveur (heartbeat, taille des listes, taille des images).
8. Aucun token, aucune `secret_key`, aucun contenu MLS dans les journaux ni l'inspecteur.
9. L'UDP ne suit pas le proxy du système. Si un proxy est réglé, seul le tunnel sert sur notre serveur ; sur Discord, l'application demande avant de se connecter.
10. Les lecteurs de paquets et de MLS ne contiennent pas d'`unsafe`, ne paniquent jamais (`panic = "abort"` arrêterait tout) et sont éprouvés avec des données aléatoires.
11. Sur Discord : vrai nom, seulement sur un clic, seulement la qualité que tout compte possède.
12. Seul le processus qui décode une vidéo regarde dedans. Aucune image dans les journaux ni dans l'inspecteur.

## La touche pour parler, et un ordinateur qui reste éveillé

Dans la fenêtre, n'importe quelle touche convient, ou les boutons du milieu et des côtés de la souris.
Elle se relâche quand la fenêtre perd le clavier, et dès que Commande est enfoncée, car macOS ne dit alors
jamais qu'une touche remonte. Quand un autre programme est devant, elle n'est suivie que si l'utilisateur l'a
demandé, pendant un appel où l'on n'a pas coupé son propre micro (et sur la page des paramètres, pour
l'essayer) : quand c'est un modérateur qui l'a coupé, la touche est encore suivie, et personne n'entend.
Le système est alors interrogé toutes les 15 ms sur l'état de cette touche : ni crochet (« hook »), ni journal.
Seule la touche ouvre le micro : ni la fin d'un test ni le choix d'« appuyer pour parler » ne le laisse ouvert
le temps qui suit une touche relâchée.

| Système | Comment | Essayé |
|---|---|---|
| Windows | `GetAsyncKeyState`, une seule touche. Muet devant un programme lancé en administrateur | Seulement compilé |
| macOS | `CGEventSourceKeyState`, une seule touche, une fois l'accord donné dans « Surveillance de l'entrée ». Le système le demande quand l'option est activée, jamais avant | Seulement compilé |
| X11 | `QueryKeymap`, qui donne toutes les touches d'un coup : les bits de la nôtre sont lus, le reste est jeté. Pour la souris, l'état de ses boutons | Dans un écran virtuel |
| Wayland | Portail GlobalShortcuts (KDE Plasma, GNOME 48, Hyprland) : le bureau demande quelle touche, et dit quand elle est maintenue. Ailleurs, la page dit que la touche ne marche que dans la fenêtre | Face à un portail écrit pour les tests |

Pendant un appel, l'ordinateur ne se met pas en veille tout seul ; son écran le peut, et l'utilisateur aussi.
Linux : le gestionnaire de session de GNOME, sinon `org.freedesktop.PowerManagement.Inhibit`, sinon le portail
Inhibit, sinon systemd. Windows : `SetThreadExecutionState`. macOS : une activité de `NSProcessInfo`. Une mise
à jour prête attend la fin de l'appel pour proposer de redémarrer.

Fermer la fenêtre pendant un appel laisse le micro comme il est. Une notification le dit à chaque fois, et
l'icône près de l'horloge permet de couper le micro et de raccrocher.

## Budget

Mesuré sur un Xeon partagé à 2,6 GHz sans carte son. Son : `crates/audio` à travers PulseAudio 16 et PipeWire 1.0 jouant dans le vide, ses crates en `opt-level = 2`. Serveur : tel que publié, en boucle locale, 29 décembre 2026 (`measure_fifty_people` et `measure_ten_viewers` dans ses tests). Les lignes sur l'application entière : telle que publiée, le même jour, dans un écran virtuel avec un rendu logiciel, PulseAudio jouant dans le vide et le codec de Cisco ; les pourcentages sont ceux d'un cœur, sur une machine qui ne faisait presque rien d'autre.

| | Limite | Mesuré |
|---|---|---|
| Du micro au haut-parleur, hors réseau | 80 ms ; 110 ms avec nettoyage | 79 ; 108 |
| Client, en parlant | 4 % d'un cœur ; 9 % avec nettoyage | 4,3–4,4 %, un peu au-dessus ; 7,6 % avec 3 personnes |
| Client, 25 personnes qui parlent | 18 % | 15–16 % |
| Dont la connexion seule, avec une autre personne | | 0,6–0,8 % au niveau `s` ; 2,5 Mo |
| Client, micro coupé | – | 1,2 % ; rien si le son est coupé aussi |
| Partager un écran de 1920×1080 en 720p30, sans carte graphique | | 36–54 % d'un cœur : 1,6 ms pour capturer une image, 10–16 pour la réduire et l'encoder |
| Pareil en 1080p30 | | 35–77 % : 1,6 et 11–28 ms |
| Regarder en 720p30, en 1080p30, sans carte graphique, sans dessiner | | 14–18 %, 24–32 % : 3,2–4,4 puis 6,6–7,4 ms pour décoder une image, 1,3–1,6 puis 2,6–3,2 pour la rapporter ; prête 5 à 13 ms après avoir été donnée |
| Un écran partagé où rien ne bouge | | 1,3 % pour l'envoyer, 0,4 % pour le regarder |
| L'application entière au repos, sans appel | | 0,4 %, 63 Mo en propre ; 0,5 % et 77 Mo après un quart d'heure d'appels et de vidéos |
| Dans un appel avec deux personnes qui parlent, sans vidéo | | 12 à 17 % : 8 à 9 pour le son et son nettoyage, 0,5 pour le réseau, le reste pour dessiner qui parle et la durée ; 9 % micro coupé ; 68 Mo |
| Partager en 720p30 un écran de 1920×1080 dont un tiers bouge, un spectateur | | 52 %, appel compris : 32 pour capturer, réduire et encoder ; 78 % avec notre propre image sur la page, sans carte graphique ; 96 Mo |
| Pareil quand personne ne regarde | | 19 % |
| Regarder en 720p30, appel compris | | 55 %, dont 35 pour dessiner la fenêtre sans carte graphique (12 images par seconde au plus), plus 11 % et 20 Mo pour le processus qui décode |
| Pareil dans un volet qui n'est pas à l'écran | | 18 %, comme dans un appel sans vidéo, et aucun processus |
| Après l'appel | 0 % | plus aucun thread |
| Son inventé, pour une voix | 1 % sur un réseau propre, 5 % avec 5 % de pertes | 0 % ; 0,7–1,0 % |
| Mémoire du client | +20 Mo pour le son, +50 Mo pour la vidéo | 7–17 ; 32–40 |
| Programme du client | +5 Mo pour le son | 3,6 Mo pour un programme qui n'a rien d'autre |
| Serveur, 50 personnes, 3 qui parlent | 15 % d'un cœur de VPS, 20 Mo | 2,6 %, +9 Mo, tout le son arrivé |
| Serveur, 10 personnes, 3 qui parlent | | en UDP 0,7–0,8 % ; toutes par un tunnel, sans TLS, 2,9–3,9 % |
| Serveur, un écran, 10 spectateurs | | 2,1 % et 19 Mo pour 35 Mb/s reçus par eux tous, images inventées de 3,5 Mb/s, toutes arrivées ; 0,1 % quand personne ne regarde |

**Le tunnel** (`measure_ten_people_in_tunnels`, sur la machine partagée) : il ajoute 0,3 ms en boucle locale. Sur une ligne de 40 ms aller-retour qui perd 5 % des paquets dans chaque sens (`scripts/try-network.py`), le son attend 90 à 145 ms avant d'être joué au lieu de 35 à 50 en UDP, et 0,5 à 1,2 % en est inventé au lieu de 5 % : la connexion renvoie ce qui est perdu. À 160 ms aller-retour, il attend 170 à 365 ms, 3 à 5 % des paquets sont abandonnés et 6 à 7 % du son est inventé.

Bande passante (calculée) : 14 Mb/s pour 50 personnes en vocal ; 43 Mb/s pour un partage à 4 Mb/s avec 10 spectateurs, 107 avec 25.
Par défaut : 25 personnes par salon, 100 par serveur, son à 64 kb/s, 1080p30 à 4 Mb/s, 80 Mb/s au total ; 10 écrans à la fois, 3 dans un salon ; la vidéo est allégée, puis refusée, avant que la voix n'en souffre.

**Niveaux d'optimisation.** Avec tout en `s` et `lto = "fat"`, les limites ci-dessus sont dépassées : 6,5 %, 11 % et 22 à 24 %. Il suffit d'augmenter le niveau de crates choisis, contrairement à ce qui avait d'abord été mesuré : ceux de la transformée de Fourier et le nôtre doivent en faire partie. En microsecondes pour 10 ms de son (100 valent 1 % d'un cœur), avec la taille de l'exemple `talk`, le tout avant de baisser l'effort de l'encodeur de 9 à 7 :

| Profil de publication | Micro, tout le nettoyage | 25 personnes entendues | Taille |
|---|---|---|---|
| `s`, `fat` (avant) | 420 | 1315 | 2,50 Mo |
| **`s`, `fat`, ces crates en 2** (aujourd'hui) | 208 | 684 | 3,56 Mo |
| `s`, `fat`, ces crates en 3 | 208 | 676 | 3,63 Mo |
| tout en 2, `fat` | 212 | 672 | 3,18 Mo |
| tout en 3, `fat` | 210 | 676 | 3,25 Mo |
| `s`, `thin`, ces crates en 3 | 216 | 748 | 3,90 Mo |
| `s`, `off`, ces crates en 3 | 304 | 765 | 3,91 Mo |

Adopté : `[profile.release.package]` met en 2 `opusic-sys`, `neteq`, `sonora`, `sonora-aec3`, `sonora-agc2`, `sonora-common-audio`, `sonora-fft`, `sonora-ns`, `sonora-simd`, `nnnoiseless`, `earshot`, `rustfft`, `realfft`, `easyfft` et `turbocord-audio` ; tout le reste demeure en `s`. Pour les images, `fast_image_resize`, `yuv`, `moq-video` et `turbocord-video` aussi : les 27 ms de chaque image partagée en 720p sont devenues 14. Pour l'application entière sous Linux, construite des deux façons le 29 décembre 2026, cela donnait 52,02 Mo au lieu de 51,61, et 15,7 Mo au lieu de 15,5 une fois compressée avec `xz`. Avec les appels, la vidéo et leurs fenêtres : 55,9 Mo, et 16,9.

## Étapes

Les tests tournent en boucle locale, avec le vrai serveur, deux `Core` ou plus, un micro synthétique (une note par personne) et un relais UDP qui perd, retarde et mélange les paquets à partir d'une graine fixe. La CI vérifie des comptes et des plafonds généreux ; les limites de processeur se mesurent sur une machine connue.

1. **Relais** (fait). `rtp`, `server::voice`, états, permissions, déplacer et déconnecter, limites, Docker et le guide. Les salons d'inactivité (AFK) et les évènements dans un salon vocal n'y sont pas. *Terminé quand* discord.js non modifié, la `libdave` actuelle et `davey` s'entendent à travers les arrivées, les reprises, les révocations, un commit que tous refusent, un membre qui ne répond jamais et de fausses op 31 ; et quand les lecteurs résistent aux données aléatoires.
2. **Connexion.** `client::voice`. *Terminé quand* deux clients échangent toutes leurs trames et survivent à une coupure et à un endpoint nul ; et quand une clé manquante est signalée comme une erreur. **Terminé** pour le son, face à un petit serveur propre à ses tests (`crates/client/tests/voice`), puis face à `turbocord-server` et à côté de discord.js.
3. **Son et salons.** Appareils, test du micro, seuil de la voix, touche pour parler dans la fenêtre, se couper ou couper une personne, volumes, sons d'arrivée et de départ, ordinateur gardé éveillé, nombre de places, mentions des licences, texte de macOS pour le micro. *Terminé quand* chaque note ressort chez les autres, avec moins de 1 % de son inventé sur un réseau propre et moins de 5 % avec 5 % de pertes. **Fait** ; les autorisations que demande macOS n'ont jamais été vues : `crates/core/tests/calls` fait s'entendre jusqu'à quatre applications, à travers les déplacements, les modérateurs, les coupures, un serveur redémarré et 5 % de pertes dans chaque sens.
4. **Vie réelle.** Déplacer et déconnecter quelqu'un, limites, repli sur le WebSocket, touche globale pour parler là où le système le permet, Docker (`443:443/udp`), pare-feu, guide (l'UDP 443 est peut-être déjà pris par un proxy en HTTP/3). *Terminé quand* un appel marche avec l'UDP bloqué. **Première version publiée : les salons vocaux.** **Fait** : déplacer et déconnecter, le tunnel, la touche pour parler partout, l'hébergement (`turbocord-server check`, fichiers et guide). Des appels avec l'UDP bloqué dès le début et en cours de route sont dans `crates/core/tests/calls` ; `scripts/try-network.py` les essaie entre des espaces de noms réseau, derrière un NAT et sur une ligne qui retarde, perd et bloque.
5. **Appels.** Sonner, répondre, refuser, groupes, personnes bloquées, réponse sur un autre appareil. *Terminé quand* deux comptes s'appellent, l'un des deux redémarrant en cours de route. **Fait** : `crates/core/tests/calls/private.rs` le fait, et davantage : un groupe, un appel venu d'une autre instance pendant le premier, un serveur qui s'arrête pendant que ça sonne. Essayé à la main sous Linux, dans un écran virtuel, avec des voix inventées. Personne ne l'a essayé sur Discord, ni n'a entendu la sonnerie sur de vrais haut-parleurs.
6. **Regarder.** H.264 dans un volet, image complète après une perte, rien de reçu quand c'est caché. *Terminé quand* les images d'un fichier enregistré correspondent à 0 et 2 % de pertes, et qu'une vidéo abîmée n'arrête que son propre volet. **Fait** : dans `crates/server/tests/server/video.rs`, notre client et notre serveur transportent un clip, des caméras et des écrans, avec des pertes, des lignes étroites, des tunnels et des spectateurs en retard ; `crates/video/tests/video` abîme ce que lit un vrai décodeur ; `crates/core/tests/calls/shows.rs` cache un partage, le montre de nouveau, et redémarre le serveur pendant ce temps.
7. **Envoyer l'écran**, puis son audio. *Terminé quand* un écran virtuel arrive et que le débit suit la liaison simulée. **Fait**, et essayé à la main entre deux fenêtres : un écran, puis une fenêtre de X11 ; son audio, joué par un PulseAudio et entendu depuis un autre ; le serveur redémarré pendant ce temps ; la fenêtre fermée, et le partage arrêté depuis l'icône près de l'horloge ; une ligne à 0,5 Mb/s, puis à 0,2. À 0,2, voix comprises, l'image du spectateur est restée figée tant que cela durait, et celui qui partageait était averti que la connexion était lente ; le spectateur, lui, n'en a rien su.
8. **Caméra.** Deux qualités, une grille. *Terminé quand* chaque spectateur ne reçoit que la qualité demandée. **Fait** : une petite tuile prend la petite qualité, et la meilleure n'est alors même pas encodée. Essayé avec des caméras inventées et avec une fenêtre prise pour une caméra, jamais avec une vraie.
9. **Plus tard.** Salons de scène, AV1, texture YUV dans GPUI, dire à un spectateur que le réseau est trop lent, répondre à un appel caméra allumée.

## À essayer par le propriétaire du projet

- **Discord, avec un vrai compte de votre choix**, après l'avertissement habituel : rejoindre, être entendu par un client officiel, un appel privé, regarder, puis partager. Aucun test automatique ne contacte Discord. D'ici là, tout cela est annoncé comme non testé.
- De vrais micros, des casques Bluetooth, l'écho d'une pièce.
- Windows, macOS, Wayland : permissions, appareils, capture, une vraie carte graphique, une caméra ; `cargo run --release -p turbocord-video --example share` dit ce qui marche et ce que cela coûte. Sous Windows et macOS, le processus qui décode : la CI doit afficher ce qu'il peut encore atteindre.
- Un vrai VPS : charge, IPv6, Docker, UDP depuis d'autres réseaux. L'IPv6 n'a jamais été essayé, même en boucle locale : la machine des tests n'en a pas.
- Un réseau qui bloque vraiment l'UDP : une entreprise, un hôtel. Certains arrêtent aussi les longs WebSockets.

## Encore ouvert

1. macOS : `cpal` demande au système deux fonctions qui n'existent que depuis 14.2, et nous annonçons
   11. Au lieu d'une copie corrigée, `crates/audio` définit lui-même ces deux fonctions, qui
   refusent : l'éditeur de liens ne demande alors plus rien au système. Vérifié sur un programme lié
   depuis Linux, par un test sous macOS et à l'empaquetage. La CI n'a que macOS 15 : **personne ne
   l'a démarré de macOS 11 à 14.1**. Si cela échoue, le minimum passe à 14.2.
2. Sans certificat Apple, macOS perd probablement l'autorisation du micro à chaque mise à jour.
   Tant qu'elle est refusée, macOS donne probablement du silence au lieu d'une erreur, ce que nous
   ne pourrions pas distinguer.
3. H.264 est couvert par des brevets. Le fichier de Cisco règle la question pour ceux qui le
   téléchargent ; pour les codecs des systèmes, aucun juriste n'a été consulté. Au propriétaire du
   projet de décider avant la sortie de l'étape 6.
4. Décompresser l'archive de Cisco demande `bzip2-rs`, qui n'a pas changé depuis 2021. Il ne lit
   jamais qu'une archive dont l'empreinte est celle attendue.
5. Nous n'avons jamais fait tourner les codecs des systèmes, ni pour encoder ni pour décoder. Sous
   macOS, VideoToolbox demande peut-être plus que les services que nous permettons au processus qui
   décode : il ne serait alors pas utilisé, et le fichier de Cisco serait demandé.
6. macOS refuse probablement l'écran jusqu'à ce que l'application soit relancée, une fois l'accord
   donné ; sans certificat Apple, probablement aussi après chaque mise à jour.
