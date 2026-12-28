use super::texts;

texts! {
    ONLINE = "Online" | "En ligne";
    ALL = "All" | "Tous";
    PENDING = "Pending" | "En attente";
    BLOCKED = "Blocked" | "Bloqués";
    ADD_FRIEND = "Add friend" | "Ajouter";
    ADD_FIELD = "Username" | "Nom d’utilisateur";
    ADD_TITLE = "Add a friend" | "Ajouter un ami";
    ADD_TEXT = "Write their username, not the name they show." | "Écrivez son nom d’utilisateur, pas le nom affiché.";
    ADD_ACTION = "Send request" | "Envoyer la demande";
    RECEIVED = "Received" | "Reçue";
    SENT = "Sent" | "Envoyée";
    ACCEPT = "Accept" | "Accepter";
    REFUSE = "Refuse" | "Refuser";
    CANCEL_REQUEST = "Cancel the request" | "Annuler la demande";
    UNBLOCK = "Unblock" | "Débloquer";
    MESSAGE = "Message" | "Écrire";
    MORE = "More" | "Plus";
    NOBODY = "Nobody here" | "Personne ici";
    NOBODY_DETAIL = "Friends appear here once you have added each other." | "Vos amis apparaissent ici une fois que vous vous êtes ajoutés.";

    NO_POSTS = "No post yet" | "Aucune publication";
    POSTS_ERROR = "The posts could not be loaded." | "Les publications n’ont pas pu être chargées.";
    LOAD_MORE = "Show more" | "Afficher la suite";
    ARCHIVED = "archived" | "archivée";

    VOICE_TITLE = "Voice comes later" | "La voix arrivera plus tard";
    voice_detail(name) = "TurboCord cannot join {name} yet: use the official client to talk. You can still see who is in there." | "TurboCord ne peut pas encore rejoindre {name} : utilisez le client officiel pour parler. Vous voyez tout de même qui s’y trouve.";
    NOTHING = "Nothing to show here" | "Rien à afficher ici";
    NOTHING_DETAIL = "This place no longer exists, or you cannot see it any more." | "Ce lieu n’existe plus, ou vous n’y avez plus accès.";
}
