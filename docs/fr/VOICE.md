# Voix, appels et vidéo

[English](../VOICE.md)

État : plan du 29 décembre 2026, corrigé après relecture. Déjà faits : les paquets (`crates/rtp`), les messages (`turbocord_model::voice`), la connexion pour le son (`client::voice`, étape 2) et les signatures ci-dessous ; personne ne peut encore se parler. **(U)** marque ce qui n'est connu que par une documentation non officielle et par d'autres clients.

## Décisions

| Sujet | Décision | Raison |
|---|---|---|
| Protocole | Celui de Discord, natif, des deux côtés : gateway vocale v8, RTP sur UDP, sans WebRTC | Une seule implémentation, testée sur notre propre serveur |
| Chiffrement | DAVE v1 (de bout en bout) obligatoire ; seule exception, un salon de scène sur Discord, affiché comme « non chiffré » | Discord l'exige depuis mars 2026 |
| Bibliothèques DAVE | Client : `davey` au commit 7ef629c, copié dans [vendor/davey](../../vendor/davey/README.md) jusqu'à ce qu'une version suive la 0.2.1. Serveur : environ 110 lignes sur `aws-lc-rs` | La 0.2.1 échoue à notre `cargo deny` avec 5 avis de sécurité ; ce commit passe |
| Relais | Le nôtre, dans `turbocord-server`, un port UDP, un thread bloquant | Un seul programme, aucun travail quand personne ne parle |
| Son | `cpal`, `opus`, `neteq`, `sonora` (écho), `nnnoiseless` (bruit) | Mesuré ; seule libopus est en C |
| Vidéo | H.264 seulement au début ; codec du système, sinon OpenH264 de Cisco téléchargé avec votre accord, dans un processus à part | La vidéo d'un inconnu ne doit ni planter l'application ni en prendre le contrôle |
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
// VoiceHandle : sender(), publish(Option<VideoFormat>), want(user, Want { sound, video, pixels }), ask_keyframe(user), poke(), measures(). L'abandonner raccroche.
// Sender (Clone, depuis tout thread, n'attend jamais) : speaking(flags), sound(timestamp, opus), video(layer, picture)
pub trait Receive: Send + Sync { fn sound(&self, frame: SoundFrame); fn video(&self, frame: VideoFrame) {} }
pub enum VoiceEvent { Status(..), People(Vec<Person>), Speaking { user, flags }, Code(Option<String>), KeyframeWanted, Bitrate(u32), Closed(Reason) }
```

  Les trames ne voyagent pas avec les évènements, contrairement à la première version de ce plan : elles arrivent par centaines chaque seconde et mieux vaut les perdre que les recevoir en retard, alors qu'aucun évènement ne doit se perdre. `Receive` est appelé directement depuis le réseau.

  Deux tâches : l'une détient le WebSocket, l'autre tout le reste, pour qu'un WebSocket bloqué ne retienne jamais le son. Ce que fait `client::voice` quand quelque chose va mal :

  - Coupure : il reprend de lui-même, le son continuant pendant ce temps, et abandonne au bout de deux minutes (`Unreachable`), ou de 30 s s'il n'a jamais eu de session. Trois pings perdus de suite : il continue depuis un autre port UDP ; toujours rien après 30 s : `SessionLost`.
  - Une clé qui n'arrive pas en 10 s, ou une personne illisible pendant une seconde, se voit sur cette personne (`Unreadable`). La connexion rejoint alors le groupe avec un nouveau KeyPackage, après une op 31 s'il s'agissait du son de quelqu'un : au plus une fois toutes les 10 s, puis 20, 40, jusqu'à 10 minutes, car n'importe qui peut envoyer du bruit.
  - Une op 4 sans clé utilisable, un mode de scellement inconnu, une adresse absurde : `Incompatible`. La version 0 : `Unencrypted`.
  - Toute personne qui peut nous lire figure dans `People`, même quand le serveur dit qu'elle est partie. Seules les personnes qu'il a annoncées un jour entrent dans le groupe.
  - Un serveur qui ne répond pas aux pings (U) est mesuré par ses heartbeats. `Measures` contient l'aller-retour, la gigue, les paquets et les octets, les pertes et les trames illisibles ; l'inspecteur montre les opérations et leur taille, jamais leur contenu.

- **`audio`** (nouveau) : appareils derrière un trait (réels, ou synthétiques pour les tests), nettoyage, Opus, un tampon de gigue par personne, volume de 0 à 400 %, limiteur. Un seul thread, qui disparaît à la fin de l'appel. `Engine` reçoit des `Settings` (enregistrés) et des `Controls` (propres à l'appel), dit à un `Host` ce qu'il a encodé et ce qui arrive, et reçoit les autres par un `Playback`. C'est lui qui décide quand la parole commence et finit, et qui ajoute les trames de silence.
- **`video`** (nouveau, étape 6) : capture, H.264, conversion. `moq-video` reste derrière nos propres types.
- **`core::call`** : rejoindre, se déplacer, sonner, couper le micro, se reconnecter. L'état montre qui est là, qui parle, depuis quand, et si l'appel est chiffré. Un appel continue fenêtre fermée, et aucune mise à jour ne redémarre l'application pendant ce temps.
- **`app`** dessine et demande. Les extensions ne reçoivent ni son, ni image, ni clé.
- **`server::voice`** : états dans le hub, WebSocket vocal, service DAVE, relais. Il ne décode ni ne mélange jamais. Les nouvelles guildes donnent désormais à tout le monde la vidéo et la détection de la voix (`DEFAULT_EVERYONE`) ; l'étape 1 doit les ajouter aux guildes qui existent.

## Entre le client et le serveur

**Gateway principale**, du client au serveur : 4 `{guild_id?, channel_id?, self_mute, self_deaf, self_video}` ; 13 `{channel_id}` (U) ; partages : 18 créer, 19 arrêter, 20 regarder, 21 le serveur ne répond pas, 22 mettre en pause (U).
Du serveur au client : `VOICE_STATE_UPDATE` ; `VOICE_SERVER_UPDATE {token, guild_id | channel_id, endpoint}` (`endpoint: null` : partir et attendre le suivant) ; `CALL_CREATE`, `CALL_UPDATE`, `CALL_DELETE`, `STREAM_CREATE`, `STREAM_SERVER_UPDATE`, `STREAM_UPDATE`, `STREAM_DELETE` (U).
Un partage se nomme `guild:G:C:U` ou `call:C:U` (U). Le bit de capacité 12 annonce les appels déjà en cours (U).
**REST** (U) : `GET /channels/{id}/call`, `POST …/call/ring`, `…/stop-ringing`. Officiel : `PATCH /guilds/{id}/members/{id} {mute, deaf, channel_id}`.

**WebSocket vocal** : `wss://{endpoint}?v=8`. Le nôtre est `host/voice`, sur le port HTTPS.

