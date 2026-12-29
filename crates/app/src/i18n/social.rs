use super::{Lang, Text, plural, texts};

texts! {
    SEE_AVATAR = "See the avatar" | "Voir l’avatar";
    SEE_BANNER = "See the banner" | "Voir la bannière";
    FULL_PROFILE = "View full profile" | "Voir le profil complet";
    ABOUT = "About" | "À propos";
    MUTUAL_GUILDS = "Mutual servers" | "Serveurs communs";
    MUTUAL_FRIENDS = "Mutual friends" | "Amis communs";
    NO_MUTUAL_GUILD = "No server in common" | "Aucun serveur en commun";
    NO_MUTUAL_FRIEND = "No friend in common" | "Aucun ami en commun";
    CONNECTIONS = "Connections" | "Connexions";
    NOTE = "Note, only visible to you" | "Note, visible par vous seul";
    NOTE_HINT = "Click to add a note" | "Cliquez pour ajouter une note";
    MEMBER_SINCE = "Member since" | "Membre depuis";
    on_discord(date) = "{date} (account)" | "{date} (compte)";
    on_guild(date) = "{date} (this server)" | "{date} (ce serveur)";
    write_to(name) = "Message @{name}" | "Écrire à @{name}";
    FRIEND_SINCE = "Friends since" | "Amis depuis";
    COPY_NAME = "Copy username" | "Copier le nom d’utilisateur";

    FRIEND_NICKNAME = "Friend nickname" | "Pseudo de l’ami";
    FRIEND_NICKNAME_TEXT = "Only you see it. Leave it empty to go back to their name." | "Vous seul le voyez. Laissez-le vide pour revenir à son nom.";
    GROUP_NICKNAME = "Nickname in this group" | "Pseudo dans ce groupe";
    GROUP_NICKNAME_TEXT = "Everyone in the group sees it. Leave it empty to go back to their name." | "Tout le groupe le voit. Laissez-le vide pour revenir à son nom.";
    NICKNAME = "Nickname" | "Pseudo";

    NEW_GROUP = "New group" | "Nouveau groupe";
    SELECT_FRIENDS = "Select friends" | "Choisissez des amis";
    left(count) = "You can add {count} more" | "Encore {count} places";
    FIND_FRIENDS = "Search a friend" | "Rechercher un ami";
    NO_FRIENDS = "No friend to add" | "Aucun ami à ajouter";
    CREATE_DM = "Create" | "Créer";
    ADD = "Add" | "Ajouter";
    ADD_PEOPLE = "Add friends to the group" | "Ajouter des amis au groupe";
    ADD_PEOPLE_DM = "Start a group" | "Créer un groupe";
    EDIT_GROUP = "Edit the group" | "Modifier le groupe";
    GROUP_NAME = "Group name" | "Nom du groupe";
    CHANGE_ICON = "Change the icon" | "Changer l’icône";
    REMOVE_ICON = "Remove the icon" | "Retirer l’icône";
    ICON_ERROR = "This file is not a picture that servers accept." | "Ce fichier n’est pas une image acceptée par les serveurs.";
    REMOVE_FROM_GROUP = "Remove from the group" | "Retirer du groupe";
    remove_title(name) = "Remove {name} from the group?" | "Retirer {name} du groupe ?";
    REMOVE_TEXT = "Someone in the group can add them again." | "Quelqu’un du groupe pourra ajouter cette personne à nouveau.";
    MAKE_OWNER = "Make group owner" | "Donner la propriété du groupe";
    owner_title(name) = "Make {name} the owner?" | "Donner le groupe à {name} ?";
    OWNER_TEXT = "Only the owner can remove people. You cannot take it back yourself." | "Seul le propriétaire peut retirer des gens. Vous ne pourrez pas le reprendre vous-même.";
    leave_title(name) = "Leave {name}?" | "Quitter {name} ?";
    LEAVE_TEXT = "You will need to be added again to come back." | "Il faudra qu’on vous ajoute à nouveau pour revenir.";
    LEAVE_SILENTLY = "Leave without telling the others" | "Quitter sans prévenir les autres";
    LEAVE = "Leave" | "Quitter";

    FIND = "Search" | "Rechercher";
    ADD_FRIEND = "Add friend" | "Ajouter un ami";
    ADD_HINT = "Username" | "Nom d’utilisateur";
    ADD_TEXT = "You can add friends with their username, on each of your servers." | "Vous pouvez ajouter des amis avec leur nom d’utilisateur, sur chacun de vos serveurs.";
    ADD_ACTION = "Send friend request" | "Envoyer une demande d’ami";
    sent(name) = "Friend request sent to {name}." | "Demande d’ami envoyée à {name}.";
    ALL_CAUGHT_UP = "No request is waiting" | "Aucune demande en attente";
    NO_ONE_ONLINE = "Nobody is online" | "Personne n’est en ligne";
    NO_BLOCKED = "You have not blocked anyone" | "Vous n’avez bloqué personne";
    NO_FRIEND = "No friend yet" | "Aucun ami pour l’instant";
}

pub fn count(lang: Lang, label: Text, count: usize) -> String {
    format!("{} — {}", label.get(lang), super::grouped(lang, count as u64))
}

pub fn mutual_guilds(lang: Lang, count: u64) -> String {
    const ONE: Text = Text { en: "{} mutual server", fr: "{} serveur commun" };
    const MANY: Text = Text { en: "{} mutual servers", fr: "{} serveurs communs" };
    plural(lang, count, ONE, MANY)
}

pub fn mutual_friends(lang: Lang, count: u64) -> String {
    const ONE: Text = Text { en: "{} mutual friend", fr: "{} ami commun" };
    const MANY: Text = Text { en: "{} mutual friends", fr: "{} amis communs" };
    plural(lang, count, ONE, MANY)
}
