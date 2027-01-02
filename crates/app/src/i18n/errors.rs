use super::texts;

texts! {
    UNKNOWN_INSTANCE = "This server is no longer in the list." | "Ce serveur n’est plus dans la liste.";
    LOGGED_OUT = "You are logged out of this server." | "Vous êtes déconnecté de ce serveur.";
    NOT_FOUND = "This no longer exists, or you cannot see it." | "Cela n’existe plus, ou vous n’y avez pas accès.";
    SECRETS = "The system keyring refused to store the secret." | "Le trousseau du système a refusé d’enregistrer le secret.";
    IO = "The file could not be read or written." | "Le fichier n’a pas pu être lu ou écrit.";
    INTERRUPTED = "The application is closing." | "L’application se ferme.";
    UNAUTHORIZED = "The server refused this session. Log in again." | "Le serveur a refusé cette session. Reconnectez-vous.";
    CAPTCHA = "The server asks for a CAPTCHA, which TurboCord never answers for you. Do this once in the official client, or use another way to log in." | "Le serveur demande un CAPTCHA, auquel TurboCord ne répond jamais à votre place. Faites-le une fois dans le client officiel, ou connectez-vous d’une autre façon.";
    LOGIN_REFUSED = "The server refuses this connection. Try again later, or in another way." | "Le serveur refuse cette connexion. Réessayez plus tard, ou d’une autre façon.";
    CAPTCHA_ACTION = "The server asks for a CAPTCHA. Do this in the official client." | "Le serveur demande un CAPTCHA. Faites cette action dans le client officiel.";
    MFA = "The server asks for your second factor for this action." | "Le serveur demande votre second facteur pour cette action.";
    SUSPENDED = "This account is suspended." | "Ce compte est suspendu.";
    CONFIRM_BY_EMAIL = "New place? The server sent you an e-mail: follow its link, then log in again." | "Nouvel endroit ? Le serveur vous a envoyé un e-mail : suivez son lien, puis reconnectez-vous.";
    RATE_LIMITED = "Too many attempts. Wait a little and try again." | "Trop de tentatives. Patientez un peu et réessayez.";
    rate_limited(delay) = "Too many attempts. Try again in {delay}." | "Trop de tentatives. Réessayez dans {delay}.";
    INDEXING = "The server is still preparing its search. Try again in a moment." | "Le serveur prépare encore sa recherche. Réessayez dans un instant.";
    FORBIDDEN = "You are not allowed to do this." | "Vous n’avez pas le droit de faire cela.";
    BANNED = "You are banned from this server." | "Vous êtes banni de ce serveur.";
    OWNS_GUILDS = "You still own servers: transfer or delete them first." | "Vous possédez encore des serveurs : transférez-les ou supprimez-les d’abord.";
    NO_MESSAGES = "This person does not accept your messages." | "Cette personne n’accepte pas vos messages.";
    NOT_VERIFIED = "This server asks newcomers to wait a few minutes before writing." | "Ce serveur demande aux nouveaux venus d’attendre quelques minutes avant d’écrire.";
    TOO_MANY = "The limit of the server is reached: remove something first." | "La limite du serveur est atteinte : retirez d’abord quelque chose.";
    server(message) = "The server answered: {message}" | "Le serveur a répondu : {message}";
    SERVER_DOWN = "The server has a problem. Try again later." | "Le serveur rencontre un problème. Réessayez plus tard.";
    NETWORK = "The server cannot be reached. Check your connection." | "Le serveur est injoignable. Vérifiez votre connexion.";
    TIMEOUT = "The server takes too long to answer." | "Le serveur met trop de temps à répondre.";
    UNEXPECTED = "The server sent something unexpected." | "Le serveur a envoyé une réponse inattendue.";
    INVALID_ADDRESS = "This is not a server address." | "Ce n’est pas une adresse de serveur.";
    INSECURE = "This public server has no encryption (https), so TurboCord does not connect to it." | "Ce serveur public n’est pas chiffré (https), TurboCord ne s’y connecte donc pas.";
    NOT_COMPATIBLE = "No compatible server at this address." | "Aucun serveur compatible à cette adresse.";
    INVALID_TOKEN = "This does not look like a token." | "Cela ne ressemble pas à un jeton.";
    INVALID_IMAGE = "Only PNG, JPEG, GIF and WebP images are accepted." | "Seules les images PNG, JPEG, GIF et WebP sont acceptées.";
    UNSUPPORTED = "This server does not offer this." | "Ce serveur ne propose pas cela.";
    FILE = "The file cannot be read." | "Le fichier ne peut pas être lu.";
    SAVE_FAILED = "Your settings could not be saved. Is the disk full?" | "Vos réglages n’ont pas pu être enregistrés. Le disque est-il plein ?";

    WRONG_LOGIN = "Wrong name or password." | "Nom ou mot de passe incorrect.";
    WRONG_CODE = "Wrong code." | "Code incorrect.";
    WRONG_INVITE = "This invitation is not valid, or no longer is." | "Cette invitation n’est pas valable, ou ne l’est plus.";
    NAME_TAKEN = "This name is already taken." | "Ce nom est déjà pris.";
    NAME_INVALID = "This name cannot be used: 2 to 32 lowercase letters, digits, dots and underscores." | "Ce nom ne convient pas : 2 à 32 lettres minuscules, chiffres, points et tirets bas.";
    PASSWORD_LENGTH = "The password must have 8 to 128 characters." | "Le mot de passe doit avoir entre 8 et 128 caractères.";
    REQUIRED = "This field is required." | "Ce champ est obligatoire.";
    EMAIL_TAKEN = "This e-mail address is already used." | "Cette adresse e-mail est déjà utilisée.";
}
