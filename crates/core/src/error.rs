use std::io;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no such instance")]
    UnknownInstance,
    /// The instance is known but has no usable token: log in again.
    #[error("this instance is not logged in")]
    LoggedOut,
    /// The object the action is about is not known, or no longer.
    #[error("no such object")]
    NotFound,
    /// Everything the server or the network can answer, see [`turbocord_client::Error`].
    #[error(transparent)]
    Client(#[from] turbocord_client::Error),
    #[error("the system keyring failed: {0}")]
    Secrets(String),
    #[error("could not use the data directory: {0}")]
    Io(#[from] io::Error),
    /// No call there.
    #[error(transparent)]
    Call(#[from] crate::state::CallEnd),
    /// No video.
    #[error(transparent)]
    Video(#[from] crate::state::VideoEnd),
    #[error("sound: {0}")]
    Sound(#[from] turbocord_audio::Error),
    /// The application is closing.
    #[error("interrupted")]
    Interrupted,
}