| Sens | Opérations JSON |
|---|---|
| Client → serveur | 0 identification `{server_id, user_id, session_id, token, max_dave_protocol_version: 1}`, plus `channel_id`, `video`, `streams` (U), que notre serveur n'exige jamais ; 1 choix `{protocol: "udp", data: {address, port, mode}}`, plus `codecs` (U) ; 3 heartbeat `{t, seq_ack}` ; 5 parole `{speaking, delay, ssrc}` ; 7 reprise `{server_id, session_id, token, seq_ack}` ; 12 vidéo (U) ; 15 souhaits `{any, "<ssrc>": 0–100}` ; 23 et 31 `{transition_id}` |
| Serveur → client | 8 `{v, heartbeat_interval}` ; 2 `{ssrc, ip, port, modes, streams}` ; 4 `{mode, secret_key, dave_protocol_version, …}` ; 5 ; 6 `{t}` ; 9 ; 11 `{user_ids}` ; 12, 14, 15 (U) ; 13 `{user_id}` ; 21 `{transition_id, protocol_version}` ; 22 `{transition_id}` ; 24 `{protocol_version, epoch}` |

**Les messages DAVE** sont binaires. Serveur : `u16 séquence, u8 op, contenu` ; client : `u8 op, contenu`.
25 expéditeur externe ; 26 KeyPackage nu ; 27 `u8` 0 ajouter ou 1 révoquer, puis un vecteur ; 28 commit, puis welcome s'il y en a un ; 29 `u16 transition`, commit ; 30 `u16 transition`, welcome.

