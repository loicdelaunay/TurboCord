use super::texts;

texts! {
    TITLE = "Voice and video" | "Voix et vidéo";
    INTRO = "For every call, whatever the server." | "Pour tous les appels, quel que soit le serveur.";

    DEVICES = "Devices" | "Périphériques";
    MICROPHONE = "Microphone" | "Microphone";
    SPEAKERS = "Speakers or headset" | "Haut-parleurs ou casque";
    DEFAULT = "System default" | "Par défaut du système";
    default_is(name) = "System default: {name}" | "Par défaut du système : {name}";
    in_use(name) = "In use: {name}" | "Utilisé : {name}";
    AWAY = "Device not connected" | "Périphérique non connecté";
    AWAY_DETAIL = "The one you chose is not connected: that of the system is used until it comes back." | "Celui que vous avez choisi n’est pas connecté : celui du système est utilisé en attendant.";
    NO_MICROPHONE = "No microphone was found on this computer. You can still listen." | "Aucun microphone trouvé sur cet ordinateur. Vous pouvez quand même écouter.";
    NO_SPEAKERS = "Nothing to play sound was found on this computer." | "Rien pour jouer du son n’a été trouvé sur cet ordinateur.";
    NO_SYSTEM = "The sound system of this computer does not answer." | "Le système de son de cet ordinateur ne répond pas.";
    FAILED_NONE = "It does not work: no device. TurboCord keeps trying." | "Il ne fonctionne pas : aucun périphérique. TurboCord continue d’essayer.";
    FAILED_REFUSED = "The system refuses it to TurboCord: allow it in the privacy settings of the system." | "Le système le refuse à TurboCord : autorisez-le dans les réglages de confidentialité du système.";
    FAILED_BUSY = "Another program keeps it for itself. TurboCord keeps trying." | "Un autre programme le garde pour lui. TurboCord continue d’essayer.";
    FAILED_LOST = "It went away. TurboCord keeps trying." | "Il a disparu. TurboCord continue d’essayer.";
    failed(why) = "It does not work: {why}. TurboCord keeps trying." | "Il ne fonctionne pas : {why}. TurboCord continue d’essayer.";
    MICROPHONE_VOLUME = "Microphone volume" | "Volume du microphone";
    SPEAKERS_VOLUME = "Volume of the others" | "Volume des autres";

    TEST = "Microphone test" | "Test du microphone";
    HEAR = "Hear myself" | "M’entendre";
    TEST_DETAIL = "You hear yourself, and nobody else does, even during a call. Better with a headset: speakers would come back into the microphone." | "Vous vous entendez, et personne d’autre, même pendant un appel. Plutôt avec un casque : des haut-parleurs reviendraient dans le microphone.";
    START_TEST = "Start the test" | "Lancer le test";
    STOP_TEST = "Stop the test" | "Arrêter le test";
    LEVEL = "Level of the microphone" | "Niveau du microphone";
    LEVEL_SILENT = "Start the test, or join a call, to see the level." | "Lancez le test, ou rejoignez un appel, pour voir le niveau.";
    LEVEL_PASSES = "Your voice goes through." | "Votre voix passe.";
    LEVEL_WAITS = "Nothing goes through for now." | "Rien ne passe pour l’instant.";
    LEVEL_KEY = "Nothing goes through until you hold the key." | "Rien ne passe tant que vous ne maintenez pas la touche.";

    TALKING = "When you talk" | "Quand vous parlez";
    WHEN = "Send my voice" | "Envoyer ma voix";
    BY_VOICE = "By voice" | "À la voix";
    AUTOMATIC = "Recognise voices by itself" | "Reconnaître les voix automatiquement";
    AUTOMATIC_DETAIL = "Otherwise, whatever is louder than the mark goes through: move it on the meter, above." | "Sinon, tout ce qui est plus fort que le repère passe : déplacez-le sur l’indicateur, au-dessus.";
    threshold(level) = "Lowest level sent: {level} dB" | "Niveau minimal envoyé : {level} dB";
    PUSH_TO_TALK = "Push to talk" | "Appuyer pour parler";
    KEY = "Key to hold" | "Touche à maintenir";
    KEY_DETAIL = "Any key, or the middle or side buttons of the mouse." | "N’importe quelle touche, ou les boutons du milieu et des côtés de la souris.";
    KEY_WRITES = "This one also writes in the message field: another one is easier to live with." | "Celle-ci écrit aussi dans la zone de saisie : une autre serait plus pratique.";
    KEY_MISSING = "Without a key, nobody will hear you." | "Sans touche, personne ne vous entendra.";
    KEY_HELD = "Held down now." | "Maintenue en ce moment.";
    CHOOSE = "Choose…" | "Choisir…";
    PRESS = "Press a key… Escape gives up." | "Appuyez sur une touche… Échap annule.";
    CANCEL = "Cancel" | "Annuler";
    choose_other(key) = "{key}: choose another key" | "{key} : choisir une autre touche";
    RELEASE = "After the key is let go" | "Après avoir relâché la touche";
    RELEASE_DETAIL = "How long the microphone stays open, not to cut the last word." | "Combien de temps le microphone reste ouvert, pour ne pas couper le dernier mot.";

    EVERYWHERE = "Also while another program is in front" | "Aussi quand un autre programme est devant";
    EVERYWHERE_X11 = "During a call, TurboCord looks at the state of this one key. X11 only gives that of the whole keyboard at once: the rest is dropped on the spot, never kept nor written down." | "Pendant un appel, TurboCord regarde l’état de cette touche. X11 ne donne que celui de tout le clavier d’un coup : le reste est aussitôt jeté, jamais gardé ni noté.";
    EVERYWHERE_WINDOWS = "During a call, TurboCord asks Windows whether this one key is down, and nothing about the others. It does not work over programs run as an administrator." | "Pendant un appel, TurboCord demande à Windows si cette touche est enfoncée, et rien sur les autres. Cela ne marche pas devant un programme lancé en administrateur.";
    EVERYWHERE_MACOS = "During a call, TurboCord asks macOS whether this one key is down, and nothing about the others. macOS wants your agreement first, under Input Monitoring." | "Pendant un appel, TurboCord demande à macOS si cette touche est enfoncée, et rien sur les autres. macOS veut d’abord votre accord, dans Surveillance de l’entrée.";
    EVERYWHERE_DESKTOP = "Your desktop listens to the key for us, and may ask which one. TurboCord only learns when it is held." | "Votre bureau écoute la touche pour nous, et peut demander laquelle. TurboCord apprend seulement quand elle est maintenue.";
    EVERYWHERE_NONE = "Not possible here: the key only works while TurboCord is in front." | "Impossible ici : la touche ne marche que quand TurboCord est devant.";
    chosen_by_desktop(key) = "Your desktop listens to: {key}" | "Votre bureau écoute : {key}";
    TROUBLE_PERMISSION = "macOS has not agreed yet: allow TurboCord in System Settings, Privacy & Security, Input Monitoring, then start it again. Until then, the key only works while TurboCord is in front." | "macOS n’a pas encore accepté : autorisez TurboCord dans Réglages Système, Confidentialité et sécurité, Surveillance de l’entrée, puis relancez-le. D’ici là, la touche ne marche que quand TurboCord est devant.";
    TROUBLE_KEY = "The system does not know this key: it only works while TurboCord is in front. Choose another one." | "Le système ne connaît pas cette touche : elle ne marche que quand TurboCord est devant. Choisissez-en une autre.";
    TROUBLE_DESKTOP = "Your desktop does not offer it, or refused: the key only works while TurboCord is in front." | "Votre bureau ne le propose pas, ou a refusé : la touche ne marche que quand TurboCord est devant.";

    CLEANING = "Cleaning" | "Nettoyage";
    NOISE = "Remove noise" | "Supprimer le bruit";
    NOISE_DETAIL = "Fans, keyboard, street. Music does not survive it." | "Ventilateurs, clavier, rue. La musique n’y survit pas.";
    ECHO = "Remove echo" | "Supprimer l’écho";
    ECHO_DETAIL = "For the others not to hear themselves through your speakers. Useless with a headset, and it can harm your voice." | "Pour que les autres ne s’entendent pas à travers vos haut-parleurs. Inutile avec un casque, et votre voix peut en souffrir.";
    GAIN = "Adjust my volume by itself" | "Ajuster mon volume automatiquement";
    GAIN_DETAIL = "Louder when you speak softly, and the other way round." | "Plus fort quand vous parlez bas, et inversement.";

    SOUNDS = "Sounds" | "Sons";
    RING = "Ring when someone calls you" | "Sonner quand quelqu’un vous appelle";
    RING_DETAIL = "Never while your status is Do not disturb, nor for a muted conversation." | "Jamais quand votre statut est « Ne pas déranger », ni pour une conversation en sourdine.";
    CUES = "Short sounds of a call" | "Petits sons d’un appel";
    CUES_DETAIL = "When someone joins or leaves, when you mute your microphone, and while nobody answers you." | "Quand quelqu’un arrive ou part, quand vous coupez votre microphone, et tant que personne ne vous répond.";

    AWAKE = "A call is going on" | "Un appel est en cours";
    SPACE = "Space" | "Espace";
    HOME = "Home" | "Début";
    END = "End" | "Fin";
    INSERT = "Insert" | "Inser";
    MENU = "Menu" | "Menu";
    MOUSE_MIDDLE = "Middle mouse button" | "Bouton du milieu de la souris";
    MOUSE_BACK = "Back button of the mouse" | "Bouton Précédent de la souris";
    MOUSE_FORWARD = "Forward button of the mouse" | "Bouton Suivant de la souris";

    ROUTE = "Call: way" | "Appel : chemin";
    ROUND_TRIP = "Call: round trip" | "Appel : aller-retour";
    JITTER = "Call: jitter" | "Appel : gigue";
    LOSS = "Call: lost" | "Appel : perdu";
    INVENTED = "Call: made up" | "Appel : inventé";
    DELAY = "Call: waiting" | "Appel : attente";
    MISSED = "Call: gaps" | "Appel : trous";
    PROCESSOR = "Call: processor" | "Appel : processeur";

    NOTICES = "Works of others" | "Œuvres d’autres auteurs";
    NOTICES_DETAIL = "What TurboCord contains and did not write, with the licences." | "Ce que TurboCord contient et n’a pas écrit, avec les licences.";
    SHOW = "Show" | "Afficher";
    HIDE = "Hide" | "Masquer";
}
