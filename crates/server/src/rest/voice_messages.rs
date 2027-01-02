//! What a voice message may hold: one sound with its length and its shape, and nothing else.

use crate::{
    error::{Error, Result},
    media::content_type,
    messages::{Draft, NewAttachment},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use turbocord_model::{MessageFlags, MessageReference};

/// Of the shape, in bytes.
const LONGEST_SHAPE: usize = 256;

/// Refuses what is no voice message, and takes from ordinary files what only these may say.
pub fn check(draft: &mut Draft) -> Result<()> {
    if !draft.flags.contains(MessageFlags::IS_VOICE_MESSAGE) {
        for file in &mut draft.attachments {
            (file.duration_secs, file.waveform) = (None, None);
        }
        return Ok(());
    }
    let forwards = matches!(draft.reference, Some(MessageReference { kind: 1, .. }));
    let more = !draft.content.trim().is_empty() || !draft.embeds.is_empty() || !draft.stickers.is_empty();
    if more || forwards || draft.poll.is_some() {
        return Err(Error::VOICE_MESSAGE_ALONE);
    }
    let [file] = &draft.attachments[..] else { return Err(Error::VOICE_MESSAGE_FILE) };
    // Without a name, it is the one given with the file.
    if file.filename.as_deref().is_some_and(|name| !content_type(name).starts_with("audio/")) {
        return Err(Error::VOICE_MESSAGE_FILE);
    }
    if !is_described(file) { Err(Error::VOICE_MESSAGE_METADATA) } else { Ok(()) }
}

fn is_described(file: &NewAttachment) -> bool {
    let shape = file.waveform.as_deref().and_then(|shape| BASE64_STANDARD.decode(shape).ok());
    file.duration_secs.is_some_and(|d| d.is_finite() && d >= 0.0) && shape.is_some_and(|s| s.len() <= LONGEST_SHAPE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_model::Snowflake;

    fn recorded() -> NewAttachment {
        NewAttachment {
            filename: Some("voice-message.ogg".into()),
            duration_secs: Some(2.5),
            waveform: Some("AP8Q".into()),
            ..Default::default()
        }
    }

    fn draft() -> Draft {
        Draft { flags: MessageFlags::IS_VOICE_MESSAGE, attachments: vec![recorded()], ..Default::default() }
    }

    #[test]
    fn a_voice_message_is_one_described_sound() {
        let code = |mut draft: Draft| match check(&mut draft) {
            Ok(()) => 0,
            Err(Error::Known(_, code, _)) => code,
            Err(_) => 1,
        };
        let file = |change: fn(&mut NewAttachment)| {
            let mut file = recorded();
            change(&mut file);
            code(Draft { attachments: vec![file], ..draft() })
        };
        assert_eq!(code(draft()), 0);
        assert_eq!(code(Draft { content: "words".into(), ..draft() }), 50159);
        assert_eq!(code(Draft { stickers: vec![Snowflake(1)], ..draft() }), 50159);
        let forwarded = MessageReference { kind: 1, ..Default::default() };
        assert_eq!(code(Draft { reference: Some(forwarded), ..draft() }), 50159);
        assert_eq!(code(Draft { attachments: Vec::new(), ..draft() }), 50160);
        assert_eq!(code(Draft { attachments: vec![recorded(), recorded()], ..draft() }), 50160);
        assert_eq!(file(|f| f.filename = Some("a.png".into())), 50160);
        assert_eq!(file(|f| f.duration_secs = None), 50161);
        assert_eq!(file(|f| f.duration_secs = Some(f64::NAN)), 50161);
        assert_eq!(file(|f| f.waveform = Some("not base64!".into())), 50161);
        assert_eq!(file(|f| f.waveform = Some("AAAA".repeat(100))), 50161, "more than 256 bytes");
    }

    #[test]
    fn other_files_do_not_pass_for_one() {
        let mut draft = Draft { flags: MessageFlags::empty(), ..draft() };
        check(&mut draft).unwrap();
        assert!(draft.attachments[0].duration_secs.is_none() && draft.attachments[0].waveform.is_none());
    }
}
