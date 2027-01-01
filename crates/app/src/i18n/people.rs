use super::texts;

texts! {
    tag_of(name) = "Tag of {name}" | "Tag de {name}";
    TAG_OF_ANOTHER = "Tag of a server you are not in" | "Tag d’un serveur où vous n’êtes pas";
    SERVER_TAG = "Server tag" | "Tag de serveur";
    SERVER_TAG_D = "Shown beside your name everywhere, to everyone." | "Affiché à côté de votre nom partout, pour tout le monde.";
    NO_TAG = "No tag" | "Aucun tag";
    NO_TAG_TO_SHOW = "None of your servers has a tag that you could show." | "Aucun de vos serveurs n’a de tag à afficher.";

    DECORATIONS = "Decorations of people" | "Décorations des gens";
    DECORATIONS_DETAIL = "What others put around their picture and behind their name. They move as the other animated pictures do." | "Ce que les autres mettent autour de leur image et derrière leur nom. Elles bougent comme les autres images animées.";

    IGNORE = "Ignore" | "Ignorer";
    STOP_IGNORING = "Stop ignoring" | "Ne plus ignorer";
    ignore_title(name) = "Ignore {name}?" | "Ignorer {name} ?";
    IGNORE_TEXT = "Their messages will be folded and nothing will notify you of them. They can still write to you, and will not be told." | "Ses messages seront repliés et rien ne vous en avertira. Cette personne pourra toujours vous écrire, et n’en saura rien.";
    IGNORED_ONE = "1 ignored message" | "1 message ignoré";
    IGNORED_SECTION = "Ignored accounts" | "Comptes ignorés";
    IGNORED_D = "Their messages are folded and silent. They are not told, and can still write to you." | "Leurs messages sont repliés et silencieux. Ces personnes n’en savent rien, et peuvent toujours vous écrire.";
    NOBODY_IGNORED = "You do not ignore anyone." | "Vous n’ignorez personne.";
    IGNORED_MARK = "You ignore this person." | "Vous ignorez cette personne.";

    REQUESTS = "Message requests" | "Demandes de message";
    REQUESTS_TEXT = "People you do not know who wrote to you. They do not see whether you read them, and nothing notifies you." | "Des gens que vous ne connaissez pas et qui vous ont écrit. Ils ne voient pas si vous les lisez, et rien ne vous avertit.";
    SPAM = "Likely spam" | "Spam probable";
    NO_REQUEST = "No request is waiting" | "Aucune demande en attente";
    NO_REQUEST_DETAIL = "When someone you do not know writes to you, it comes here first." | "Quand quelqu’un que vous ne connaissez pas vous écrit, cela arrive d’abord ici.";
    ACCEPT = "Accept" | "Accepter";
    DECLINE = "Delete the request" | "Supprimer la demande";
    request_from(name) = "{name} is not among your contacts. Talk with them?" | "{name} ne fait pas partie de vos contacts. Lui répondre ?";

    ACCEPT_FIRST = "Accept the request to write here." | "Acceptez la demande pour écrire ici.";

    SUPER_REACTION = "Super reaction" | "Super réaction";
    SUPER_NEEDS_NITRO = "Super reactions need Nitro" | "Les super réactions demandent Nitro";

    SECOND_COLOR = "Second colour" | "Deuxième couleur";
    GRADIENT = "Gradient" | "Dégradé";
    GRADIENT_D = "The names go from one colour to the other." | "Les noms vont d’une couleur à l’autre.";
    SOLID = "One colour" | "Une couleur";
    HOLOGRAPHIC = "Holographic" | "Holographique";
}
