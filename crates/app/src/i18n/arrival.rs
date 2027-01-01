//! Arriving in a guild: its rules, its questions.

use super::texts;

texts! {
    CHANNELS_AND_ROLES = "Channels & Roles" | "Salons et rôles";
    CHANNELS_AND_ROLES_D = "Your answers give you roles and channels. Change them whenever you want." | "Vos réponses vous donnent des rôles et des salons. Changez-les quand vous voulez.";
    welcome(name) = "Welcome to {name}" | "Bienvenue sur {name}";
    step(number, count) = "Question {number} of {count}" | "Question {number} sur {count}";
    REQUIRED = "Required" | "Obligatoire";
    SEVERAL = "You can choose several answers." | "Vous pouvez choisir plusieurs réponses.";
    ONE = "Choose one answer." | "Choisissez une réponse.";
    NEXT = "Next" | "Suivant";
    SKIP = "Skip" | "Passer";
    FINISH = "Finish" | "Terminer";
    NOT_NOW = "Later" | "Plus tard";
    CHOOSE = "Choose…" | "Choisir…";
    NEW = "New" | "Nouveau";
    NO_QUESTIONS = "This server has no question for you" | "Ce serveur n’a pas de question pour vous";
    ANSWERED = "Your answers were saved" | "Vos réponses ont été enregistrées";

    WAIT_RULES = "Accept the rules of this server before you write here." | "Acceptez les règles de ce serveur avant d’écrire ici.";
    WAIT_MODERATORS = "The moderators are looking at your answers. You can write here once they agree." | "Les modérateurs examinent vos réponses. Vous pourrez écrire ici quand ils auront accepté.";
    WAIT_REFUSED = "The moderators did not accept your answers." | "Les modérateurs n’ont pas accepté vos réponses.";
    refused_because(reason) = "The moderators did not accept your answers: {reason}" | "Les modérateurs n’ont pas accepté vos réponses : {reason}";
    READ_RULES = "Read the rules" | "Lire les règles";
    RULES_OF = "Rules of the server" | "Règles du serveur";
    rules_intro(name) = "Before you can write, react and speak on {name}, read and accept what follows." | "Avant de pouvoir écrire, réagir et parler sur {name}, lisez et acceptez ce qui suit.";
    AGREE = "I have read the rules and I accept them" | "J’ai lu les règles et je les accepte";
    SUBMIT = "Submit" | "Envoyer";
    ACCEPTED = "Welcome! You can now take part." | "Bienvenue ! Vous pouvez maintenant participer.";
    SENT = "Your answers were sent to the moderators" | "Vos réponses ont été envoyées aux modérateurs";
    ANSWER = "Your answer" | "Votre réponse";
    FORM_UNKNOWN = "This server asks something that TurboCord cannot show. Do this once in the official client." | "Ce serveur demande quelque chose que TurboCord ne sait pas afficher. Faites-le une fois dans le client officiel.";
}