- Après l'op 1, le serveur envoie 4, 11 et 25, dans cet ordre.
- Le premier commit qui nomme exactement les propositions ouvertes gagne. L'op 22 part quand tous ont répondu 23 ou 31, ou au bout de 2 s.
- **Une seule transition à la fois** : les arrivées et les départs attendent l'op 22 en cours, puis partent ensemble. Une transition déjà annoncée n'est jamais abandonnée.
- Une révocation ne va qu'à ceux qui ont reçu la proposition.
- **Un commit refusé** : op 31 avant l'op 23. S'il vient de moins de la moitié des autres : seule la personne qui le signale est retirée puis ajoutée de nouveau. De la moitié ou plus, ou sans commit valable en 5 s : un nouveau groupe pour tous (24, epoch 1), et les commits suivants de cet auteur sont ignorés, sans l'expulser. Une op 31 après l'op 23 veut seulement dire « je ne peux pas déchiffrer » et n'accuse personne.
- S'il ne reste qu'une personne : 24 avec epoch 1, puis 21 avec la transition 0.
- Le groupe MLS est le salon ; pour un partage, `rtc_server_id - 1` (U).
- Reprenez en dessous de 4000 et sur 4015 ; redemandez à la gateway principale sur 4006 et 4009 ; attendez un déplacement sur 4014 ; arrêtez sur 4004, 4011, 4012, 4016, 4017, 4020, 4021 et 4022. Tout autre code : reprenez. Une coupure entre l'op 1 et l'op 4 perd la session, car aucune des deux n'est dite deux fois.
- Un serveur qui ferme avec un code lit d'abord jusqu'au bout : s'il part en laissant quelque chose de non lu, le système jette le code et le client reprend.

**UDP**, 443 par défaut (`voice.port`, `voice.address`) :
`en-tête RTP + CSRC + préambule d'extension de 4 octets (en clair) | extensions + trame DAVE (scellées) | étiquette 16 | compteur u32`

- Modes `aead_aes256_gcm_rtpsize` (préféré) et `aead_xchacha20_poly1305_rtpsize` ; nonce = compteur, puis des zéros. D'un paquet RTCP, 8 octets restent en clair.
- Les deux sens partagent `secret_key` : notre serveur compte à partir de 2³¹ et les clients en dessous, pour qu'un nonce ne serve jamais deux fois. La session est renouvelée avant la fin de l'une ou l'autre moitié. Entre nous, un compteur de la mauvaise moitié ou déjà vu est refusé. La façon de compter de Discord est inconnue : là, le client accepte tout compteur et laisse les répétitions aux numéros de séquence RTP.
- Découverte de 74 octets, ping de 8 (U) ; huit octets qui ne nous disent rien reviennent tels quels. Opus 48 kHz stéréo, type 120, 20 ms ; cinq trames `F8 FF FE` avant un silence.
- Vidéo (U) : SSRC propre et SSRC de retransmission, NACK, PLI, rapports de réception, retour sur le transport toutes les 100 ms.

**À nous seulement**, utilisé quand l'op 2 l'annonce dans `turbocord: {proof, tunnel_token}`, jamais envoyé à Discord :

- une preuve aléatoire de 16 octets, à la fin du champ d'adresse de la réponse de découverte, répétée dans l'op 1 sous le nom `data.proof` (en hexadécimal) ;
- là où l'UDP est bloqué, un WebSocket sur `{endpoint}/tunnel` qui transporte les mêmes datagrammes, découverte comprise, un par message binaire. Son premier message est le texte de `tunnel_token`. Le chemin est choisi avant l'op 1, qui n'est envoyée qu'une fois.

