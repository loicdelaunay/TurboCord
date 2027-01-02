//! Attachments made lighter.

use super::texts;

texts! {
    ADD = "Make files lighter and send them" | "Optimiser et envoyer des fichiers";
    working(percent) = "Made lighter, {percent} %" | "Optimisation, {percent} %";
    lighter(now, before) = "{now} instead of {before}" | "{now} au lieu de {before}";
    too_big(size) = "Too large, {size}" | "Trop lourd, {size}";
    WAIT = "A file is still being made lighter." | "Un fichier est encore en cours d’optimisation.";

    TITLE = "Make files lighter" | "Optimiser les fichiers";
    over_one(limit) = "This file is too large: {limit} at most can be sent here. It can be made lighter on this computer." | "Ce fichier est trop lourd : on peut envoyer {limit} au plus ici. Il peut être optimisé sur cet ordinateur.";
    over(n, limit) = "{n} files are too large: {limit} at most can be sent here. They can be made lighter on this computer." | "{n} fichiers sont trop lourds : on peut envoyer {limit} au plus ici. Ils peuvent être optimisés sur cet ordinateur.";
    FREE = "They are made lighter on this computer, then sent with your message." | "Ils sont optimisés sur cet ordinateur, puis envoyés avec votre message.";
    QUALITY = "Quality" | "Qualité";
    LIGHT = "Lightest" | "Légère";
    BALANCED = "Balanced" | "Équilibrée";
    HIGH = "High" | "Haute";
    FORMAT = "Format of pictures" | "Format des images";
    FORMAT_DETAIL = "Those that move always become WebP." | "Celles qui bougent deviennent toujours du WebP.";
    SIZE = "Largest size" | "Taille maximale";
    AS_IT_IS = "As it is" | "D’origine";
    fit(limit) = "Fit in {limit}" | "Tenir dans {limit}";
    FIT_DETAIL = "Quality and size are lowered as much as it takes." | "La qualité et la taille baissent autant qu’il le faut.";
    ALWAYS = "Do it without asking from now on" | "Le faire sans demander, désormais";
    NO_VIDEO = "This computer has nothing to encode videos. On Linux, install ffmpeg." | "Cet ordinateur n’a rien pour encoder les vidéos. Sous Linux, installez ffmpeg.";
    KEEP = "Leave as it is" | "Laisser tel quel";
    RESTORE = "Back to the original" | "Revenir à l’original";
    GO = "Make lighter" | "Optimiser";

    done(name, before, now) = "{name}: {before} became {now}." | "{name} : {before} réduits à {now}.";
    NOT_LIGHTER = "This file was light enough: it stays as it was." | "Ce fichier était déjà léger : il reste tel quel.";
    cannot_fit(name) = "{name} cannot fit, however much is lost." | "{name} ne peut pas tenir dans la limite, même très réduit.";
    unreadable(name) = "{name} cannot be read." | "{name} est illisible.";
    failed(name) = "{name} could not be made lighter." | "{name} n’a pas pu être optimisé.";

    FILES = "Attachments" | "Pièces jointes";
    LARGE = "Files that are too large" | "Fichiers trop lourds";
    LARGE_DETAIL = "Pictures, sounds and videos can be made lighter on this computer before they are sent." | "Les images, les sons et les vidéos peuvent être optimisés sur cet ordinateur avant l’envoi.";
    ASK = "Ask" | "Demander";
    AUTOMATIC = "Automatic" | "Automatique";
    NEVER = "Never" | "Jamais";
    ALL = "Every attachment" | "Toutes les pièces jointes";
    ALL_DETAIL = "Those that could be sent as they are, too, from 500 KB." | "Aussi celles qui pourraient partir telles quelles, à partir de 500 Ko.";
}
