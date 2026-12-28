use super::{Lang, Text, plural, texts};

texts! {
    PINS = "Pinned messages" | "Messages épinglés";
    NO_PINS = "No pinned message" | "Aucun message épinglé";
    NO_PINS_DETAIL = "Pin what everyone should be able to find again." | "Épinglez ce que tout le monde doit pouvoir retrouver.";

    THREADS = "Threads" | "Fils";
    NO_THREADS = "No active thread" | "Aucun fil actif";
    NO_THREADS_DETAIL = "A thread keeps a discussion apart from the channel." | "Un fil garde une discussion à part du salon.";
    CREATE_THREAD = "Create thread" | "Créer un fil";

    INBOX = "Inbox" | "Boîte de réception";
    MARK_ALL_READ = "Mark everything as read" | "Tout marquer comme lu";
    NOTHING_NEW = "You are all caught up" | "Vous êtes à jour";
    NOTHING_NEW_DETAIL = "Unread channels and mentions show up here." | "Les salons non lus et les mentions apparaissent ici.";

    SEARCH = "Search messages" | "Rechercher des messages";
    SEARCH_IDLE = "Type some words, then Enter" | "Écrivez quelques mots, puis Entrée";

    member_since(date) = "Member since {date}" | "Membre depuis le {date}";
    account_since(date) = "Account created on {date}" | "Compte créé le {date}";
    ABOUT = "About me" | "À propos";
    ROLES = "Roles" | "Rôles";
    MESSAGE = "Message" | "Message";
    EDIT_PROFILE = "Edit profile" | "Modifier le profil";

    SAVE = "Save" | "Enregistrer";
    OPEN_ORIGINAL = "Open in the browser" | "Ouvrir dans le navigateur";
    PREVIOUS = "Previous" | "Précédente";
    NEXT = "Next" | "Suivante";
}

pub fn unread(lang: Lang, count: u64) -> String {
    const ONE: Text = Text { en: "{} unread channel", fr: "{} salon non lu" };
    const MANY: Text = Text { en: "{} unread channels", fr: "{} salons non lus" };
    plural(lang, count, ONE, MANY)
}