## Sécurité

1. Un token vocal ne va qu'à l'hôte de l'instance, ou à `*.discord.media` pour Discord, toujours en `wss` dans ce cas. Il ouvre une seule session dans les 60 s, pour une personne et un salon, puis ne fait que reprendre cette session. C'est l'exception de la règle 1 de [ARCHITECTURE.md](ARCHITECTURE.md).
2. Rien n'est capturé sans un clic. Couper le micro le ferme. Ce qui est partagé reste visible.
3. Aucun son ne part avant que la clé DAVE soit prête. La version 0 est refusée, quoi que dise le serveur. La liste des personnes vient du groupe MLS.
4. **Ce que le chiffrement ne promet pas** : la personne qui tient un serveur peut toujours ajouter un participant visible ou répondre à la place de quelqu'un. Seule la comparaison du code de 30 chiffres, par un autre moyen, le révèle. Le code change à chaque arrivée et à chaque départ.
5. Le relais applique Se connecter, Parler, Vidéo, la coupure du micro, le débit et le SSRC à chaque paquet. Il reconstruit les extensions d'en-tête, ne transmet aucun RTCP, et limite les entrées, les op 31, les retransmissions et les demandes d'image complète.
6. Il n'envoie qu'à une adresse de même IP que le WebSocket, ou qui a répété la preuve. Cela vaut aussi quand une adresse change. Les inconnus ne reçoivent que du silence, les compteurs répétés sont rejetés.
7. Le client n'envoie du son qu'à une adresse qui a répondu à sa découverte, et borne chaque nombre donné par un serveur (heartbeat, taille des listes, taille des images).
8. Aucun token, aucune `secret_key`, aucun contenu MLS dans les journaux ni l'inspecteur.
9. L'UDP ne suit pas le proxy du système. Si un proxy est réglé, passez par le WebSocket sur notre serveur ; sur Discord, avertissez avant de vous connecter.
10. Les lecteurs de paquets et de MLS ne contiennent pas d'`unsafe`, ne paniquent jamais (`panic = "abort"` arrêterait tout) et sont éprouvés avec des données aléatoires.
11. Sur Discord : vrai nom, seulement sur un clic, seulement la qualité à laquelle le compte a droit.

## Budget

Mesuré sur un Xeon partagé à 2,6 GHz sans carte son, programmes entiers en `opt-level = 3` ; serveur en boucle locale.

| | Limite | Mesuré |
|---|---|---|
| Du micro au haut-parleur, hors réseau | 80 ms ; 110 ms avec nettoyage | 52 à 79 ; 102 |
| Client, en parlant | 4 % d'un cœur ; 9 % avec nettoyage | 3,3 % ; 8,1 % avec 3 personnes |
| Client, 25 personnes qui parlent | 18 % | 14,5 % |
| Dont la connexion seule, avec une autre personne | | 0,6–0,8 % au niveau `s` ; 2,5 Mo |
| Après l'appel | 0 % | moins de 0,01 % |
| Mémoire du client | +20 Mo pour le son, +50 Mo pour la vidéo | 7–16 ; 32–40 |
| Programme du client | +5 Mo pour le son | non mesuré |
| Serveur, 50 personnes, 3 qui parlent | 15 % d'un cœur de VPS, 20 Mo | 4,2–4,8 % ; mémoire non mesurée |

Bande passante (calculée) : 14 Mb/s pour 50 personnes en vocal ; 43 Mb/s pour un partage à 4 Mb/s avec 10 spectateurs, 107 avec 25.
Par défaut : 25 personnes par salon, 100 par serveur, son à 64 kb/s, 1080p30 à 4 Mb/s, 80 Mb/s au total ; la vidéo est refusée avant que la voix n'en souffre.
`opt-level = 3` sur des crates choisis accélère libopus mais **pas** ceux en Rust tant que `lto` vaut `fat` ou `thin`. Avant l'étape 3, comparez l'application entière au niveau 2 et avec `lto = "off"` : taille, mémoire, vitesse.

