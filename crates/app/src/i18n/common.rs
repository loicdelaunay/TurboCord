use super::texts;

texts! {
    OK = "OK" | "OK";
    BACK = "Back" | "Retour";
    RETRY = "Try again" | "Réessayer";
    UNDO = "Undo" | "Annuler";
    SAVE = "Save" | "Enregistrer";
    NO_CHOOSER = "This desktop has no window to choose files." | "Ce bureau n’a pas de fenêtre pour choisir des fichiers.";
    COPIED = "Copied" | "Copié";
    today_at(time) = "Today at {time}" | "Aujourd’hui à {time}";
    yesterday_at(time) = "Yesterday at {time}" | "Hier à {time}";
    bytes(size) = "{size} B" | "{size} o";
    kilobytes(size) = "{size} KB" | "{size} Ko";
    megabytes(size) = "{size} MB" | "{size} Mo";
    gigabytes(size) = "{size} GB" | "{size} Go";
}
