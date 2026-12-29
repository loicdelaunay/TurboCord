use super::texts;

texts! {
    WELCOME = "Welcome to TurboCord" | "Bienvenue dans TurboCord";
    WELCOME_DETAIL = "Choose where to connect. You can add others later." | "Choisissez où vous connecter. Vous pourrez en ajouter d’autres.";
    ADD = "Add an account" | "Ajouter un compte";
    DISCORD = "Discord" | "Discord";
    DISCORD_DETAIL = "With the account you already have." | "Avec le compte que vous avez déjà.";
    SERVER = "Another server" | "Un autre serveur";
    SERVER_DETAIL = "A TurboCord or Spacebar server, by its address." | "Un serveur TurboCord ou Spacebar, par son adresse.";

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
    PASSWORD_METHOD = "Password" | "Mot de passe";
    QR_METHOD = "QR code" | "QR code";
    TOKEN_METHOD = "Token" | "Jeton";
    LOGIN = "E-mail or phone number" | "E-mail ou numéro de téléphone";
    LOGIN_NAME = "Username or e-mail" | "Nom d’utilisateur ou e-mail";
    PASSWORD = "Password" | "Mot de passe";
    LOG_IN = "Log in" | "Se connecter";
    TOKEN = "Account token" | "Jeton du compte";
    TOKEN_DETAIL = "For those who already have it. It opens your whole account: never give it to anyone." | "Pour ceux qui l’ont déjà. Il ouvre tout votre compte : ne le donnez à personne.";
    NO_ACCOUNT = "No account there yet?" | "Pas encore de compte là-bas ?";
    CREATE_ACCOUNT = "Create one" | "En créer un";
    HAVE_ACCOUNT = "Already have an account?" | "Vous avez déjà un compte ?";

    QR_DETAIL = "In the Discord app on your phone: Settings, then Scan QR code. The code is renewed by itself." | "Dans l’application Discord de votre téléphone : Paramètres, puis Scanner le QR code. Le code se renouvelle tout seul.";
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
