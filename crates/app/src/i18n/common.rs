use super::texts;

texts! {
    OK = "OK" | "OK";
    BACK = "Back" | "Retour";
    RETRY = "Try again" | "Réessayer";
    SAVE = "Save" | "Enregistrer";
    COPIED = "Copied" | "Copié";
    today_at(time) = "Today at {time}" | "Aujourd’hui à {time}";
    yesterday_at(time) = "Yesterday at {time}" | "Hier à {time}";
    bytes(size) = "{size} B" | "{size} o";
    kilobytes(size) = "{size} KB" | "{size} Ko";
    megabytes(size) = "{size} MB" | "{size} Mo";
    gigabytes(size) = "{size} GB" | "{size} Go";
}
