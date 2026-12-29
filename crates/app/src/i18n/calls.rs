use super::texts;

texts! {
    // The state of our call.
    CALL = "Voice call" | "Appel vocal";
    JOINING = "Joining…" | "Connexion…";
    CONNECTED = "Voice connected" | "Voix connectée";
    RECONNECTING = "Reconnecting…" | "Reconnexion…";
    OPEN_CHANNEL = "Show the voice channel" | "Afficher le salon vocal";
    OPEN_CONVERSATION = "Show the conversation" | "Afficher la conversation";
    JOIN = "Join" | "Rejoindre";
    LEAVE = "Leave the call" | "Quitter l’appel";
    JOIN_AGAIN = "Join again" | "Rejoindre";
    EMPTY = "Nobody is here yet" | "Personne pour l’instant";

    MUTE = "Mute" | "Couper le micro";
    UNMUTE = "Unmute" | "Rouvrir le micro";
    DEAFEN = "Deafen" | "Ne plus rien entendre";
    UNDEAFEN = "Undeafen" | "Entendre à nouveau";
    MUTED_FOR_ALL = "A moderator muted you here" | "Un modérateur a coupé votre micro ici";
    DEAFENED_FOR_ALL = "A moderator deafened you here" | "Un modérateur a coupé votre son ici";

    hold(key) = "Hold {key} to talk" | "Maintenez {key} pour parler";
    NO_KEY = "Push to talk is on without a key: choose one in the voice settings, or nobody will hear you." | "« Appuyer pour parler » est activé sans touche : choisissez-en une dans les paramètres de voix, sinon personne ne vous entendra.";
    VOICE_SETTINGS = "Voice settings" | "Paramètres de voix";
    round_trip(ms) = "Round trip: {ms} ms" | "Aller-retour : {ms} ms";
    TUNNEL = "This network blocks the usual way of calls (UDP): the sound takes the one of web pages, with more delay, and videos are lighter." | "Ce réseau bloque le chemin habituel des appels (UDP) : le son prend celui des pages web, avec plus de délai, et les vidéos sont plus légères.";
    PROXY = "This call does not go through your proxy" | "Cet appel ne passe pas par votre proxy";
    PROXY_DETAIL = "Your system has a proxy, and the calls of Discord cannot follow it: Discord’s voice server will see your own address. The others in the call will not." | "Votre système a un proxy, et les appels de Discord ne peuvent pas le suivre : le serveur vocal de Discord verra votre propre adresse. Les autres personnes de l’appel, non.";
    JOIN_ANYWAY = "Join anyway" | "Rejoindre quand même";

    ENCRYPTED = "End-to-end encrypted" | "Chiffré de bout en bout";
    NOT_ENCRYPTED = "Not encrypted end to end" | "Non chiffré de bout en bout";
    CODE_DETAIL = "Read these digits to the others another way than here: if they have the same, nobody else can hear this call." | "Lisez ces chiffres aux autres autrement qu’ici : s’ils ont les mêmes, personne d’autre ne peut entendre cet appel.";
    CODE_LATER = "A code to compare appears here once someone else is in the call." | "Un code à comparer apparaît ici dès qu’une autre personne est dans l’appel.";
    NOT_ENCRYPTED_DETAIL = "Whoever runs this server can hear this call." | "Les responsables de ce serveur peuvent entendre cet appel.";
    COPY_CODE = "Copy the code" | "Copier le code";

    // People.
    SOMEONE = "Someone" | "Quelqu’un";
    SPEAKING = "Speaking" | "Parle";
    MUTED = "Microphone off" | "Micro coupé";
    DEAFENED = "Hears nobody" | "N’entend personne";
    MUTED_BY_MODERATOR = "Muted by a moderator" | "Micro coupé par un modérateur";
    DEAFENED_BY_MODERATOR = "Deafened by a moderator" | "Son coupé par un modérateur";
    MAY_NOT_SPEAK = "Not allowed to speak here" | "N’a pas le droit de parler ici";
    MUTED_HERE = "Muted for you only" | "Muet pour vous seulement";
    UNREADABLE = "Cannot be heard" | "Son illisible";
    UNREADABLE_DETAIL = "Their sound cannot be decrypted. It is being repaired." | "Son impossible à déchiffrer. Réparation en cours.";
    UNLISTED = "Can still hear you, without being in the list of the server" | "Vous entend encore, sans être dans la liste du serveur";
    VOLUME = "User volume" | "Volume";
    RESET_VOLUME = "Back to 100%" | "Revenir à 100 %";
    MUTE_HERE = "Mute for me" | "Rendre muet pour moi";
    SERVER_MUTE = "Mute for everybody" | "Couper son micro pour tous";
    SERVER_DEAFEN = "Keep from hearing" | "L’empêcher d’entendre";
    MOVE_TO = "Move to" | "Déplacer vers";
    DISCONNECT = "Disconnect" | "Déconnecter de l’appel";

    // Private and group calls.
    START = "Start a voice call" | "Lancer un appel vocal";
    CALL_PERSON = "Call" | "Appeler";
    RINGING = "Ringing…" | "Ça sonne…";
    RING = "Ring" | "Faire sonner";
    RING_AGAIN = "Ring again" | "Refaire sonner";
    STOP_RINGING = "Stop ringing" | "Ne plus faire sonner";
    ALONE = "Nobody else is here for now" | "Personne d’autre pour l’instant";
    INCOMING = "Incoming call" | "Appel entrant";
    ANSWER = "Answer" | "Répondre";
    DECLINE = "Decline" | "Refuser";
    already_there(names) = "Incoming call – {names} in it" | "Appel entrant – déjà là : {names}";
    ONE_MORE = "One more call" | "Encore un appel";
    MANY_MORE = "{} more calls" | "Encore {} appels";
    MISSED = "Missed call" | "Appel manqué";
    IN_CALL = "In the call" | "En appel";
    CALL_GOING_ON = "Call in progress" | "Appel en cours";
    CALLS_YOU = "Calling you" | "Vous appelle";
    CALL_BACK = "Call back" | "Rappeler";
    CALL_AGAIN = "Call again" | "Rappeler";

    // Menus and settings.
    JOIN_VOICE = "Join the call" | "Rejoindre l’appel";
    CREATE_VOICE_CHANNEL = "Create a voice channel" | "Créer un salon vocal";
    KIND_VOICE = "Voice" | "Vocal";
    KIND_VOICE_D = "Talk together" | "Parler ensemble";
    USER_LIMIT = "User limit" | "Limite de participants";
    USER_LIMIT_D = "Those who can move members may still come in." | "Ceux qui peuvent déplacer des membres peuvent quand même entrer.";
    NO_LIMIT = "No limit" | "Sans limite";
    BITRATE = "Sound quality" | "Qualité du son";
    BITRATE_D = "More sounds better, and takes more of everybody’s connection." | "Plus élevée, elle prend davantage de la connexion de chacun.";
    kilobits(value) = "{value} kb/s" | "{value} kbit/s";
    CALLS = "Calls" | "Appels";
    TIMER = "Call timer" | "Durée de l’appel";
    TIMER_DETAIL = "Shows how long you have been in the call, above your name." | "Affiche depuis combien de temps vous êtes dans l’appel, au-dessus de votre nom.";
    SHORTCUT_ANSWER = "Answer a call" | "Répondre à un appel";
    SHORTCUT_DECLINE = "Decline a call" | "Refuser un appel";
    SHORTCUT_CALL = "Call in a private conversation" | "Appeler dans une conversation privée";
    SHORTCUT_MUTE = "Mute or unmute" | "Couper ou rouvrir le micro";
    SHORTCUT_DEAFEN = "Deafen or undeafen" | "Couper ou rétablir le son";

    // What went wrong.
    ended(channel, why) = "{channel}: {why}" | "{channel} : {why}";
    AWAY = "This server is not connected for now. Try again in a moment." | "Ce serveur n’est pas connecté pour l’instant. Réessayez dans un moment.";
    STAGE = "TurboCord cannot join stage channels yet." | "TurboCord ne peut pas encore rejoindre les conférences.";
    FORBIDDEN = "You are not allowed to join this channel." | "Vous n’avez pas le droit de rejoindre ce salon.";
    FULL = "This channel is full." | "Ce salon est complet.";
    GONE = "This channel no longer exists, or you cannot see it any more." | "Ce salon n’existe plus, ou vous n’y avez plus accès.";
    NO_ANSWER = "The server did not let you in. It may be full, or have calls turned off." | "Le serveur ne vous a pas fait entrer. Il est peut-être complet, ou n’accepte pas les appels.";
    DISCONNECTED = "A moderator disconnected you." | "Un modérateur vous a déconnecté.";
    ELSEWHERE = "You joined a call from another device." | "Vous avez rejoint un appel depuis un autre appareil.";
    UNENCRYPTED = "The server refused end-to-end encryption, so nothing was sent." | "Le serveur a refusé le chiffrement de bout en bout : rien n’a été envoyé.";
    INCOMPATIBLE = "The calls of this server do not work with TurboCord." | "Les appels de ce serveur ne fonctionnent pas avec TurboCord.";
    refused(code) = "The voice server refused the connection (code {code})." | "Le serveur vocal a refusé la connexion (code {code}).";
    NO_ROUTE = "Sound cannot reach the server: the network blocks it (UDP)." | "Le son ne passe pas jusqu’au serveur : le réseau le bloque (UDP).";
    OVER = "The call is over." | "L’appel est terminé.";
    CANNOT_CALL = "You cannot call here: this person is not a friend and never wrote to you, one of you blocked the other, or this server has calls turned off." | "Impossible d’appeler ici : cette personne ne fait pas partie de vos amis et ne vous a jamais écrit, l’un de vous a bloqué l’autre, ou ce serveur n’accepte pas les appels.";
    NOBODY_CALLED = "You are in the call, but the others could not be called. Try to ring them again in a moment." | "Vous êtes dans l’appel, mais les autres n’ont pas pu être appelés. Refaites sonner dans un moment.";
    LOST = "The connection was lost for too long." | "La connexion a été perdue trop longtemps.";
    microphone(why) = "Microphone: {why}" | "Micro : {why}";
    speakers(why) = "Speakers: {why}" | "Haut-parleurs : {why}";
    NO_DEVICE = "No sound device was found." | "Aucun appareil audio trouvé.";
    DEVICE_REFUSED = "The system refuses access to the sound: see its privacy settings." | "Le système refuse l’accès au son : voyez ses réglages de confidentialité.";
    DEVICE_BUSY = "Another program uses the sound device." | "Un autre programme utilise l’appareil audio.";
    DEVICE_LOST = "The sound device is no longer there." | "L’appareil audio n’est plus là.";
    DEVICE_SILENT = "The sound system does not answer." | "Le système audio ne répond pas.";
    device(why) = "The sound system answered: {why}." | "Le système audio a répondu : {why}.";
}
