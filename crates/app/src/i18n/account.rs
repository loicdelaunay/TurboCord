//! The account on each server: identity, security, privacy.

use super::texts;

texts! {
    MY_ACCOUNT = "My account" | "Mon compte";
    PROFILES = "Profiles" | "Profils";
    PRIVACY = "Content & social" | "Contenu et relations";
    NO_ACCOUNT = "You are not logged in anywhere." | "Vous n’êtes connecté nulle part.";
    DEVICES = "Devices" | "Appareils";

    DISPLAY_NAME = "Display name" | "Nom d’affichage";
    USERNAME = "Username" | "Nom d’utilisateur";
    EMAIL = "E-mail" | "E-mail";
    NO_EMAIL = "You have not added an e-mail address." | "Vous n’avez pas ajouté d’adresse e-mail.";
    REVEAL = "Reveal" | "Afficher";
    HIDE = "Hide" | "Masquer";
    EDIT = "Edit" | "Modifier";
    ADD = "Add" | "Ajouter";
    EDIT_PROFILE = "Edit profile" | "Modifier le profil";
    CHANGE_USERNAME = "Change your username" | "Modifier votre nom d’utilisateur";
    CHANGE_EMAIL = "Change your e-mail address" | "Modifier votre adresse e-mail";
    CURRENT_PASSWORD = "Current password" | "Mot de passe actuel";

    PASSWORD_SECTION = "Password and authentication" | "Mot de passe et authentification";
    CHANGE_PASSWORD = "Change password" | "Changer le mot de passe";
    CHANGE_PASSWORD_D = "Your other devices are logged out." | "Vos autres appareils sont déconnectés.";
    NEW_PASSWORD = "New password, 8 characters or more" | "Nouveau mot de passe, 8 caractères ou plus";
    CONFIRM_PASSWORD = "New password again" | "Nouveau mot de passe, encore une fois";
    PASSWORDS_DIFFER = "The two passwords are not the same." | "Les deux mots de passe ne sont pas identiques.";

    FACTOR = "Authenticator app" | "Application d’authentification";
    FACTOR_OFF = "Protects your account with a code from your phone, on top of your password." | "Protège votre compte avec un code de votre téléphone, en plus de votre mot de passe.";
    FACTOR_ON = "On: a code is asked for at each login and for sensitive actions." | "Activée : un code est demandé à chaque connexion et pour les actions sensibles.";
    ENABLE = "Enable" | "Activer";
    DISABLE = "Disable" | "Désactiver";
    DISABLE_TITLE = "Disable the second factor?" | "Désactiver le second facteur ?";
    DISABLE_TEXT = "Your password alone will open your account." | "Votre mot de passe suffira à ouvrir votre compte.";
    FACTOR_DISABLED = "Second factor disabled" | "Second facteur désactivé";
    ENABLE_TITLE = "Set up an authenticator app" | "Configurer une application d’authentification";
    ENABLE_1 = "Scan this code with an app such as Aegis, Google Authenticator or Authy." | "Scannez ce code avec une application comme Aegis, Google Authenticator ou Authy.";
    ENABLE_KEY = "Or type this key" | "Ou saisissez cette clé";
    ENABLE_CODE = "6-digit code shown by the app" | "Code à 6 chiffres affiché par l’application";
    CODES = "Backup codes" | "Codes de secours";
    CODES_D = "Each one replaces the app once, if you lose your phone." | "Chacun remplace l’application une fois, si vous perdez votre téléphone.";
    NEW_CODES = "Get new codes" | "Obtenir de nouveaux codes";
    NEW_CODES_TEXT = "The former codes stop working." | "Les anciens codes cessent de fonctionner.";
    CODES_TITLE = "Your backup codes" | "Vos codes de secours";
    CODES_TEXT = "Keep them somewhere safe: they are only shown now." | "Conservez-les en lieu sûr : ils ne sont affichés que maintenant.";
    CODES_COPY = "Copy them" | "Les copier";
    CODES_KEPT = "I kept them" | "Je les ai conservés";
    ON_DISCORD = "On Discord’s site" | "Sur le site de Discord";

    REMOVAL = "Account removal" | "Suppression du compte";
    DELETE_ACCOUNT = "Delete account" | "Supprimer le compte";
    delete_account_d(name) = "Deletes your account on {name} for good. Your messages stay, without your name." | "Supprime votre compte sur {name} pour de bon. Vos messages restent, sans votre nom.";
    DELETE_OFFICIAL = "Deleting or disabling a Discord account is done on its site." | "La suppression ou la désactivation d’un compte Discord se fait sur son site.";
    DELETE_TEXT = "You are logged out at once, and nothing can bring the account back. Give or delete the servers you own first." | "Vous êtes déconnecté aussitôt, et rien ne peut rétablir le compte. Donnez ou supprimez d’abord les serveurs que vous possédez.";
    ACCOUNT_DELETED = "Account deleted" | "Compte supprimé";

    // Profiles.
    USER_PROFILE = "User profile" | "Profil utilisateur";
    GUILD_PROFILES = "Per-server profile" | "Profil par serveur";
    AVATAR = "Avatar" | "Avatar";
    CHANGE_AVATAR = "Change the avatar" | "Changer l’avatar";
    BANNER = "Profile banner" | "Bannière du profil";
    ACCENT = "Banner colour" | "Couleur de la bannière";
    PRONOUNS = "Pronouns" | "Pronoms";
    BIO = "About me" | "À propos de moi";
    BIO_HINT = "You can use markdown and links." | "Vous pouvez utiliser le markdown et des liens.";
    PREVIEW = "Preview" | "Aperçu";
    GUILD_NICK = "Server nickname" | "Pseudo sur ce serveur";
    GUILD_AVATAR = "Server avatar" | "Avatar sur ce serveur";
    GUILD_PROFILE_D = "Show yourself differently in each server. What is left empty comes from your profile." | "Montrez-vous différemment dans chaque serveur. Ce qui est laissé vide vient de votre profil.";
    WHICH_GUILD = "Server" | "Serveur";
    NITRO_ONLY = "Discord keeps some of this for Nitro subscribers, and refuses it otherwise." | "Discord réserve une partie de ceci aux abonnés Nitro, et le refuse sinon.";

    // Privacy.
    DM_SECTION = "Direct messages" | "Messages privés";
    DM_DEFAULT = "Allow direct messages from server members" | "Autoriser les messages privés des membres des serveurs";
    DM_DEFAULT_D = "For the servers you join from now on. Friends can always write to you." | "Pour les serveurs que vous rejoindrez. Vos amis peuvent toujours vous écrire.";
    DM_EXISTING_TITLE = "Also change the servers you are in?" | "Changer aussi les serveurs où vous êtes ?";
    DM_EXISTING_TEXT = "Otherwise, only the servers you join from now on are concerned." | "Sinon, seuls les serveurs que vous rejoindrez sont concernés.";
    DM_EXISTING = "Change them too" | "Les changer aussi";
    DM_GUILDS = "Server by server" | "Serveur par serveur";
    REQUESTS_SECTION = "Friend requests" | "Demandes d’ami";
    FROM_ALL = "Everyone" | "Tout le monde";
    FROM_FRIENDS = "Friends of friends" | "Amis d’amis";
    FROM_GUILDS = "Server members" | "Membres des serveurs";
    BLOCKED_SECTION = "Blocked accounts" | "Comptes bloqués";
    BLOCKED_D = "Their messages are hidden, and they cannot write to you or add you as a friend." | "Leurs messages sont masqués, et ces personnes ne peuvent ni vous écrire ni vous ajouter en ami.";
    NOBODY_BLOCKED = "You have not blocked anyone." | "Vous n’avez bloqué personne.";
    MORE_OFFICIAL = "Filters of sensitive content, use of your data and other choices are on Discord’s site." | "Les filtres de contenu sensible, l’usage de vos données et d’autres choix sont sur le site de Discord.";

    // Devices.
    DEVICES_INTRO = "Everywhere your account is logged in. Log out those you do not recognise, then change your password." | "Partout où votre compte est connecté. Déconnectez les appareils inconnus, puis changez votre mot de passe.";
    THIS_DEVICE = "This device" | "Cet appareil";
    last_used(when) = "Last used {when}" | "Dernière utilisation {when}";
    LOG_OUT_DEVICE = "Log out" | "Déconnecter";
    LOG_OUT_OTHERS = "Log out all other devices" | "Déconnecter tous les autres appareils";
    LOG_OUT_TEXT = "Your password confirms that it is you." | "Votre mot de passe confirme que c’est bien vous.";
    DEVICES_OUT = "Devices logged out" | "Appareils déconnectés";
    UNKNOWN_DEVICE = "Unknown device" | "Appareil inconnu";

    // Invitations to a server, for its administrators.
    SERVER_INVITES = "Invitations to the server" | "Invitations au serveur";
    server_invites_d(name) = "{name} only accepts new accounts with an invitation. Those you create here let one person open an account, for a week." | "{name} n’accepte de nouveaux comptes que sur invitation. Celles que vous créez ici permettent à une personne d’ouvrir un compte, pendant une semaine.";
    NEW_SERVER_INVITE = "New invitation" | "Nouvelle invitation";

    // Status.
    STATUS_TITLE = "Set a custom status" | "Définir un statut personnalisé";
    STATUS_FIELD = "What are you up to?" | "Que faites-vous ?";
    STATUS_EMOJI = "Choose an emoji" | "Choisir un émoji";
    CLEAR_AFTER = "Clear after" | "Effacer après";
    DONT_CLEAR = "Don’t clear" | "Ne pas effacer";
    TODAY = "Today" | "Aujourd’hui";
    THIRTY_MINUTES = "30 minutes" | "30 minutes";
    ONE_HOUR = "1 hour" | "1 heure";
    FOUR_HOURS = "4 hours" | "4 heures";
}
