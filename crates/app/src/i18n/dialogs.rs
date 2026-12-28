use super::texts;

texts! {
    leave_title(name) = "Leave {name}?" | "Quitter {name} ?";
    LEAVE_TEXT = "You will need a new invitation to come back." | "Il vous faudra une nouvelle invitation pour revenir.";
    delete_title(name) = "Delete {name}?" | "Supprimer {name} ?";
    DELETE_CHANNEL_TEXT = "Everything written there is deleted too. This cannot be undone." | "Tout ce qui y est écrit est supprimé aussi. C’est définitif.";
    DELETE_MESSAGE_TITLE = "Delete this message?" | "Supprimer ce message ?";
    DELETE_MESSAGE_TEXT = "It disappears for everyone. Hold Shift to skip this question." | "Il disparaît pour tout le monde. Maintenez Maj pour éviter cette question.";
    DELETE = "Delete" | "Supprimer";
    PIN_TITLE = "Pin this message?" | "Épingler ce message ?";
    PIN_TEXT = "Everyone in this channel will find it among the pinned messages." | "Tout le monde le retrouvera parmi les messages épinglés du salon.";
    remove_friend_title(name) = "Remove {name} from your friends?" | "Retirer {name} de vos amis ?";
    REMOVE_FRIEND_TEXT = "You can still see each other in the servers you share." | "Vous pourrez toujours vous croiser dans vos serveurs communs.";
    block_title(name) = "Block {name}?" | "Bloquer {name} ?";
    BLOCK_TEXT = "Their messages are hidden, and they can no longer write to you." | "Ses messages sont masqués et cette personne ne peut plus vous écrire.";

    LINK_TITLE = "Open this link?" | "Ouvrir ce lien ?";
    link_text(url) = "It leads to {url}" | "Il mène à {url}";
    OPEN = "Open" | "Ouvrir";

    ADD_TITLE = "Add a server" | "Ajouter un serveur";
    ADD_CREATE = "Create my own" | "Créer le mien";
    ADD_CREATE_DETAIL = "A new server, for you and your friends." | "Un nouveau serveur, pour vous et vos amis.";
    ADD_JOIN = "Join with an invitation" | "Rejoindre avec une invitation";
    ADD_JOIN_DETAIL = "You received a link or a code." | "Vous avez reçu un lien ou un code.";
    ADD_INSTANCE = "Add an account or an address" | "Ajouter un compte ou une adresse";
    ADD_INSTANCE_DETAIL = "Another Discord account, or a self-hosted server." | "Un autre compte Discord, ou un serveur auto-hébergé.";
    on_instance(name) = "On {name}" | "Sur {name}";

    CREATE_GUILD = "Create a server" | "Créer un serveur";
    GUILD_NAME = "Server name" | "Nom du serveur";
    CREATE = "Create" | "Créer";
    JOIN = "Join a server" | "Rejoindre un serveur";
    INVITE_CODE = "Invitation link or code" | "Lien ou code d’invitation";
    JOIN_ACTION = "Join" | "Rejoindre";

    CREATE_CHANNEL = "Create a channel" | "Créer un salon";
    CREATE_CATEGORY = "Create a category" | "Créer une catégorie";
    CHANNEL_NAME = "Channel name" | "Nom du salon";
    CATEGORY_NAME = "Category name" | "Nom de la catégorie";
    EDIT_CHANNEL = "Channel settings" | "Paramètres du salon";
    EDIT_CATEGORY = "Category settings" | "Paramètres de la catégorie";
    TOPIC = "Topic" | "Sujet";
    THREAD_NAME = "Thread name" | "Nom du fil";
    CREATE_THREAD = "Create a thread" | "Créer un fil";

    INVITE_TITLE = "Invite people" | "Inviter des gens";
    invite_text(name) = "Send this link to someone to let them join {name}. It works for 7 days." | "Envoyez ce lien à quelqu’un pour l’inviter dans {name}. Il fonctionne pendant 7 jours.";
    COPY = "Copy" | "Copier";

    DISCOVER_TITLE = "Discover servers" | "Découvrir des serveurs";
    DISCOVER_TEXT = "The directory of public servers is on Discord’s site. Self-hosted servers have none: ask for an invitation." | "L’annuaire des serveurs publics est sur le site de Discord. Les serveurs auto-hébergés n’en ont pas : demandez une invitation.";
    DISCOVER_OPEN = "Open the directory" | "Ouvrir l’annuaire";

    STATUS_TITLE = "Custom status" | "Statut personnalisé";
    STATUS_FIELD = "What are you up to?" | "Que faites-vous ?";

    FORWARD_TITLE = "Forward to" | "Transférer à";
    FORWARD_FIND = "Search a channel or a person" | "Chercher un salon ou une personne";
    FORWARDED = "Message forwarded" | "Message transféré";
}
