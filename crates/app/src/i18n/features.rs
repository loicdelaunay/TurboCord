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
    PAST = "Deleted and edited messages" | "Messages supprimés et modifiés";
    KEEP_DELETED = "Keep deleted messages on screen" | "Garder à l’écran les messages supprimés";
    KEEP_DELETED_DETAIL = "In red, with the time of the deletion. Only those received while TurboCord was running, in memory: nothing is written on the disk, and all of them go when it quits." | "En rouge, avec l’heure de suppression. Seulement ceux reçus pendant que TurboCord tournait, en mémoire : rien n’est écrit sur le disque, et tout part quand il se ferme.";
    KEEP_EDITS = "Show former versions of edited messages" | "Afficher les anciennes versions des messages modifiés";
    KEEP_EDITS_DETAIL = "Under the message, with the time of each change." | "Sous le message, avec l’heure de chaque changement.";
    KEEP_OWN = "My messages too" | "Mes messages aussi";
    KEEP_OWN_DETAIL = "Only you see them: for the others, they are deleted." | "Vous seul les voyez : pour les autres, ils sont supprimés.";
    KEEP_BOTS = "Those of bots too" | "Ceux des bots aussi";
    KEEP_BOTS_DETAIL = "Bots often tidy up after themselves." | "Les bots font souvent le ménage derrière eux.";
    KEEP_MOST = "How many deleted messages to keep" | "Combien de messages supprimés garder";
    kept(n) = "{n} kept for now. The oldest ones go first." | "{n} gardés pour l’instant. Les plus anciens partent en premier.";
    FORGET = "Forget them all" | "Tout oublier";
    TRANSLATE_ALL = "Translate everything automatically" | "Tout traduire automatiquement";
    TRANSLATE_ALL_DETAIL = "Messages on screen in another language than yours are translated as they come, in every conversation. It can be turned off for one of them, from the translation button of its message field. The pack of each language has to be downloaded below." | "Les messages affichés dans une autre langue que la vôtre sont traduits au fur et à mesure, dans toutes les conversations. Désactivable pour l’une d’elles, depuis le bouton de traduction de son champ de message. Le pack de chaque langue est à télécharger plus bas.";
    GAMES = "Games" | "Jeux";
    DETECT_GAMES = "Show the game I am playing" | "Afficher le jeu auquel je joue";
    DETECT_GAMES_DETAIL = "TurboCord looks at the programs that run, compares them on this computer with the list of games of Discord, and only tells the name of the game and since when. The list is downloaded from Discord once a week. Leave this off when the application of Discord runs as well: it already does it." | "TurboCord regarde les programmes ouverts, les compare sur cet ordinateur à la liste de jeux de Discord, et n’envoie que le nom du jeu et depuis quand. La liste est téléchargée chez Discord une fois par semaine. Laissez ceci éteint si l’application de Discord est ouverte aussi : elle le fait déjà.";
    game_found(name) = "Found: {name}" | "Trouvé : {name}";
    GAME_NONE = "No game is running for now" | "Aucun jeu ouvert pour l’instant";
    GAMES_DOWNLOADING = "Downloading the list of games…" | "Téléchargement de la liste de jeux…";
    GAMES_FAILED = "The list of games could not be downloaded: another try in ten minutes" | "La liste de jeux n’a pas pu être téléchargée : nouvel essai dans dix minutes";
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
