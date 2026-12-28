use super::texts;

texts! {
    PEOPLE = "Members and roles" | "Membres et rôles";
    CHANNELS = "Channels" | "Salons";
    COMMANDS = "Commands" | "Commandes";
    emoji(text) = "Emoji matching {text}" | "Émojis correspondant à {text}";
    SILENT = "Sends without notifying anyone" | "Envoie sans notifier personne";
    EVERYONE = "Notifies everyone who can see this channel" | "Notifie tous ceux qui voient ce salon";
    HERE = "Notifies those who are online and can see this channel" | "Notifie ceux qui sont en ligne et voient ce salon";
    RENAMED = "Nickname changed" | "Pseudo modifié";

    UPLOAD = "Upload files" | "Envoyer des fichiers";
    THREAD = "Create thread" | "Créer un fil";
    POLL = "Create poll" | "Créer un sondage";
    USE_COMMAND = "Use a command" | "Utiliser une commande";
    too_long(count) = "{count} characters too many for one message." | "{count} caractères de trop pour un seul message.";
    AS_FILE = "Send as a file" | "Envoyer en fichier";

    FILE_TITLE = "Edit the file" | "Modifier le fichier";
    FILE_NAME = "File name" | "Nom du fichier";
    FILE_DESCRIPTION = "Description, for those who cannot see it" | "Description, pour ceux qui ne le voient pas";
    FILE_SPOILER = "Hide it as a spoiler" | "Le cacher (spoiler)";

    QUESTION = "Question" | "Question";
    ANSWERS = "Answers" | "Réponses";
    answer(number) = "Answer {number}" | "Réponse {number}";
    ANSWER_EMOJI = "Choose an emoji" | "Choisir un émoji";
    ADD_ANSWER = "Add an answer" | "Ajouter une réponse";
    REMOVE_ANSWER = "Remove this answer" | "Retirer cette réponse";
    DURATION = "Duration" | "Durée";
    HOURS_1 = "1 h" | "1 h";
    HOURS_4 = "4 h" | "4 h";
    HOURS_8 = "8 h" | "8 h";
    HOURS_24 = "24 h" | "24 h";
    DAYS_3 = "3 days" | "3 jours";
    WEEK_1 = "1 week" | "1 semaine";
    WEEK_2 = "2 weeks" | "2 semaines";
    SEVERAL = "Allow several answers" | "Autoriser plusieurs réponses";
    POST = "Post" | "Publier";
}
