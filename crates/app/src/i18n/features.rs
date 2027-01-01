use super::texts;

texts! {
    TITLE = "Features" | "Fonctionnalités";
    INTRO = "What TurboCord adds to a classic client. Everything is built in, and what is off costs nothing." | "Ce que TurboCord ajoute à un client classique. Tout est intégré, et ce qui est désactivé ne consomme rien.";

    WRITING = "Writing" | "Écrire";
    TYPING_BUTTON = "Invisible typing" | "Saisie invisible";
    TYPING_BUTTON_DETAIL = "A button in the message field decides whether others see that you are typing." | "Un bouton dans la zone de saisie choisit si les autres voient que vous écrivez.";
    SPLIT = "Split long texts" | "Découper les textes trop longs";
    SPLIT_DETAIL = "A text over the limit can leave as several messages, in order. How many is shown first." | "Un texte trop long peut partir en plusieurs messages, dans l’ordre. Leur nombre est affiché avant.";
    LOCKED_EMOJIS = "Hide the emoji you cannot use" | "Masquer les émojis inutilisables";
    GAME_BUTTON = "Hide my game in one click" | "Masquer mon jeu en un clic";
    GAME_BUTTON_DETAIL = "A button beside your name, for Discord: the others see what you are playing, or not. It counts in every application where you are logged in." | "Un bouton à côté de votre nom, pour Discord : les autres voient à quoi vous jouez, ou non. Cela vaut dans toutes les applications où vous êtes connecté.";
    LOCKED_EMOJIS_DETAIL = "Those that need Nitro, or a permission you do not have here." | "Ceux qui demandent Nitro, ou une permission que vous n’avez pas ici.";

    READING = "Reading" | "Lire";
    READ_ALL = "Read everything at once" | "Tout lire d’un coup";
    READ_ALL_DETAIL = "A button above the servers, when something is unread." | "Un bouton au-dessus des serveurs, quand il y a du non-lu.";
    TRANSLATOR = "Translator" | "Traducteur";
    TRANSLATOR_DETAIL = "Translates messages on this computer: no text leaves it. Each language is downloaded once." | "Traduit les messages sur cet ordinateur : aucun texte n’en sort. Chaque langue se télécharge une fois.";

    MEDIA = "Pictures and sound" | "Images et son";
    GALLERY = "Gallery" | "Galerie";
    GALLERY_DETAIL = "From one picture, goes through all those of the conversation. Off, only those of its message." | "Depuis une image, parcourt toutes celles de la conversation. Sinon, seulement celles de son message.";
    SAVE = "Download button" | "Bouton de téléchargement";
    SAVE_DETAIL = "On a picture, under the pointer. The menu of the picture always has it." | "Sur une image, sous le pointeur. Le menu de l’image l’a toujours.";
    REVERSE = "Reverse image search" | "Recherche inversée";
    REVERSE_DETAIL = "Google Lens, Bing, Yandex or TinEye, in your browser. The service chosen then sees the picture. Not for servers of your local network." | "Google Lens, Bing, Yandex ou TinEye, dans votre navigateur. Le service choisi voit alors l’image. Pas pour les serveurs de votre réseau local.";
    PLAYER = "Media controls" | "Contrôle du lecteur";
    PLAYER_DETAIL = "Shows what plays on this computer above your name, whatever the player, with play, pause and next. Covers can come from the web." | "Affiche ce que joue cet ordinateur au-dessus de votre nom, quel que soit le lecteur, avec lecture, pause et suivant. Les pochettes peuvent venir du web.";
    PLAYER_UNAVAILABLE = "Not available on this system, which has no public way to know what plays." | "Indisponible sur ce système, qui ne permet pas officiellement de savoir ce qui joue.";
    PLAYING = "What is playing" | "Lecture en cours";
    PREVIOUS = "Previous" | "Précédent";
    PLAY = "Play" | "Lire";
    PAUSE = "Pause" | "Pause";
    NEXT = "Next" | "Suivant";
    POSITION = "Position" | "Position";
    VOLUME = "Volume" | "Volume";
    FOLD = "Reduce the media controls" | "Réduire le contrôle du lecteur";
    UNFOLD = "Show all media controls" | "Déplier le contrôle du lecteur";
    position(at, length) = "{at} of {length}" | "{at} sur {length}";
    percent(value) = "{value}%" | "{value} %";
    choose(player) = "Choose the player (now {player})" | "Choisir le lecteur (actuel : {player})";
}
