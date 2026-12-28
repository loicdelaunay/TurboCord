use super::{Lang, Text, plural, texts};

texts! {
    EDITED = "(edited)" | "(modifié)";
    ATTACHMENT_ONLY = "Click to see the attachment" | "Cliquez pour voir la pièce jointe";
    STICKER_ONLY = "Sticker" | "Autocollant";
    FORWARDED = "Forwarded" | "Transféré";
    ONLY_YOU = "Only you can see this" | "Vous seul voyez ce message";
    DISMISS = "Dismiss" | "Masquer";
    BLOCKED = "Message from someone you blocked" | "Message d’une personne que vous avez bloquée";
    SHOW = "Show" | "Afficher";
    LOTTIE = "Animated sticker, which TurboCord cannot draw" | "Autocollant animé que TurboCord ne sait pas dessiner";
    poll_ends(when) = "Ends {when}" | "Se termine {when}";
    VOICE_MESSAGE = "Voice message" | "Message vocal";

    welcome(name) = "Welcome to #{name}!" | "Bienvenue dans #{name} !";
    WELCOME_DETAIL = "This is the start of the channel." | "C’est le début du salon.";
    WELCOME_THREAD = "This is the start of the thread." | "C’est le début du fil.";
    welcome_dm(name) = "This is the start of your conversation with {name}." | "C’est le début de votre conversation avec {name}.";
    CANNOT_LOAD = "The messages could not be loaded." | "Les messages n’ont pas pu être chargés.";
    CANNOT_READ = "You are not allowed to read this channel." | "Vous n’avez pas le droit de lire ce salon.";
    OLDER = "You are reading older messages" | "Vous lisez d’anciens messages";
    TO_PRESENT = "Jump to present" | "Revenir au présent";
    MARK_READ = "Mark as read" | "Marquer comme lu";
    new_since(count, date) = "{count} since {date}" | "{count} depuis le {date}";

    placeholder(name) = "Message #{name}" | "Envoyer un message dans #{name}";
    placeholder_thread(name) = "Message “{name}”" | "Envoyer un message dans « {name} »";
    placeholder_dm(name) = "Message @{name}" | "Envoyer un message à @{name}";
    BLOCKED_PERMISSION = "You are not allowed to write in this channel." | "Vous n’avez pas le droit d’écrire dans ce salon.";
    blocked_timeout(date) = "You are in time-out until {date}." | "Vous êtes exclu temporairement jusqu’au {date}.";
    BLOCKED_ARCHIVED = "This thread is closed." | "Ce fil est fermé.";
    BLOCKED_USER = "You blocked this person: unblock them to write." | "Vous avez bloqué cette personne : débloquez-la pour lui écrire.";
    BLOCKED_LOGGED_OUT = "Log in again to write here." | "Reconnectez-vous pour écrire ici.";
    slow_mode(interval) = "Slow mode: {interval}" | "Mode lent : {interval}";
    slow_wait(left) = "Slow mode: wait {left}" | "Mode lent : attendez {left}";
    typing_one(a) = "{a} is typing…" | "{a} écrit…";
    typing_two(a, b) = "{a} and {b} are typing…" | "{a} et {b} écrivent…";
    typing_three(a, b, c) = "{a}, {b} and {c} are typing…" | "{a}, {b} et {c} écrivent…";
    TYPING_MANY = "Several people are typing…" | "Plusieurs personnes écrivent…";
    TOO_BIG = "Too big for this server" | "Trop gros pour ce serveur";

    FAILED_NETWORK = "the server cannot be reached" | "le serveur est injoignable";
    FAILED_FORBIDDEN = "you are not allowed to write or send files here" | "vous n’avez pas le droit d’écrire ou d’envoyer des fichiers ici";
    FAILED_PRIVATE = "this person does not accept your private messages" | "cette personne n’accepte pas vos messages privés";
    failed_soon(delay) = "slow mode: try again in {delay}" | "mode lent : réessayez dans {delay}";
    FAILED_SOON = "too many messages, try again in a moment" | "trop de messages, réessayez dans un instant";
    FAILED_CAPTCHA = "the server asks for a CAPTCHA: write it from the official client" | "le serveur demande un CAPTCHA : écrivez-le depuis le client officiel";
    FAILED_LARGE = "the files are too big" | "les fichiers sont trop gros";
    FAILED_FILE = "a file could not be read" | "un fichier n’a pas pu être lu";
    FAILED_LOGGED_OUT = "you are logged out" | "vous êtes déconnecté";

    SAVED_FILE = "File saved" | "Fichier enregistré";
    DOWNLOAD_FAILED = "The download failed." | "Le téléchargement a échoué.";
}

pub fn new_messages(lang: Lang, count: u64) -> String {
    const ONE: Text = Text { en: "{} new message", fr: "{} nouveau message" };
    const MANY: Text = Text { en: "{} new messages", fr: "{} nouveaux messages" };
    plural(lang, count, ONE, MANY)
}

pub fn thread_messages(lang: Lang, count: u64) -> String {
    const ONE: Text = Text { en: "{} message", fr: "{} message" };
    const MANY: Text = Text { en: "{} messages", fr: "{} messages" };
    plural(lang, count, ONE, MANY)
}
