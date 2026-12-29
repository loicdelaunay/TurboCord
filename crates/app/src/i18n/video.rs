use super::texts;

texts! {
    // Why there is no video.
    NO_CALL = "Join the call first." | "Rejoignez d’abord l’appel.";
    FORBIDDEN = "You are not allowed to share video in this channel." | "Vous n’avez pas le droit de partager de vidéo dans ce salon.";
    NOTHING_SHARED = "Nothing is shared any more." | "Plus rien n’est partagé.";
    FULL = "The server cannot take more video for now." | "Le serveur ne peut pas prendre plus de vidéo pour le moment.";
    NO_ANSWER = "The server did not answer the request for video." | "Le serveur n’a pas répondu à la demande de vidéo.";
    REFUSED = "The server refused this video." | "Le serveur a refusé cette vidéo.";
    LOST = "The connection of the video was lost." | "La connexion de la vidéo a été perdue.";
    NO_SOURCE = "This screen, window or camera is not there any more." | "Cet écran, cette fenêtre ou cette caméra n’est plus là.";
    DENIED = "The system refuses to show it to TurboCord: allow it in the privacy settings of the system." | "Le système refuse de le montrer à TurboCord : autorisez-le dans les réglages de confidentialité du système.";
    CANCELLED = "Nothing was chosen." | "Rien n’a été choisi.";
    BUSY = "Another program uses the camera." | "Un autre programme utilise la caméra.";
    SOURCE_LOST = "What you were sharing was closed or unplugged." | "Ce que vous partagiez a été fermé ou débranché.";
    NO_CODEC = "This computer has nothing to read or make H.264 video. A codec can be downloaded from Cisco." | "Cet ordinateur n’a rien pour lire ni créer de la vidéo H.264. Un codec peut être téléchargé chez Cisco.";
    NO_CODEC_AT_ALL = "This computer has nothing to read or make H.264 video, and there is nothing to download for it." | "Cet ordinateur n’a rien pour lire ni créer de la vidéo H.264, et il n’existe rien à télécharger pour lui.";
    UNDECODABLE = "This video is damaged and cannot be shown." | "Cette vidéo est abîmée et ne peut pas être affichée.";
    UNSUPPORTED = "This system does not allow it." | "Ce système ne le permet pas.";
    SILENT = "The system does not answer about video." | "Le système ne répond pas au sujet de la vidéo.";
    other(what) = "The video does not work: {what}." | "La vidéo ne fonctionne pas : {what}.";
}
