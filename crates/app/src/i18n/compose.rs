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

    NOT_PASTED = "This picture could not be read." | "Cette image n’a pas pu être lue.";
    FILES_FORBIDDEN = "You are not allowed to send files here." | "Vous n’avez pas le droit d’envoyer des fichiers ici.";
    FILES_IN_EDIT = "A message being edited cannot be given files." | "On ne peut pas ajouter de fichier à un message qu’on modifie.";
    FILES_FULL = "This message has as many files as it can." | "Ce message a déjà le maximum de fichiers.";
    UPLOAD = "Upload files" | "Envoyer des fichiers";
    THREAD = "Create thread" | "Créer un fil";
    POLL = "Create poll" | "Créer un sondage";
    USE_COMMAND = "Use a command" | "Utiliser une commande";
    too_long(count) = "{count} characters too many for one message." | "{count} caractères de trop pour un seul message.";
    AS_FILE = "Send as a file" | "Envoyer en fichier";
    as_messages(count) = "Send as {count} messages" | "Envoyer en {count} messages";
    leaving(place, count) = "Sending message {place} of {count}…" | "Envoi du message {place} sur {count}…";
    STOP = "Stop" | "Arrêter";
    came_back(sent, count) = "{sent} of {count} messages sent. The rest is back in the message field." | "{sent} messages envoyés sur {count}. La suite est revenue dans la zone de saisie.";
    HIDE_TYPING = "Hide that you are typing" | "Cacher que vous écrivez";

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
