use super::texts;

texts! {
    TRANSLATE = "Translate" | "Traduire";
    HIDE = "Hide the translation" | "Masquer la traduction";
    HIDE_SHORT = "Hide" | "Masquer";
    TRANSLATING = "Translating…" | "Traduction en cours…";
    translated(from, to) = "Translation: {from} → {to}" | "Traduction : {from} → {to}";
    UNKNOWN = "The language of this text is not recognised." | "La langue de ce texte n’est pas reconnue.";
    CHOOSE = "Choose it" | "La choisir";
    OTHER = "Another language" | "Une autre langue";
    already(language) = "This is already in {language}." | "C’est déjà en {language}.";
    missing(language) = "{language}: its language pack is missing." | "{language} : son pack de langue manque.";
    about_pack(language, state) = "{language}: {state}" | "{language} : {state}";
    download(size) = "Download ({size})" | "Télécharger ({size})";
    TOO_LONG = "This text is too long to be translated." | "Ce texte est trop long pour être traduit.";
    TOO_SLOW = "The translation took too long." | "La traduction a pris trop de temps.";
    DAMAGED = "A language pack was damaged. Download it again." | "Un pack de langue était abîmé. Téléchargez-le à nouveau.";
    BROKEN = "The translation failed." | "La traduction a échoué.";

    write_in(language) = "Write in {language}" | "Écrire en {language}";
    PACKS = "Language packs" | "Packs de langue";
    AUTOMATIC = "Translate what arrives here" | "Traduire ce qui arrive ici";
    CANCEL = "Cancel" | "Annuler";
    translating_into(language) = "Translating into {language}…" | "Traduction en {language}…";
    ready(language) = "Translated into {language}. Read it, then send it." | "Traduit en {language}. Relisez, puis envoyez.";
    UNDO = "Back to my text" | "Revenir à mon texte";

    SECTION = "Translator" | "Traducteur";
    MY_LANGUAGE = "My language" | "Ma langue";
    MY_LANGUAGE_DETAIL = "What messages are translated into." | "Celle dans laquelle les messages sont traduits.";
    as_application(language) = "That of TurboCord ({language})" | "Celle de TurboCord ({language})";
    READ = "Languages I read" | "Langues que je lis";
    READ_DETAIL = "Never translated on their own, only when you ask." | "Jamais traduites d’elles-mêmes, seulement à votre demande.";
    packs_detail(used) = "Each one goes both ways with English, and through it with the others. {used} used now." | "Chacun va dans les deux sens avec l’anglais, et par lui avec les autres. {used} utilisés.";
    source(licence) = "Models of Mozilla for Firefox ({licence}), downloaded from storage.googleapis.com when you press the button." | "Modèles de Mozilla pour Firefox ({licence}), téléchargés depuis storage.googleapis.com quand vous appuyez sur le bouton.";
    NEEDED = "Needed for your language" | "Nécessaire pour votre langue";
    installed(size) = "Installed, {size}" | "Installé, {size}";
    begun(done, size) = "Stopped at {done} of {size}" | "Arrêté à {done} sur {size}";
    downloading(done, size) = "{done} of {size}" | "{done} sur {size}";
    FAILED = "The download failed. Check your connection." | "Le téléchargement a échoué. Vérifiez votre connexion.";
    NO_ROOM = "The file could not be written. Is the disk full?" | "Le fichier n’a pas pu être écrit. Le disque est-il plein ?";
    WRONG_FILE = "The file received is not the expected one. It was deleted." | "Le fichier reçu n’est pas celui attendu. Il a été supprimé.";
    DOWNLOAD = "Download" | "Télécharger";
    RESUME = "Resume" | "Reprendre";
    download_pack(language) = "Download the pack: {language}" | "Télécharger le pack : {language}";
    resume_pack(language) = "Resume the pack: {language}" | "Reprendre le pack : {language}";
    delete_pack(language) = "Delete the pack: {language}" | "Supprimer le pack : {language}";
    cancel_pack(language) = "Cancel the pack: {language}" | "Annuler le pack : {language}";
}
