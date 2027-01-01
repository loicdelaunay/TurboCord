use super::texts;

texts! {
    TITLE = "Settings" | "Paramètres";
    ACCOUNT_SECTION = "Accounts" | "Comptes";
    APP_SECTION = "Application" | "Application";
    ACCOUNTS = "Accounts and servers" | "Comptes et serveurs";
    APPEARANCE = "Appearance" | "Apparence";
    CHAT = "Chat" | "Discussion";
    LANGUAGE = "Language" | "Langue";
    ADVANCED = "Advanced" | "Avancé";
    ABOUT = "About" | "À propos";

    ADD_ACCOUNT = "Add an account or a server" | "Ajouter un compte ou un serveur";
    CONNECTED = "Connected" | "Connecté";
    CONNECTING = "Connecting…" | "Connexion…";
    OFFLINE = "Offline" | "Hors ligne";
    LOGGED_OUT = "Logged out" | "Déconnecté";
    LOG_IN = "Log in" | "Se connecter";
    CONNECT = "Connect" | "Se connecter";
    DISCONNECT = "Go offline" | "Se mettre hors ligne";
    LOG_OUT = "Log out" | "Se déconnecter";
    REMOVE = "Remove" | "Retirer";
    RENAME = "Rename" | "Renommer";
    INSTANCE_NAME = "Name shown here" | "Nom affiché ici";
    log_out_title(name) = "Log out of {name}?" | "Se déconnecter de {name} ?";
    LOG_OUT_TEXT = "The session of this device is closed. The account stays in the list." | "La session de cet appareil est fermée. Le compte reste dans la liste.";
    remove_title(name) = "Remove {name}?" | "Retirer {name} ?";
    REMOVE_TEXT = "TurboCord logs out and forgets this account, its tabs and its drafts. Nothing is deleted on the server." | "TurboCord se déconnecte et oublie ce compte, ses onglets et ses brouillons. Rien n’est supprimé sur le serveur.";

    THEME = "Theme" | "Thème";
    MODE = "Light or dark" | "Clair ou sombre";
    MODE_SYSTEM = "System" | "Système";
    MODE_LIGHT = "Light" | "Clair";
    MODE_DARK = "Dark" | "Sombre";
    DENSITY = "Density" | "Densité";
    DENSITY_DETAIL = "How much fits on the screen." | "La quantité de choses à l’écran.";
    CARD = "Graphics card" | "Carte graphique";
    CARD_DETAIL = "For this application only. Counts from its next start." | "Pour cette application seulement. Compte à partir de son prochain démarrage.";
    card_in_use(name) = "In use: {name}" | "Utilisée : {name}";
    CARD_AUTOMATIC = "Automatic" | "Automatique";
    CARD_SAVING = "Saves power" | "Économe";
    CARD_FAST = "Fastest" | "La plus rapide";
    CARD_NEXT_START = "TurboCord will use it from its next start" | "TurboCord l’utilisera à partir de son prochain démarrage";
    CARD_FAILED = "Windows did not keep this choice" | "Windows n’a pas gardé ce choix";
    SYSTEM_BAR = "Title bar of the system" | "Barre de titre du système";
    SYSTEM_BAR_DETAIL = "Otherwise the tabs take its place. Applies the next time the window opens." | "Sinon, les onglets prennent sa place. S’applique à la prochaine ouverture de la fenêtre.";
    SUPER_COMPACT = "Super compact" | "Ultra-compact";
    COMPACT = "Compact" | "Compact";
    NORMAL = "Normal" | "Normal";
    LARGE = "Large" | "Grand";
    ZOOM = "Zoom" | "Zoom";
    ANIMATIONS = "Animated pictures" | "Images animées";
    ALWAYS = "Always" | "Toujours";
    ON_HOVER = "On hover" | "Au survol";
    NEVER = "Never" | "Jamais";

    SEND_TYPING = "Tell others when I am typing" | "Dire aux autres quand j’écris";
    SHOW_MEMBERS = "Show the member list" | "Afficher la liste des membres";

    LANGUAGE_DETAIL = "Messages from servers change at the next connection." | "Les messages des serveurs changent à la prochaine connexion.";
    LANGUAGE_SYSTEM = "System" | "Système";

    DEVELOPER = "Developer mode" | "Mode développeur";
    DEVELOPER_DETAIL = "Adds identifiers to the menus and writes a log file. Never your tokens." | "Ajoute les identifiants aux menus et écrit un fichier journal. Jamais vos jetons.";
    DATA_FOLDER = "Data folder" | "Dossier des données";
    OPEN_FOLDER = "Open" | "Ouvrir";

    ABOUT_TEXT = "A light client for Discord and compatible servers, made by its community. It is not affiliated with Discord." | "Un client léger pour Discord et les serveurs compatibles, fait par sa communauté. Il n’est pas affilié à Discord.";
    version(number) = "Version {number}" | "Version {number}";
    LICENCE = "Free software, GPL-3.0" | "Logiciel libre, GPL-3.0";
    SOURCE = "Source code" | "Code source";
}
