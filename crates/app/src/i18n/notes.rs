//! Notes of what is said in a call.

use super::texts;

texts! {
    TITLE = "Voice notes" | "Notes de vocal";
    NOTE_PERSON = "Take notes of what they say" | "Prendre ses paroles en note";
    STOP_PERSON = "Stop taking notes of what they say" | "Ne plus noter ses paroles";
    NOTE_CHANNEL = "Take notes of the discussion" | "Annoter la discussion";
    STOP_CHANNEL = "Stop taking notes of the discussion" | "Ne plus annoter la discussion";
    NOTED = "You are taking notes of what they say" | "Vous prenez en note ce qui est dit ici";
    ONE_GOING = "Taking notes" | "Prise de notes";
    going(n) = "Taking {n} notes" | "{n} prises de notes";
    STOP = "Stop" | "Arrêter";
    OPEN = "Read" | "Lire";
    BEGUN = "Notes are being taken. Only you see it: tell the others, recording what they say without their consent may be forbidden." | "La prise de notes a commencé. Vous seul le voyez : prévenez les autres, noter leurs paroles sans leur accord peut être interdit.";
    WARN = "Tell the channel" | "Prévenir le salon";
    WARNED = "The channel was told." | "Le salon est prévenu.";
    WARNING = "📝 I am taking notes of this voice conversation: what is said is written down as text on my computer, without keeping the sound. Tell me if you would rather not." | "📝 Je prends des notes de cette conversation vocale : ce qui est dit est écrit en texte sur mon ordinateur, sans garder le son. Dites-moi si vous préférez que non.";
    STOPPED = "The note is kept." | "La note est enregistrée.";
    NOT_SAVED = "The note could not be written on the disk." | "La note n’a pas pu être écrite sur le disque.";
    NOT_THERE = "Join the call first." | "Rejoignez d’abord l’appel.";
    STILL = "Notes are still being taken" | "La prise de notes continue";
    goes_on(title, minutes, size) = "{title}: notes have been taken for {minutes} min, {size} so far." | "{title} : prise de notes depuis {minutes} min, {size} pour l’instant.";

    GOING = "going on" | "en cours";
    joined(name) = "{name} joined" | "{name} a rejoint le vocal";
    left(name) = "{name} left" | "{name} a quitté le vocal";
    there(names) = "There at the beginning: {names}" | "Présents au début : {names}";
    READ_WITH = "Read with…" | "Regrouper avec…";
    EXPORT = "Export…" | "Exporter…";
    exported(path) = "Written in {path}" | "Écrit dans {path}";
    DELETE = "Delete" | "Supprimer";
    DELETE_TITLE = "Delete this note?" | "Supprimer cette note ?";
    DELETE_TEXT = "What was said will be lost for good." | "Ce qui a été dit sera perdu pour de bon.";
    NOTHING_SAID = "Nothing was said yet." | "Rien n’a encore été dit.";
    NONE = "No note yet" | "Aucune note pour l’instant";
    NONE_DETAIL = "In a call, right-click someone to take notes of what they say, or use the button of the channel to note the whole discussion." | "Dans un appel, clic droit sur quelqu’un pour prendre en note ce qui est dit, ou le bouton du salon pour annoter toute la discussion.";
}
