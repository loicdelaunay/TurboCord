use super::texts;

texts! {
    WELCOME = "Welcome to TurboCord" | "Bienvenue dans TurboCord";
    WELCOME_DETAIL = "Log in with your Discord account." | "Connectez-vous avec votre compte Discord.";
    SERVER = "Connect to another server" | "Se connecter à un autre serveur";

    WARNING_TITLE = "Before you connect to Discord" | "Avant de vous connecter à Discord";
    WARNING_1 = "TurboCord is not made, approved or supported by Discord." | "TurboCord n’est ni fait, ni approuvé, ni pris en charge par Discord.";
    WARNING_2 = "Discord’s terms do not allow other clients with a personal account. Discord may suspend yours, even if you do nothing wrong." | "Les conditions de Discord n’autorisent pas d’autres clients avec un compte personnel. Discord peut suspendre le vôtre, même si vous ne faites rien de mal.";
    WARNING_3 = "TurboCord does not hide: it tells Discord its name, only acts when you do, and never answers a CAPTCHA for you." | "TurboCord ne se cache pas : il donne son nom à Discord, n’agit que lorsque vous agissez et ne répond jamais à un CAPTCHA à votre place.";
    WARNING_4 = "Your password goes to Discord only. The session key stays in the keyring of your system." | "Votre mot de passe ne va qu’à Discord. La clé de session reste dans le trousseau de votre système.";
    WARNING_ACCEPT = "I understand the risk and want to go on" | "Je comprends le risque et je veux continuer";

    ADDRESS_TITLE = "Which server?" | "Quel serveur ?";
    ADDRESS = "Address" | "Adresse";
    ADDRESS_HINT = "chat.example.org" | "chat.exemple.fr";
    ADDRESS_DETAIL = "Whoever runs the server gives you its address." | "La personne qui gère le serveur vous donne son adresse.";
    FIND = "Find" | "Trouver";

    hosted_at(host) = "Address of the server: {host}" | "Adresse du serveur : {host}";
    log_in_to(name) = "Log in to {name}" | "Se connecter à {name}";
    FORGOTTEN = "Forgot your password?" | "Mot de passe oublié ?";
    USE_PAGE = "Use the page of Discord" | "Utiliser la page de Discord";
    PAGE_DETAIL = "This is the page of Discord itself. TurboCord only keeps the session you open there." | "C’est la page de Discord elle-même. TurboCord ne garde que la session que vous y ouvrez.";
    PAGE_MISSING = "The browser of the system is missing. On Windows, install Microsoft Edge WebView2, then try again." | "Le navigateur du système est introuvable. Sous Windows, installez Microsoft Edge WebView2, puis réessayez.";
    USE_TOKEN = "Log in with a token" | "Se connecter avec un jeton";
    USE_PASSWORD = "Log in with a password" | "Se connecter avec un mot de passe";
    LOGIN = "E-mail or phone number" | "E-mail ou numéro de téléphone";
    LOGIN_NAME = "Username or e-mail" | "Nom d’utilisateur ou e-mail";
    PASSWORD = "Password" | "Mot de passe";
    LOG_IN = "Log in" | "Se connecter";
    TOKEN = "Account token" | "Jeton du compte";
    TOKEN_DETAIL = "For those who already have it. It opens your whole account: never give it to anyone." | "Pour ceux qui l’ont déjà. Il ouvre tout votre compte : ne le donnez à personne.";
    NO_ACCOUNT = "No account yet?" | "Pas encore de compte ?";
    CREATE_ACCOUNT = "Create one" | "En créer un";
    HAVE_ACCOUNT = "Already have an account?" | "Vous avez déjà un compte ?";

    QR_TITLE = "Log in with your phone" | "Se connecter avec le téléphone";
    QR_DETAIL = "Scan this from the Discord app: Settings, then Scan QR code." | "Scannez ce code depuis l’application Discord : Paramètres, puis Scanner le QR code.";
    QR_SHOW = "Show the code" | "Afficher le code";
    QR_FAILED = "The code could not be made." | "Le code n’a pas pu être créé.";
    CAPTCHA_QR = "Discord wants proof that you are not a robot, which TurboCord never answers for you. Scan the QR code with your phone instead." | "Discord veut vérifier que vous n’êtes pas un robot, et TurboCord n’y répond jamais à votre place. Scannez plutôt le QR code avec votre téléphone.";
    QR_WAITING = "Preparing the code…" | "Préparation du code…";
    qr_scanned(name) = "Confirm on your phone, {name}." | "Confirmez sur votre téléphone, {name}.";
    QR_CANCELLED = "Refused on the phone." | "Refusé sur le téléphone.";
    QR_EXPIRED = "The code has expired." | "Le code a expiré.";
    QR_AGAIN = "New code" | "Nouveau code";

    MFA_TITLE = "Second factor" | "Second facteur";
    MFA_TOTP = "Authenticator app" | "Application d’authentification";
    MFA_SMS = "Text message" | "SMS";
    MFA_BACKUP = "Backup code" | "Code de secours";
    MFA_CODE = "Code" | "Code";
    MFA_SEND = "Send me a code" | "M’envoyer un code";
    mfa_sent(number) = "Code sent to {number}" | "Code envoyé au {number}";
    MFA_KEY_ONLY = "This account only accepts a security key, which TurboCord cannot use yet. Add an authenticator app to it, or log in by QR code." | "Ce compte n’accepte qu’une clé de sécurité, que TurboCord ne sait pas encore utiliser. Ajoutez-lui une application d’authentification, ou connectez-vous par QR code.";
    VERIFY = "Verify" | "Vérifier";

    register_on(name) = "Create an account on {name}" | "Créer un compte sur {name}";
    USERNAME = "Username" | "Nom d’utilisateur";
    INVITE = "Invitation" | "Invitation";
    INVITE_DETAIL = "The code or the link you received." | "Le code ou le lien que vous avez reçu.";
    NEW_PASSWORD = "Password, 8 characters or more" | "Mot de passe, 8 caractères ou plus";
    REGISTER = "Create the account" | "Créer le compte";
}
