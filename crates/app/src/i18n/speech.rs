//! What is said, in words.

use super::texts;

texts! {
    TRANSCRIBE = "Transcribe" | "Transcrire";
    TRANSCRIBING = "Transcribing…" | "Transcription…";
    transcribed(language) = "Transcribed, {language}" | "Transcrit, {language}";
    OTHER_LANGUAGE = "Not that language?" | "Pas cette langue ?";
    downloading(received, size) = "Downloading what is needed for this language, {received} of {size}…" | "Téléchargement du nécessaire pour cette langue, {received} sur {size}…";
    SILENCE = "Nobody speaks in this message." | "Personne ne parle dans ce message.";
    missing(language) = "This is in {language}, whose model is not there yet." | "C’est en {language}, dont le modèle n’est pas encore là.";
    MISSING_EARS = "What tells languages apart is not there yet." | "Ce qui reconnaît les langues n’est pas encore là.";
    TOO_LONG = "This is too long to be transcribed." | "C’est trop long pour être transcrit.";
    DAMAGED = "A model was damaged. It has to be downloaded again." | "Un modèle était abîmé. Il faut le télécharger à nouveau.";
    BROKEN = "The transcription failed." | "La transcription a échoué.";
    UNREADABLE = "This voice message cannot be read." | "Ce message vocal est illisible.";
    NOT_DOWNLOADED = "The model could not be downloaded." | "Le modèle n’a pas pu être téléchargé.";
    WRONG_FILE = "The file received is not the expected one. Nothing of it was kept." | "Le fichier reçu n’est pas celui attendu. Rien n’en a été gardé.";
    NO_ROOM = "The model could not be written on the disk." | "Le modèle n’a pas pu être écrit sur le disque.";

    SECTION = "Models of the transcription" | "Modèles de la transcription";
    MODELS = "Languages" | "Langues";
    models(used, licence) = "The language is recognised by itself, and its model is downloaded from GitHub the first time it is needed. {used} on the disk. Made by tinyasr, under the {licence} licence." | "La langue est reconnue toute seule, et son modèle est téléchargé depuis GitHub la première fois qu’il faut. {used} sur le disque. Créés par tinyasr, sous licence {licence}.";
    ADD_LANGUAGE = "Download another one" | "En télécharger une autre";
    delete_model(names) = "Delete the model for {names}" | "Supprimer le modèle pour {names}";
    STOPPED = "The download stopped before the end." | "Le téléchargement s’est arrêté avant la fin.";
}
