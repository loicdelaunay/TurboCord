use super::texts;

texts! {
    leave_title(name) = "Leave {name}?" | "Quitter {name} ?";
    LEAVE_TEXT = "You will need a new invitation to come back." | "Il vous faudra une nouvelle invitation pour revenir.";
    delete_title(name) = "Delete {name}?" | "Supprimer {name} ?";
    DELETE_CHANNEL_TEXT = "Everything written there is deleted too. This cannot be undone." | "Tout ce qui y est écrit est supprimé aussi. C’est définitif.";
    DELETE_CATEGORY_TEXT = "Its channels are not deleted: they leave the category." | "Ses salons ne sont pas supprimés : ils quittent la catégorie.";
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

    CREATE = "Create" | "Créer";

    KIND_TEXT = "Text" | "Textuel";
    KIND_TEXT_D = "Send messages, pictures, GIFs, emoji and opinions" | "Envoyez des messages, des images, des GIF, des émojis et des avis";
    KIND_NEWS = "Announcement" | "Annonces";
    KIND_NEWS_D = "Important updates for people in and out of the server" | "Des nouvelles importantes, dans le serveur et au-delà";
    KIND_FORUM = "Forum" | "Forum";
    KIND_FORUM_D = "A space for organised discussions" | "Un espace pour des discussions organisées";
    KIND_MEDIA = "Media" | "Médias";
    KIND_MEDIA_D = "A gallery of pictures and videos to talk about" | "Une galerie d’images et de vidéos à commenter";
    WHO_TITLE = "Who can see it?" | "Qui peut le voir ?";
    WHO_TEXT = "Choose the roles and the members who get access. Administrators always have it." | "Choisissez les rôles et les membres qui y ont accès. Les administrateurs l’ont toujours.";
    NEXT = "Next" | "Suivant";
    SKIP = "Skip" | "Passer";
    CREATE_CHANNEL = "Create a channel" | "Créer un salon";
    CREATE_CATEGORY = "Create a category" | "Créer une catégorie";
    CHANNEL_NAME = "Channel name" | "Nom du salon";
    CATEGORY_NAME = "Category name" | "Nom de la catégorie";
    THREAD_NAME = "Thread name" | "Nom du fil";
    CREATE_THREAD = "Create a thread" | "Créer un fil";




    FORWARD_TITLE = "Forward to" | "Transférer à";
    FORWARD_FIND = "Search a channel or a person" | "Chercher un salon ou une personne";
    FORWARDED = "Message forwarded" | "Message transféré";
}
