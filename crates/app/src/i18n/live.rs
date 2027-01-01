//! Voice messages, and what lives in voice channels besides the voices.

use super::texts;

texts! {
    // Voice messages.
    OPENING = "Opening the microphone…" | "Ouverture du micro…";
    RECORDING = "Recording" | "Enregistrement";
    RECORDED = "Your voice message, not sent yet" | "Votre message vocal, pas encore envoyé";
    FULL = "This is as long as a voice message can be." | "Un message vocal ne peut pas être plus long.";
    CUT = "The recording stopped there. What was said before can still be sent." | "L’enregistrement s’est arrêté là. Ce qui a été dit avant peut encore être envoyé.";
    NOT_RECORDED = "Nothing was recorded." | "Rien n’a été enregistré.";
    HEARD_IN_CALL = "The people in your call hear you too" | "L’appel vous entend aussi";
    DISCARD = "Delete the recording" | "Supprimer l’enregistrement";
    STOP = "Stop, to listen first" | "Arrêter, pour écouter avant";
    LISTEN = "Listen" | "Écouter";
    PAUSE = "Pause" | "Mettre en pause";
    LOADING = "Loading…" | "Chargement…";
    UNREADABLE = "This sound cannot be played here. It can still be opened outside." | "Ce son ne peut pas être lu ici. Il peut toujours être ouvert à l’extérieur.";
    OPEN_OUTSIDE = "Open outside" | "Ouvrir à l’extérieur";

    // The status of a voice channel.
    SET_STATUS = "Set a channel status" | "Définir un statut de salon";
    EDIT_STATUS = "Change the channel status" | "Modifier le statut du salon";
    STATUS = "Channel status" | "Statut du salon";
    STATUS_DETAIL = "Everybody sees it below the name of the channel, until the last person leaves." | "Tout le monde le voit sous le nom du salon, jusqu’à ce que la dernière personne parte.";
    STATUS_FIELD = "What is going on?" | "Que se passe-t-il ?";
    CLEAR_STATUS = "Remove the status" | "Retirer le statut";
    too_long(most) = "{most} characters at most." | "{most} caractères au plus.";

    // Soundboard.
    SOUNDBOARD = "Soundboard" | "Soundboard";
    SEARCH_SOUNDS = "Search for a sound" | "Rechercher un son";
    FAVOURITE_SOUNDS = "Favourites" | "Favoris";
    DEFAULT_SOUNDS = "Sounds of everybody" | "Sons pour tous";
    NO_SOUND = "No sound of that name" | "Aucun son de ce nom";
    NO_SOUNDS = "No sound yet" | "Aucun son pour l’instant";
    PREVIEW = "Listen for yourself" | "Écouter pour vous seul";
    ADD_FAVOURITE = "Add to favourites" | "Ajouter aux favoris";
    REMOVE_FAVOURITE = "Remove from favourites" | "Retirer des favoris";
    SOUNDBOARD_VOLUME = "Volume of the sounds" | "Volume des sons";
    SOUNDBOARD_VOLUME_DETAIL = "Of those that people play in a call, yours included. At zero, you hear none." | "De ceux que l’on joue dans un appel, vous compris. À zéro, vous n’en entendez aucun.";
    SOUNDS_FORBIDDEN = "You are not allowed to play sounds in this channel." | "Vous n’avez pas le droit de jouer des sons dans ce salon.";
    SOUNDS_SILENCED = "A moderator muted you: you cannot play sounds for now." | "Un modérateur a coupé votre micro : vous ne pouvez pas jouer de sons pour l’instant.";
    SOUNDS_DEAFENED = "You hear nobody: hear again to play sounds." | "Vous n’entendez personne : rétablissez le son pour en jouer.";
    SOUND_LOST = "Its server lost what allowed this sound" | "Son serveur n’a plus ce qui permettait ce son";
    SOUND_NITRO = "Discord keeps the sounds of other servers for Nitro" | "Discord réserve à Nitro les sons des autres serveurs";
    SOUND_AWAY = "Sounds of other servers are not allowed in this channel" | "Les sons des autres serveurs ne sont pas permis dans ce salon";

    // The sounds of a guild.
    SOUNDS = "Soundboard" | "Soundboard";
    SOUNDS_INTRO = "Short sounds that members play in voice channels: MP3 or OGG, 5.2 seconds and 512 KB at most." | "Des sons courts que les membres jouent dans les salons vocaux : MP3 ou OGG, 5,2 secondes et 512 Ko au plus.";
    sounds_used(count, most) = "{count} of {most} sounds" | "{count} sons sur {most}";
    ADD_SOUND = "Add a sound" | "Ajouter un son";
    EDIT_SOUND = "Edit the sound" | "Modifier le son";
    DELETE_SOUND_TEXT = "Nobody will be able to play it any more." | "Plus personne ne pourra le jouer.";
    SOUND_NAME = "Name, from 2 to 32 characters" | "Nom, de 2 à 32 caractères";
    SOUND_EMOJI = "Emoji" | "Émoji";
    SOUND_VOLUME = "Volume" | "Volume";
    SOUND_TOO_LARGE = "This file is over 512 KB." | "Ce fichier dépasse 512 Ko.";
    SOUND_TOO_LONG = "This sound lasts more than 5.2 seconds." | "Ce son dure plus de 5,2 secondes.";
    NOT_A_SOUND = "This is not an MP3 or OGG sound." | "Ce n’est pas un son MP3 ou OGG.";
    BAD_NAME = "A name has 2 to 32 characters." | "Un nom a de 2 à 32 caractères.";
    CHOOSE_EMOJI = "Choose an emoji" | "Choisir un émoji";
    added_by(name) = "Added by {name}" | "Ajouté par {name}";

    // Stages.
    KIND_STAGE = "Stage" | "Conférence";
    KIND_STAGE_D = "A few speak, the others listen" | "Quelques-uns parlent, les autres écoutent";
    NOT_LIVE = "This stage is not live yet" | "Cette conférence n’a pas commencé";
    NOT_LIVE_DETAIL = "People can already gather here." | "On peut déjà s’y réunir.";
    LIVE = "LIVE" | "EN DIRECT";
    START_STAGE = "Start the stage" | "Lancer la conférence";
    EDIT_STAGE = "Change the topic" | "Modifier le sujet";
    END_STAGE = "End the stage" | "Terminer la conférence";
    END_STAGE_TEXT = "The topic is taken away, and nobody is told any more that it is live. People stay until they leave." | "Le sujet est retiré, et plus rien n’annonce qu’elle est en direct. Les personnes présentes restent jusqu’à leur départ.";
    TOPIC = "What is it about?" | "De quoi parle-t-on ?";
    audience(count) = "Audience – {count}" | "Public – {count}";
    LISTENER = "{} listener" | "{} personne écoute";
    LISTENERS = "{} listeners" | "{} personnes écoutent";
    and_more(count) = "and {count} more" | "et {count} autres";
    NO_SPEAKER = "Nobody is speaking yet" | "Personne n’a encore pris la parole";
    asking(count) = "Hands raised – {count}" | "Mains levées – {count}";
    RAISE_HAND = "Ask to speak" | "Demander la parole";
    LOWER_HAND = "Lower your hand" | "Baisser la main";
    HAND_RAISED = "Your hand is raised: a moderator can let you speak." | "Votre main est levée : un modérateur peut vous donner la parole.";
    LISTENING = "You are in the audience: nobody hears you." | "Vous êtes dans le public : personne ne vous entend.";
    INVITED = "You are invited to speak. Your microphone opens if you accept." | "On vous invite à parler. Votre micro s’ouvre si vous acceptez.";
    ACCEPT = "Speak" | "Prendre la parole";
    REFUSE = "Stay in the audience" | "Rester dans le public";
    BECOME_SPEAKER = "Go on stage" | "Monter sur scène";
    BACK_TO_AUDIENCE = "Go back to the audience" | "Retourner dans le public";
    INVITE_TO_SPEAK = "Invite to speak" | "Inviter à parler";
    WAS_INVITED = "Invited to speak, has not answered yet" | "Invité à parler, n’a pas encore répondu";
    LET_SPEAK = "Let them speak" | "Donner la parole";
    SEND_TO_AUDIENCE = "Move to the audience" | "Renvoyer dans le public";
    START_STAGE_DETAIL = "Members see the topic below the channel." | "Les membres voient le sujet sous le salon.";
}
