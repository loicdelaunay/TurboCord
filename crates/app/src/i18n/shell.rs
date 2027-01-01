use super::{Lang, Text, plural, texts};

texts! {
    DIRECT_MESSAGES = "Direct messages" | "Messages privés";
    READ_ALL = "Mark everything as read" | "Tout marquer comme lu";
    ALL_READ = "Everything is marked as read." | "Tout est marqué comme lu.";
    ALREADY_TOLD = "Too late: your servers already know." | "Trop tard : vos serveurs le savent déjà.";
    ADD_SERVER = "Add a server" | "Ajouter un serveur";
    DISCOVER = "Discover servers" | "Découvrir des serveurs";
    unavailable(name) = "{name} (temporarily unavailable)" | "{name} (momentanément indisponible)";
    folder(names) = "Folder: {names}" | "Dossier : {names}";

    FIND = "Find a conversation" | "Rechercher une conversation";
    FRIENDS = "Friends" | "Amis";
    CLOSE_CONVERSATION = "Close the conversation" | "Fermer la conversation";
    INVITE = "Invite people" | "Inviter des gens";
    EDIT_CHANNEL = "Channel settings" | "Paramètres du salon";
    NO_CONVERSATION = "No conversation yet" | "Aucune conversation pour l’instant";
    NO_CHANNEL = "No channel here" | "Aucun salon ici";
    NO_CHANNEL_DETAIL = "This server has no text channel that you can see." | "Ce serveur n’a aucun salon textuel visible pour vous.";

    SETTINGS = "Settings" | "Paramètres";
    STATUS = "Change your status" | "Changer de statut";
    ONLINE = "Online" | "En ligne";
    IDLE = "Idle" | "Inactif";
    DND = "Do not disturb" | "Ne pas déranger";
    INVISIBLE = "Invisible" | "Invisible";
    OFFLINE = "Offline" | "Hors ligne";

    THREADS = "Threads" | "Fils";
    NOTIFICATIONS = "Notification settings" | "Notifications";
    PINS = "Pinned messages" | "Messages épinglés";
    SHOW_MEMBERS = "Show member list" | "Afficher les membres";
    HIDE_MEMBERS = "Hide member list" | "Masquer les membres";
    SEARCH = "Search" | "Rechercher";
    INBOX = "Inbox" | "Boîte de réception";
    BACK = "Go back" | "Page précédente";
    FORWARD = "Go forward" | "Page suivante";
    playing(name) = "Playing {name}" | "Joue à {name}";
    GAME = "Show the game I am playing" | "Afficher le jeu auquel je joue";
    HIDE_GAME = "Hide the game I am playing" | "Masquer le jeu auquel je joue";
    SHOW_GAME = "Show the game I am playing again" | "Réafficher le jeu auquel je joue";
    GAME_SHOWN = "The others see what you are playing" | "Les autres voient à quoi vous jouez";
    GAME_HIDDEN = "The others no longer see what you are playing" | "Les autres ne voient plus à quoi vous jouez";
    SHOW_VOICE_CHAT = "Show the messages of this channel" | "Afficher les messages de ce salon";
    HIDE_VOICE_CHAT = "Hide the messages of this channel" | "Masquer les messages de ce salon";
    REDUCE_MEMBERS = "Show only the avatars" | "N’afficher que les avatars";
    WHOLE_MEMBERS = "Show names again" | "Réafficher les noms";
    EDGE = "Drag to resize, double-click for the usual width" | "Glisser pour redimensionner, double-cliquer pour la largeur habituelle";
    MINIMIZE = "Minimize" | "Réduire";
    MAXIMIZE = "Maximize" | "Agrandir";
    RESTORE = "Restore" | "Restaurer";
    CLOSE = "Close" | "Fermer";
    DIVIDER = "Drag to resize, double-click to share equally" | "Glisser pour redimensionner, double-cliquer pour égaliser";
    NO_ROOM = "The window has no room for another pane." | "La fenêtre n’a pas la place pour un autre volet.";
    too_many_panes(count) = "{count} panes at most." | "{count} volets au maximum.";
    OPEN_MENU = "Channels and servers" | "Salons et serveurs";

    MEMBERS_ONLINE = "Online" | "En ligne";
    MEMBERS_OFFLINE = "Offline" | "Hors ligne";
    NO_MEMBERS = "Nobody is listed here" | "Personne à lister ici";
    MEMBERS = "Members" | "Membres";
    group(name, count) = "{name} — {count}" | "{name} — {count}";
    OWNER = "Server owner" | "Propriétaire du serveur";
    APP_TAG = "APP" | "APPLI";

    connecting(name) = "Connecting to {name}…" | "Connexion à {name}…";
    waiting(name) = "{name} cannot be reached. TurboCord keeps trying." | "{name} est injoignable. TurboCord réessaie tout seul.";
    logged_out(name) = "You are logged out of {name}." | "Vous êtes déconnecté de {name}.";
    disconnected(name) = "{name} is offline because you asked for it." | "{name} est hors ligne à votre demande.";
    refused(name) = "{name} closed the connection and does not want this client back." | "{name} a fermé la connexion et refuse de la rouvrir.";
    too_many(name) = "{name} is open on too many devices." | "{name} est ouvert sur trop d’appareils.";
    LOG_IN = "Log in" | "Se connecter";
    RECONNECT = "Connect" | "Se reconnecter";
    TRY_NOW = "Try now" | "Réessayer";
    KEYRING = "No system keyring was found: you will have to log in again at the next start." | "Aucun trousseau système trouvé : il faudra vous reconnecter au prochain démarrage.";
}

pub fn members(lang: Lang, count: u64) -> String {
    const ONE: Text = Text { en: "{} member", fr: "{} membre" };
    const MANY: Text = Text { en: "{} members", fr: "{} membres" };
    plural(lang, count, ONE, MANY)
}

pub fn status(status: turbocord_model::Status, lang: Lang) -> &'static str {
    use turbocord_model::Status;
    match status {
        Status::Online => ONLINE,
        Status::Idle => IDLE,
        Status::Dnd => DND,
        Status::Invisible => INVISIBLE,
        Status::Offline => OFFLINE,
    }
    .get(lang)
}
