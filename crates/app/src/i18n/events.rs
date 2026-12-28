//! Scheduled events.

use super::{Lang, Text, plural, texts};

texts! {
    EVENTS = "Events" | "Événements";
    CREATE = "Create event" | "Créer un événement";
    EDIT = "Edit event" | "Modifier l’événement";
    NONE = "No upcoming event" | "Aucun événement à venir";
    NONE_D = "Plan something: members are told, and can say they are interested." | "Prévoyez quelque chose : les membres sont prévenus et peuvent se dire intéressés.";
    INTERESTED = "Interested" | "Intéressé";
    NOT_INTERESTED = "I’m interested" | "Ça m’intéresse";
    HAPPENING = "Happening now" | "En cours";
    interested(count) = "Interested: {count}" | "Intéressés : {count}";
    created_by(name) = "Created by {name}" | "Créé par {name}";
    START = "Start event" | "Démarrer l’événement";
    END = "End event" | "Terminer l’événement";
    CANCEL = "Cancel event" | "Annuler l’événement";
    CANCEL_TEXT = "The people interested no longer see it. This cannot be undone." | "Les personnes intéressées ne le verront plus. C’est définitif.";
    COPY_DETAILS = "Copy the details" | "Copier les détails";
    WHO = "Who is interested" | "Qui est intéressé";

    TOPIC = "Event name" | "Nom de l’événement";
    WHERE = "Where is it?" | "Où a-t-il lieu ?";
    SOMEWHERE = "Somewhere else" | "Ailleurs";
    VOICE = "Voice channel" | "Salon vocal";
    LOCATION = "Place, link or anything else" | "Lieu, lien ou autre";
    STARTS = "Starts" | "Début";
    ENDS = "Ends" | "Fin";
    DESCRIPTION = "Description" | "Description";
    COVER = "Cover picture" | "Image de couverture";
    PAST = "The event must start in the future." | "L’événement doit commencer dans le futur.";
    BACKWARDS = "The event must end after it starts." | "L’événement doit se terminer après son début.";
}

pub fn count(lang: Lang, count: u64) -> String {
    const ONE: Text = Text { en: "{} event", fr: "{} événement" };
    const MANY: Text = Text { en: "{} events", fr: "{} événements" };
    plural(lang, count, ONE, MANY)
}
