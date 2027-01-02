use super::texts;

texts! {
    GIFS = "GIFs" | "GIF";
    STICKERS = "Stickers" | "Autocollants";
    EMOJI = "Emoji" | "Émojis";
    FAVOURITES = "Favourites" | "Favoris";
    FOLDER = "My folder" | "Mon dossier";
    SEARCH_GIFS = "Search GIFs" | "Rechercher des GIF";
    SEARCH_STICKERS = "Search stickers" | "Rechercher des autocollants";
    needs_key(name) = "{name} needs a key" | "{name} demande une clé";
    NEEDS_KEY_DETAIL = "It is free and yours: TurboCord ships none, so that nobody tracks you through it." | "Elle est gratuite et à vous : TurboCord n’en fournit pas, pour que personne ne vous suive à travers elle.";
    ADD_KEY = "Add a key" | "Ajouter une clé";
    NO_FOLDER = "No folder chosen" | "Aucun dossier choisi";
    NO_FOLDER_DETAIL = "Point TurboCord at a folder of GIFs and pictures of this computer." | "Indiquez à TurboCord un dossier de GIF et d’images de cet ordinateur.";
    CHOOSE_FOLDER = "Choose a folder" | "Choisir un dossier";
    NO_FAVOURITE = "No favourite yet" | "Aucun favori";
    NO_FAVOURITE_DETAIL = "Click the star of a GIF to find it here." | "Cliquez sur l’étoile d’un GIF pour le retrouver ici.";
    NO_SOURCE = "Every source is switched off" | "Toutes les sources sont désactivées";
    OPEN_SETTINGS = "Open the settings" | "Ouvrir les paramètres";
    NO_GIF = "No GIF found" | "Aucun GIF trouvé";
    LOCKED_UNAVAILABLE = "No longer available" | "N’est plus disponible";
    LOCKED_ROLE = "Kept for a role that you do not have" | "Réservé à un rôle que vous n’avez pas";
    LOCKED_NITRO = "Needs Nitro" | "Demande Nitro";
    LOCKED_PERMISSION = "This channel does not allow those of other servers" | "Ce salon n’accepte pas ceux d’autres serveurs";
    NO_STICKER = "No sticker here" | "Aucun autocollant ici";
    NO_STICKER_DETAIL = "The servers you are in have none that you can use." | "Vos serveurs n’en ont aucun que vous puissiez utiliser.";
    BAD_KEY = "This key was refused" | "Cette clé a été refusée";
    RATE_LIMITED = "Too many searches: try again in a moment" | "Trop de recherches : réessayez dans un instant";
    UNREACHABLE = "The search does not answer" | "La recherche ne répond pas";
    FOLDER_ERROR = "This folder cannot be read" | "Ce dossier ne peut pas être lu";

    ZOOM_IN = "Zoom in" | "Agrandir";
    ZOOM_OUT = "Zoom out" | "Réduire";
    COPY_LINK = "Copy link" | "Copier le lien";
    CLOSE = "Close" | "Fermer";
    ACTUAL_SIZE = "Actual size" | "Taille réelle";
    WHOLE_PICTURE = "Whole picture" | "Image entière";
    zoom_level(percent, action) = "{percent} %: {action}" | "{percent} % : {action}";
    position(index, count) = "{index} of {count}" | "{index} sur {count}";
    position_or_more(index, count) = "{index} of {count} or more" | "{index} sur {count} ou plus";
    PICTURES = "Pictures of the conversation" | "Images de la conversation";
    picture_by(name, date) = "Picture of {name}, {date}" | "Image de {name}, {date}";
    COPY_PICTURE = "Copy the picture" | "Copier l’image";
    PICTURE_COPIED = "The picture was copied." | "L’image est copiée.";
    PICTURE_NOT_COPIED = "The picture could not be copied." | "L’image n’a pas pu être copiée.";
    SAVE_PICTURE = "Save the picture" | "Enregistrer l’image";
    SAVE_VIDEO = "Save the video" | "Enregistrer la vidéo";
    COPY_ADDRESS = "Copy its address" | "Copier son adresse";
    JUMP = "Go to the message" | "Aller au message";
    SHOW_SPOILER = "Spoiler: press to see it" | "Spoiler : appuyez pour voir";

    REVERSE_SEARCH = "Search for this picture on the web" | "Chercher cette image sur le Web";
    search_with(service) = "Search with {service}" | "Chercher avec {service}";
    SEARCH_ELSEWHERE = "Search elsewhere" | "Chercher ailleurs";
    PRIVATE_SEARCH = "This picture is private" | "Cette image est privée";
    private_search_text(service) = "It comes from a private conversation. {service} will receive its address, see it, and may keep it. You will not be asked again." | "Elle vient d’une conversation privée. {service} recevra son adresse, la verra, et pourra la garder. La question ne sera plus posée.";
    SEARCH_ANYWAY = "Search" | "Chercher";
    NOT_PUBLIC = "This picture cannot be reached from the Internet" | "Cette image n’est pas accessible depuis Internet";

    downloading(name) = "Downloading {name}" | "Téléchargement de {name}";
    downloaded(name) = "{name} saved" | "{name} enregistré";
    download_failed(name) = "{name} could not be downloaded" | "{name} n’a pas pu être téléchargé";
    SHOW_FOLDER = "Show in folder" | "Voir dans le dossier";
    CANCEL = "Cancel" | "Annuler";
    OPEN_OUTSIDE = "Listen outside of TurboCord" | "Écouter en dehors de TurboCord";
}
