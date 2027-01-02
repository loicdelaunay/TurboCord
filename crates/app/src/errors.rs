//! Errors in words, for people.

use crate::{
    format,
    i18n::{Lang, errors as t},
};
use gpui_kit::SharedString;
use turbocord_core::{Error, client};

pub fn describe(error: &Error, lang: Lang) -> SharedString {
    let text = match error {
        Error::UnknownInstance => t::UNKNOWN_INSTANCE,
        Error::LoggedOut => t::LOGGED_OUT,
        Error::NotFound => t::NOT_FOUND,
        Error::Secrets(_) => t::SECRETS,
        Error::Io(_) => t::IO,
        Error::Interrupted => t::INTERRUPTED,
        Error::Call(why) => return crate::calls::end(why, lang).into(),
        Error::Video(why) => return crate::calls::video::end(why, lang).into(),
        Error::Sound(error) => return crate::calls::sound(error, lang).into(),
        Error::Client(e) => return of_client(e, lang),
    };
    text.get(lang).into()
}

fn of_client(error: &client::Error, lang: Lang) -> SharedString {
    use client::Error as E;
    let text = match error {
        E::Unauthorized => t::UNAUTHORIZED,
        E::Captcha => t::CAPTCHA_ACTION,
        E::MfaRequired(_) => t::MFA,
        E::Suspended => t::SUSPENDED,
        E::ConfirmLoginByEmail => t::CONFIRM_BY_EMAIL,
        E::RateLimited { retry_after: Some(delay) } => {
            return t::rate_limited(lang, format::duration(delay.as_secs().max(1))).into();
        }
        E::RateLimited { retry_after: None } => t::RATE_LIMITED,
        E::Indexing => t::INDEXING,
        E::Api { status, error: answer } => return api(error, *status, &answer.message, lang),
        E::Http(_) | E::WebSocket(_) => t::NETWORK,
        E::Timeout => t::TIMEOUT,
        E::Redirected | E::Decode { .. } | E::Protocol(_) => t::UNEXPECTED,
        E::File(_) => t::FILE,
        E::InvalidAddress => t::INVALID_ADDRESS,
        E::InsecureAddress => t::INSECURE,
        E::NotCompatible => t::NOT_COMPATIBLE,
        E::InvalidToken => t::INVALID_TOKEN,
        E::InvalidImage => t::INVALID_IMAGE,
        E::InvalidSound => crate::i18n::live::NOT_A_SOUND,
        E::Unsupported => t::UNSUPPORTED,
    };
    text.get(lang).into()
}

fn api(error: &client::Error, status: u16, message: &str, lang: Lang) -> SharedString {
    if let Some(field) = error.field_errors().into_iter().next() {
        return self::field(&field, lang);
    }
    match (error.api_code(), status) {
        (60008, _) => t::WRONG_CODE.get(lang).into(),
        (50001 | 50013, _) | (0, 403) => t::FORBIDDEN.get(lang).into(),
        (10006, _) => t::WRONG_INVITE.get(lang).into(),
        (40007, _) => t::BANNED.get(lang).into(),
        (40011, _) => t::OWNS_GUILDS.get(lang).into(),
        (50007, _) => t::NO_MESSAGES.get(lang).into(),
        (50009, _) => t::NOT_VERIFIED.get(lang).into(),
        (50020, _) => crate::i18n::admin::VANITY_TAKEN.get(lang).into(),
        (10057, _) => crate::i18n::admin::WRONG_TEMPLATE.get(lang).into(),
        (30001..=30099, _) => t::TOO_MANY.get(lang).into(),
        // A channel, or a message.
        (10003 | 10008, _) | (0, 404) => t::NOT_FOUND.get(lang).into(),
        (_, 500..) => t::SERVER_DOWN.get(lang).into(),
        _ => t::server(lang, message).into(),
    }
}

/// A refused field: in our words when the reason is known, else in the server's.
pub fn field(error: &client::FieldError, lang: Lang) -> SharedString {
    let text = match error.code.as_str() {
        "INVALID_LOGIN" | "PASSWORD_DOES_NOT_MATCH" => t::WRONG_LOGIN,
        "INVITE_INVALID" => t::WRONG_INVITE,
        "USERNAME_ALREADY_TAKEN" | "USERNAME_TOO_MANY_USERS" => t::NAME_TAKEN,
        "USERNAME_INVALID" | "USERNAME_INVALID_CONTAINS" => t::NAME_INVALID,
        "PASSWORD_BAD_LENGTH" => t::PASSWORD_LENGTH,
        "BASE_TYPE_REQUIRED" => t::REQUIRED,
        "EMAIL_ALREADY_REGISTERED" => t::EMAIL_TAKEN,
        _ => return t::server(lang, &error.message).into(),
    };
    text.get(lang).into()
}

/// Why logging in failed. A CAPTCHA has more ways around than elsewhere.
pub fn login(error: &Error, lang: Lang) -> SharedString {
    match error {
        Error::Client(client::Error::Captcha) => t::CAPTCHA.get(lang).into(),
        // Nobody is there yet to have rights or not.
        Error::Client(e @ client::Error::Api { status: 403, .. }) if e.api_code() == 0 => {
            t::LOGIN_REFUSED.get(lang).into()
        }
        _ => describe(error, lang),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_model::ApiError;

    fn api_error(status: u16, body: serde_json::Value) -> Error {
        let error: ApiError = serde_json::from_value(body).unwrap();
        Error::Client(client::Error::Api { status, error })
    }

    #[test]
    fn known_reasons_are_translated_and_others_quoted() {
        let taken = serde_json::json!({
            "code": 50035, "message": "Invalid Form Body",
            "errors": { "username": { "_errors": [{ "code": "USERNAME_ALREADY_TAKEN", "message": "x" }] } },
        });
        assert_eq!(describe(&api_error(400, taken), Lang::French), t::NAME_TAKEN.fr);
        let odd = serde_json::json!({ "code": 50035, "message": "Too odd" });
        assert_eq!(describe(&api_error(400, odd), Lang::English), "The server answered: Too odd");
        let gone = serde_json::json!({ "code": 10003, "message": "Unknown Channel" });
        assert_eq!(describe(&api_error(404, gone), Lang::French), t::NOT_FOUND.fr);
        assert_eq!(describe(&api_error(503, serde_json::json!({})), Lang::English), t::SERVER_DOWN.en);
        assert_eq!(login(&Error::Client(client::Error::Captcha), Lang::English), t::CAPTCHA.en);
        let blocked = api_error(403, serde_json::json!({}));
        assert_eq!(describe(&blocked, Lang::English), t::FORBIDDEN.en);
        assert_eq!(login(&blocked, Lang::English), t::LOGIN_REFUSED.en);
    }
}