## Étapes

Les tests tournent en boucle locale, avec le vrai serveur, deux `Core` ou plus, un micro synthétique (une note par personne) et un relais UDP qui perd, retarde et mélange les paquets à partir d'une graine fixe. La CI vérifie des comptes et des plafonds généreux ; les limites de processeur se mesurent sur une machine connue.

1. **Relais.** `rtp`, `server::voice`, états, permissions. *Terminé quand* discord.js non modifié, la `libdave` actuelle et `davey` s'entendent à travers les arrivées, les reprises, les révocations, un commit que tous refusent, un membre qui ne répond jamais et de fausses op 31 ; et quand les lecteurs résistent aux données aléatoires.
2. **Connexion.** `client::voice`. *Terminé quand* deux clients échangent toutes leurs trames et survivent à une coupure et à un endpoint nul ; et quand une clé manquante est signalée comme une erreur. **Terminé** pour le son, face à un petit serveur propre à ses tests (`crates/client/tests/voice`) ; face à `turbocord-server`, cela vient avec l'étape 3.
3. **Son et salons.** Appareils, test du micro, seuil de la voix, touche pour parler dans la fenêtre, se couper ou couper une personne, volumes, sons d'arrivée et de départ, ordinateur gardé éveillé, nombre de places, mentions des licences, texte de macOS pour le micro. *Terminé quand* chaque note ressort chez les autres, avec moins de 1 % de son inventé sur un réseau propre et moins de 5 % avec 5 % de pertes.
4. **Vie réelle.** Déplacer et déconnecter quelqu'un, limites, repli sur le WebSocket, touche globale pour parler là où le système le permet, Docker (`443:443/udp`), pare-feu, guide (l'UDP 443 est peut-être déjà pris par un proxy en HTTP/3). *Terminé quand* un appel marche avec l'UDP bloqué. **Première version publiée : les salons vocaux.**
5. **Appels.** Sonner, répondre, refuser, groupes, personnes bloquées, réponse sur un autre appareil. *Terminé quand* deux comptes s'appellent, l'un des deux redémarrant en cours de route.
6. **Regarder.** H.264 dans un volet, image complète après une perte, rien de reçu quand c'est caché. *Terminé quand* les images d'un fichier enregistré correspondent à 0 et 2 % de pertes, et qu'une vidéo abîmée n'arrête que son propre volet.
7. **Envoyer l'écran**, puis son audio. *Terminé quand* un écran virtuel arrive et que le débit suit la liaison simulée.
8. **Caméra.** Deux qualités, une grille. *Terminé quand* chaque spectateur ne reçoit que la qualité demandée.
9. **Plus tard.** Salons de scène, AV1, texture YUV dans GPUI.

## À essayer par le propriétaire du projet

- **Discord, avec un vrai compte de votre choix**, après l'avertissement habituel : rejoindre, être entendu par un client officiel, un appel privé, regarder, puis partager. Aucun test automatique ne contacte Discord. D'ici là, tout cela est annoncé comme non testé.
- De vrais micros, des casques Bluetooth, l'écho d'une pièce.
- Windows, macOS, Wayland : permissions, appareils, capture, une vraie carte graphique.
- Un vrai VPS : charge, IPv6, Docker, UDP depuis d'autres réseaux.

## Encore ouvert

1. macOS : `cpal` ne démarre pas en dessous de 14.2 et nous annonçons 11. Nous essayons de garder 11
   avec une petite copie corrigée qui cherche deux fonctions à l'exécution ; si la CI montre que
   cela ne marche pas, le minimum passe à 14.2.
2. Sans certificat Apple, macOS perd probablement l'autorisation du micro à chaque mise à jour.
3. Télécharger OpenH264 chez Cisco ajoute un hôte à la règle 6 de l'architecture, et H.264 est
   couvert par des brevets : à régler avant la sortie de l'étape 6.
