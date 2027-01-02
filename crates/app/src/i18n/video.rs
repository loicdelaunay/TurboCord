use super::texts;

texts! {
    // The buttons of a call.
    CAMERA_ON = "Turn on the camera" | "Allumer la caméra";
    CAMERA_OFF = "Turn off the camera" | "Couper la caméra";
    CAMERA_SHORT = "Camera" | "Caméra";
    SHARE = "Share your screen" | "Partager votre écran";
    SHARE_SHORT = "Share" | "Partager";
    STOP_SHARING = "Stop sharing" | "Arrêter le partage";
    CHANGE_SOURCE = "Share something else" | "Partager autre chose";
    VIDEO_CALL = "Start a video call" | "Lancer un appel vidéo";

    // What we show.
    SHARING = "You are sharing your screen" | "Vous partagez votre écran";
    sharing(what) = "You are sharing: {what}" | "Vous partagez : {what}";
    FILMED = "Your camera is on" | "Votre caméra est allumée";
    SLOW = "Your connection is slow: the others see fewer or smaller pictures." | "Votre connexion est lente : les autres voient des images moins nombreuses ou plus petites.";
    SOUND_UNSUPPORTED = "Shared without sound: this system cannot leave the voices of the call out of it." | "Partage sans son : ce système ne sait pas en retirer les voix de l’appel.";
    sound(why) = "Shared without sound. {why}" | "Partage sans son. {why}";

    // The videos of the others.
    LIVE = "LIVE" | "EN DIRECT";
    LIVE_DETAIL = "Shares their screen" | "Partage son écran";
    LIVE_WATCH = "Shares their screen: watch" | "Partage son écran : regarder";
    HAS_CAMERA = "Camera on" | "Caméra allumée";
    WATCH = "Watch" | "Regarder";
    WATCH_SCREEN = "Watch their screen" | "Regarder son écran";
    LEAVE_STREAM = "Stop watching" | "Ne plus regarder";
    screen_of(name) = "{name}’s screen" | "Écran de {name}";
    camera_of(name) = "{name}’s camera" | "Caméra de {name}";
    ONE_VIEWER = "1 viewer" | "1 spectateur";
    viewers(n) = "{n} viewers" | "{n} spectateurs";
    NO_VIEWER = "Nobody is watching yet" | "Personne ne regarde pour l’instant";
    STREAM_VOLUME = "Volume of the screen" | "Volume de l’écran";
    CONNECTING = "Connecting…" | "Connexion…";
    RECONNECTING = "Reconnecting…" | "Reconnexion…";
    PAUSED = "Paused" | "En pause";
    TRY_AGAIN = "Try again" | "Réessayer";
    NO_PREVIEW = "No preview of this screen yet" | "Pas encore d’aperçu de cet écran";
    PREVIEW_OLD = "A picture from a few minutes ago at most" | "Une image d’il y a quelques minutes au plus";
    LARGE = "Fill the window" | "Remplir la fenêtre";
    SMALL = "Show in a small window" | "Afficher dans une petite fenêtre";
    SMALL_CALL = "Show the call in a small window above the others" | "Afficher l’appel dans une petite fenêtre au-dessus des autres";
    COME_BACK = "Back to TurboCord" | "Revenir à TurboCord";
    CLOSE_SMALL = "Close this window: the call goes on" | "Fermer cette fenêtre : l’appel continue";
    FULL_SCREEN = "Full screen" | "Plein écran";
    LEAVE_FULL_SCREEN = "Leave full screen" | "Quitter le plein écran";
    CLOSE_LARGE = "Back to the call" | "Revenir à l’appel";

    // Choosing what to share.
    PICKER = "Share your screen" | "Partager votre écran";
    SCREENS = "Screens" | "Écrans";
    WINDOWS = "Windows" | "Fenêtres";
    screen(n) = "Screen {n}" | "Écran {n}";
    UNTITLED = "Untitled window" | "Fenêtre sans titre";
    LOOKING = "Looking for screens and windows…" | "Recherche des écrans et des fenêtres…";
    NO_SCREENS = "No screen can be shared here." | "Aucun écran ne peut être partagé ici.";
    NO_WINDOWS = "No other window is open." | "Aucune autre fenêtre n’est ouverte.";
    DESKTOP_ASKS = "Your desktop will ask which screen or window to share." | "Votre bureau vous demandera quel écran ou quelle fenêtre partager.";
    best_plan(lines, rate) = "Up to {lines}p at {rate} pictures a second here, with your subscription and the boosts of the server." | "Jusqu’à {lines}p à {rate} images par seconde ici, selon votre abonnement et les boosts du serveur.";
    best_server(lines, rate) = "Up to {lines}p at {rate} pictures a second on this server." | "Jusqu’à {lines}p à {rate} images par seconde sur ce serveur.";
    QUALITY = "Quality" | "Qualité";
    lines(n) = "{n}p" | "{n}p";
    RATE = "Pictures per second" | "Images par seconde";
    PRIORITY = "On a slow connection" | "Si la connexion est lente";
    SHARP = "Sharp text" | "Texte net";
    SMOOTH = "Smooth motion" | "Mouvement fluide";
    SOUND = "Share the sound" | "Partager le son";
    SOUND_COMPUTER = "Everything this computer plays, except the call." | "Tout ce que joue cet ordinateur, sauf l’appel.";
    sound_of(name) = "What {name} plays." | "Ce que joue {name}.";
    CONFIRM = "Share" | "Partager";
    CHOOSE = "Choose…" | "Choisir…";

    // The codec of Cisco.
    CODEC = "Video codec" | "Codec vidéo";
    CODEC_TITLE = "Download a video codec?" | "Télécharger un codec vidéo ?";
    codec_text(host, size) = "This computer has nothing to read or make H.264 video. Cisco publishes a codec that does, free of charge. TurboCord would download it from {host} ({size})." | "Cet ordinateur n’a rien pour lire ni créer de la vidéo H.264. Cisco publie gratuitement un codec qui le fait. TurboCord le téléchargerait depuis {host} ({size}).";
    CODEC_LATER = "Without it, calls work with sound only. You can remove it at any time in the voice and video settings." | "Sans lui, les appels fonctionnent avec le son seul. Vous pourrez le supprimer à tout moment dans les paramètres de voix et vidéo.";
    LICENCE = "Licence" | "Licence";
    DOWNLOAD = "Download" | "Télécharger";
    DOWNLOADING = "Downloading…" | "Téléchargement…";
    CODEC_READY = "The video codec is ready." | "Le codec vidéo est prêt.";
    CODEC_DAMAGED = "What was downloaded is not the expected file. Nothing was kept." | "Le fichier reçu n’est pas celui qui était attendu. Rien n’a été gardé.";
    CODEC_FAILED = "The codec could not be downloaded from Cisco. Check your connection, then try again." | "Le codec n’a pas pu être téléchargé chez Cisco. Vérifiez votre connexion, puis réessayez.";
    codec_unwritten(why) = "The codec was downloaded, but it could not be written on this computer: {why}." | "Le codec a été téléchargé, mais il n’a pas pu être écrit sur cet ordinateur : {why}.";
    NOT_NOW = "Not now" | "Pas maintenant";
    CODEC_CHECKING = "Looking for a codec…" | "Recherche d’un codec…";
    codec_system(name) = "Provided by this computer ({name})." | "Fourni par cet ordinateur ({name}).";
    CODEC_NONE = "None: videos can neither be seen nor sent." | "Aucun : les vidéos ne peuvent être ni vues ni envoyées.";
    CODEC_IMPOSSIBLE = "None, and Cisco publishes none for this kind of computer." | "Aucun, et Cisco n’en publie pas pour ce type d’ordinateur.";
    CODEC_REMOVE = "Remove" | "Supprimer";
    CODEC_REMOVED = "The video codec was removed." | "Le codec vidéo a été supprimé.";
    codec_kept(why) = "The codec could not be removed: {why}." | "Le codec n’a pas pu être supprimé : {why}.";

    // The settings.
    CAMERA = "Camera" | "Caméra";
    DEFAULT_CAMERA = "Default camera" | "Caméra par défaut";
    default_is(name) = "Default ({name})" | "Par défaut ({name})";
    NO_CAMERA = "No camera was found." | "Aucune caméra trouvée.";
    CAMERA_AWAY = "Not plugged in" | "Débranchée";
    TRY_CAMERA = "Try the camera" | "Essayer la caméra";
    BLUR = "Blur what is behind me" | "Flouter ce qui est derrière moi";
    BLUR_D = "Done on this computer, before anything is sent. It takes some of the processor while the camera is on." | "Fait sur cet ordinateur, avant tout envoi. Occupe un peu le processeur tant que la caméra est allumée.";
    TRY_CAMERA_D = "Only you see it." | "Vous seul la voyez.";
    CAMERA_IN_USE = "Your camera is on in the call: turn it off to try another one." | "Votre caméra est allumée dans l’appel : coupez-la pour en essayer une autre.";
    STOP_CAMERA = "Stop" | "Arrêter";
    SCREEN_SHARING = "Screen sharing" | "Partage d’écran";
    CURSOR = "Show the pointer" | "Montrer le pointeur";
    CURSOR_D = "The others see where your mouse is." | "Les autres voient où est votre souris.";

    // Over.
    YOUR_SCREEN = "Your screen" | "Votre écran";
    YOUR_CAMERA = "Your camera" | "Votre caméra";
    THEIR_SCREEN = "Their screen" | "L’écran partagé";
    MOVED = "You are in another channel now." | "Vous êtes maintenant dans un autre salon.";
    ASLEEP = "The computer went to sleep: your screen and your camera are not shown any more." | "L’ordinateur s’est mis en veille : votre écran et votre caméra ne sont plus montrés.";
    ended(what, why) = "{what}: {why}" | "{what} : {why}";
    stopped_sharing(name) = "{name} stopped sharing their screen." | "{name} ne partage plus son écran.";
    // Why there is no video.
    NO_CALL = "Join the call first." | "Rejoignez d’abord l’appel.";
    FORBIDDEN = "You are not allowed to share video in this channel." | "Vous n’avez pas le droit de partager de vidéo dans ce salon.";
    NOTHING_SHARED = "Nothing is shared any more." | "Plus rien n’est partagé.";
    FULL = "The server cannot take more video for now." | "Le serveur ne peut pas prendre plus de vidéo pour le moment.";
    NO_ANSWER = "The server did not answer the request for video." | "Le serveur n’a pas répondu à la demande de vidéo.";
    REFUSED = "The server refused this video." | "Le serveur a refusé cette vidéo.";
    LOST = "The connection of the video was lost." | "La connexion de la vidéo a été perdue.";
    NO_SOURCE = "This screen, window or camera is not there any more." | "Cet écran, cette fenêtre ou cette caméra n’est plus là.";
    DENIED = "The system refuses to show it to TurboCord: allow it in the privacy settings of the system." | "Le système refuse de le montrer à TurboCord : autorisez-le dans les réglages de confidentialité du système.";
    CANCELLED = "Nothing was chosen." | "Rien n’a été choisi.";
    BUSY = "Another program uses the camera." | "Un autre programme utilise la caméra.";
    SOURCE_LOST = "What you were sharing was closed or unplugged." | "Ce que vous partagiez a été fermé ou débranché.";
    NO_CODEC = "This computer has nothing to read or make H.264 video. A codec can be downloaded from Cisco." | "Cet ordinateur n’a rien pour lire ni créer de la vidéo H.264. Un codec peut être téléchargé chez Cisco.";
    NO_CODEC_AT_ALL = "This computer has nothing to read or make H.264 video, and there is nothing to download for it." | "Cet ordinateur n’a rien pour lire ni créer de la vidéo H.264, et il n’existe rien à télécharger pour lui.";
    UNDECODABLE = "This video is damaged and cannot be shown." | "Cette vidéo est abîmée et ne peut pas être affichée.";
    UNSUPPORTED = "This system does not allow it." | "Ce système ne le permet pas.";
    SILENT = "The system does not answer about video." | "Le système ne répond pas au sujet de la vidéo.";
    other(what) = "The video does not work: {what}." | "La vidéo ne fonctionne pas : {what}.";
}
