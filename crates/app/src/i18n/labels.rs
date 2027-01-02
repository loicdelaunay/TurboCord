//! What the components of `turbocord-ui` say.

use turbocord_ui::Label;
use turbocord_ui::emoji::{Group, Lang};

pub fn text(lang: Lang, label: Label) -> String {
    let fr = lang == Lang::French;
    let t = |en: &str, french: &str| if fr { french } else { en }.to_owned();
    let n = |count: u32, one: (&str, &str), many: (&str, &str)| {
        let single = count == 1 || (fr && count == 0);
        let (en, french) = if single { one } else { many };
        t(en, french).replace("{}", &count.to_string())
    };
    match label {
        Label::Online => t("Online", "En ligne"),
        Label::Idle => t("Idle", "Inactif"),
        Label::DoNotDisturb => t("Do not disturb", "Ne pas déranger"),
        Label::Offline => t("Offline", "Hors ligne"),
        Label::Unread => t("Unread", "Non lu"),
        Label::Mentions(c) => n(c, ("{} mention", "{} mention"), ("{} mentions", "{} mentions")),
        Label::Muted => t("Muted", "En sourdine"),
        Label::CreateChannel => t("Create channel", "Créer un salon"),
        Label::TypingCount(c) => {
            n(c, ("{} person typing", "{} personne écrit"), ("{} people typing", "{} personnes écrivent"))
        }
        Label::CloseTab => t("Close tab", "Fermer l’onglet"),
        Label::PinnedTab => t("Pinned", "Épinglé"),
        Label::NewTab => t("New tab", "Nouvel onglet"),
        Label::AllTabs => t("All tabs", "Tous les onglets"),
        Label::Sending => t("Sending…", "Envoi…"),
        Label::SendFailed => t("Not sent", "Non envoyé"),
        Label::Retry => t("Retry", "Réessayer"),
        Label::Deleted => t("Deleted message", "Message supprimé"),
        Label::NewMessages => t("New", "Nouveaux"),
        Label::React => t("Add reaction", "Ajouter une réaction"),
        Label::OriginalDeleted => t("Original message was deleted", "Le message d’origine a été supprimé"),
        Label::ShowSpoiler => t("Show spoiler", "Afficher le spoiler"),
        Label::Copy => t("Copy", "Copier"),
        Label::SpoilerTag => t("SPOILER", "SPOILER"),
        Label::ReactionCount(c) => n(c, ("{} reaction", "{} réaction"), ("{} reactions", "{} réactions")),
        Label::SuperReactionCount(c) => {
            n(c, ("{} super reaction", "{} super réaction"), ("{} super reactions", "{} super réactions"))
        }
        Label::Download => t("Download", "Télécharger"),
        Label::OpenImage => t("Open image", "Ouvrir l’image"),
        Label::PlayVideo => t("Play video", "Lire la vidéo"),
        Label::MoreImages(c) => format!("+{c}"),
        Label::Vote => t("Vote", "Voter"),
        Label::Votes(c) => n(c, ("{} vote", "{} vote"), ("{} votes", "{} votes")),
        Label::ColorCode => t("Colour code", "Code de la couleur"),
        Label::Percent(c) => t("{}%", "{}\u{202F}%").replace("{}", &c.to_string()),
        Label::PollEnded => t("Poll ended", "Sondage terminé"),
        Label::PollSelectSeveral => t("Select one or more answers", "Sélectionnez une ou plusieurs réponses"),
        Label::Attach => t("Attach", "Joindre"),
        Label::HideTyping => t("Hide that you are typing", "Cacher que vous écrivez"),
        Label::Translate => t("Translate what I write", "Traduire ce que j’écris"),
        Label::Gif => t("GIF", "GIF"),
        Label::Sticker => t("Stickers", "Autocollants"),
        Label::Emoji => t("Emoji", "Émojis"),
        Label::RecordVoice => t("Record a voice message", "Enregistrer un message vocal"),
        Label::Send => t("Send", "Envoyer"),
        Label::RemoveAttachment => t("Remove", "Retirer"),
        Label::LightenAttachment => t("Make it lighter", "Optimiser"),
        Label::EditAttachment => t("Name and description", "Nom et description"),
        Label::ReplyPing(true) => {
            t("Notifies the person. Click to stop.", "Notifie la personne. Cliquez pour ne plus le faire.")
        }
        Label::ReplyPing(false) => {
            t("Does not notify the person. Click to do it.", "Ne notifie pas la personne. Cliquez pour le faire.")
        }
        Label::Switch(true) => t("ON", "ACTIVÉ"),
        Label::Switch(false) => t("OFF", "DÉSACTIVÉ"),
        Label::ReplyingTo(name) => {
            if fr {
                format!("Réponse à {name}")
            } else {
                format!("Replying to {name}")
            }
        }
        Label::EditingMessage => t("Editing message", "Modification du message"),
        Label::Cancel => t("Cancel", "Annuler"),
        Label::SearchEmoji => t("Search emoji", "Rechercher un émoji"),
        Label::EmojiGroup(group) => match group {
            Group::Smileys => t("Smileys & emotion", "Émoticônes et émotions"),
            Group::People => t("People", "Personnes"),
            Group::Nature => t("Nature", "Nature"),
            Group::Food => t("Food & drink", "Nourriture et boissons"),
            Group::Travel => t("Travel & places", "Voyages et lieux"),
            Group::Activities => t("Activities", "Activités"),
            Group::Objects => t("Objects", "Objets"),
            Group::Symbols => t("Symbols", "Symboles"),
            Group::Flags => t("Flags", "Drapeaux"),
        },
        Label::FrequentlyUsed => t("Frequently used", "Fréquemment utilisés"),
        Label::NoResults => t("No results", "Aucun résultat"),
        Label::SkinTone(0) => t("No skin tone", "Sans couleur de peau"),
        Label::SkinTone(c) => format!("{} {c}", t("Skin tone", "Couleur de peau")),
        Label::Clear => t("Clear", "Effacer"),
        Label::Close => t("Close", "Fermer"),
        Label::Dismiss => t("Dismiss", "Ignorer"),
        Label::DragHandle => t("Drag handle", "Poignée"),
        Label::Loading => t("Loading…", "Chargement…"),
        Label::Results(c) => n(c, ("{} result", "{} résultat"), ("{} results", "{} résultats")),
        Label::ColumnTime => t("Time", "Heure"),
        Label::ColumnKind => t("Kind", "Type"),
        Label::ColumnTarget => t("Target", "Cible"),
        Label::ColumnStatus => t("Status", "État"),
        Label::ColumnDuration => t("Duration", "Durée"),
        Label::ColumnSize => t("Size", "Taille"),
        Label::FramesPerSecond => t("Frames/s", "Images/s"),
        Label::FrameTime => t("Last / worst", "Dernière / pire"),
        Label::ImageCache => t("Images", "Images"),
    }
}
