use super::texts;

texts! {
    SHRUG = "Adds ¯\\_(ツ)_/¯ to your message" | "Ajoute ¯\\_(ツ)_/¯ à votre message";
    TABLEFLIP = "Adds (╯°□°)╯︵ ┻━┻ to your message" | "Ajoute (╯°□°)╯︵ ┻━┻ à votre message";
    UNFLIP = "Adds ┬─┬ノ( º _ ºノ) to your message" | "Ajoute ┬─┬ノ( º _ ºノ) à votre message";
    ME = "Displays the text with emphasis" | "Met le texte en valeur";
    SPOILER = "Hides your message until it is clicked" | "Cache votre message jusqu’à ce qu’on clique dessus";
    SILENT = "Sends without notifying anyone" | "Envoie sans notifier personne";
    NICK = "Changes your nickname on this server" | "Change votre pseudo sur ce serveur";

    TRUE = "True" | "Vrai";
    FALSE = "False" | "Faux";
    CHOOSE = "choose one of the suggestions" | "choisissez l’une des suggestions";
    CHOOSE_FILE = "Choose a file" | "Choisir un fichier";
    WHOLE_NUMBER = "a whole number is needed" | "il faut un nombre entier";
    NUMBER = "a number is needed" | "il faut un nombre";
    at_least(min) = "{min} at least" | "{min} au minimum";
    at_most(max) = "{max} at most" | "{max} au maximum";
    too_short(min) = "at least {min} characters" | "au moins {min} caractères";
    too_long(max) = "at most {max} characters" | "au plus {max} caractères";
    missing(name) = "“{name}” is needed" | "« {name} » est obligatoire";

    FAILED = "The application did not respond" | "L’application n’a pas répondu";
    command_failed(name) = "The application did not respond to /{name}" | "L’application n’a pas répondu à /{name}";
    UNKNOWN = "This part of the message cannot be shown" | "Cette partie du message ne peut pas être affichée";
    PURCHASE = "Buy on discord.com" | "Acheter sur discord.com";
    SELECT = "Make a selection" | "Faites un choix";
    FIND = "Search" | "Rechercher";
    NOTHING = "Nothing found" | "Aucun résultat";
    CONFIRM = "Done" | "Valider";
    APPS = "Apps" | "Applications";

    SUBMIT = "Submit" | "Envoyer";
    form_by(name) = "This form was made by {name}. Never give a password or anything private." | "Ce formulaire vient de {name}. N’y donnez jamais de mot de passe ni rien de privé.";
    NO_FILES = "TurboCord cannot add files to forms yet: use the official client for this one." | "TurboCord ne sait pas encore joindre de fichier à un formulaire : utilisez le client officiel pour celui-ci.";
}
