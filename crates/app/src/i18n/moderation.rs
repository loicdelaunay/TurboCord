//! Kicking, banning, silencing, and what goes with it.

use super::texts;

texts! {
    CHANGE_NICKNAME = "Change nickname" | "Changer le pseudo";
    NICKNAME = "Nickname" | "Pseudo";
    NICKNAME_HINT = "Leave it empty to go back to the usual name." | "Laissez vide pour revenir au nom habituel.";
    ROLES = "Roles" | "Rôles";
    TRANSFER = "Transfer ownership" | "Transférer la propriété";

    timeout(name) = "Time out {name}" | "Exclure {name} temporairement";
    timeout_many(count) = "Time out {count} members" | "Exclure temporairement {count} membres";
    TIMEOUT = "Time out" | "Exclure temporairement";
    TIMEOUT_TEXT = "During this time they can read, but cannot write, react or join voice channels." | "Pendant ce temps, lecture seule : impossible d’écrire, de réagir ou de rejoindre un salon vocal.";
    remove_timeout(name) = "Remove timeout of {name}" | "Lever l’exclusion de {name}";
    TIMEOUT_REMOVED = "Timeout removed" | "Exclusion levée";
    TIMEOUT_DONE = "Timed out" | "Exclusion temporaire appliquée";
    FOR_60S = "60 seconds" | "60 secondes";
    FOR_5M = "5 minutes" | "5 minutes";
    FOR_10M = "10 minutes" | "10 minutes";
    FOR_1H = "1 hour" | "1 heure";
    FOR_1D = "1 day" | "1 jour";
    FOR_1W = "1 week" | "1 semaine";
    DURATION = "Duration" | "Durée";

    kick(name) = "Kick {name}" | "Expulser {name}";
    kick_many(count) = "Kick {count} members" | "Expulser {count} membres";
    KICK = "Kick" | "Expulser";
    KICK_TEXT = "They can come back with a new invitation." | "Un retour reste possible avec une nouvelle invitation.";
    KICKED = "Kicked" | "Expulsion effectuée";

    ban(name) = "Ban {name}" | "Bannir {name}";
    ban_many(count) = "Ban {count} members" | "Bannir {count} membres";
    BAN = "Ban" | "Bannir";
    BAN_TEXT = "They cannot come back until the ban is removed." | "Aucun retour possible tant que le bannissement n’est pas levé.";
    BANNED = "Banned" | "Bannissement effectué";
    DELETE_HISTORY = "Delete message history" | "Supprimer l’historique des messages";
    HISTORY_NONE = "Don’t delete any" | "Ne rien supprimer";
    HISTORY_1H = "Previous hour" | "Dernière heure";
    HISTORY_6H = "Previous 6 hours" | "6 dernières heures";
    HISTORY_12H = "Previous 12 hours" | "12 dernières heures";
    HISTORY_24H = "Previous 24 hours" | "24 dernières heures";
    HISTORY_3D = "Previous 3 days" | "3 derniers jours";
    HISTORY_7D = "Previous 7 days" | "7 derniers jours";

    REASON = "Reason (shown in the audit log)" | "Raison (visible dans le journal d’audit)";
    some_failed(done, all) = "Done for {done} of {all}" | "Fait pour {done} sur {all}";

    DELETE_MESSAGES = "Delete several messages" | "Supprimer plusieurs messages";
    PURGE_TEXT = "Choose the messages of this channel to delete. This cannot be undone." | "Choisissez les messages de ce salon à supprimer. C’est définitif.";
    PURGE_SELECT_ALL = "Select all" | "Tout sélectionner";
    PURGE_SELECT_NONE = "Select none" | "Ne rien sélectionner";
    purge(count) = "Delete ({count})" | "Supprimer ({count})";
    PURGED = "Messages deleted" | "Messages supprimés";
    NO_TEXT = "Without text" | "Sans texte";
}
