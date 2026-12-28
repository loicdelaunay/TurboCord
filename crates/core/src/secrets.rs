//! Tokens and API keys, kept out of every file.

use crate::Error;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use turbocord_client::Token;

/// Where secrets outlive the application. Calls may block, for instance while
/// the system asks to unlock its keyring.
pub trait SecretStore: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<Token>, Error>;
    fn set(&self, name: &str, secret: &Token) -> Result<(), Error>;
    fn delete(&self, name: &str) -> Result<(), Error>;
}

/// The keyring of the system.
pub struct SystemKeyring;

const SERVICE: &str = "TurboCord";

impl SystemKeyring {
    fn entry(name: &str) -> Result<keyring::Entry, Error> {
        keyring::Entry::new(SERVICE, name).map_err(failed)
    }
}

/// Only the kind of failure: some of these errors contain the secret itself.
fn failed(error: keyring::Error) -> Error {
    Error::Secrets(match error {
        keyring::Error::BadEncoding(_) | keyring::Error::BadDataFormat(..) => "unreadable entry".into(),
        other => other.to_string(),
    })
}

impl SecretStore for SystemKeyring {
    fn get(&self, name: &str) -> Result<Option<Token>, Error> {
        match Self::entry(name)?.get_password() {
            Ok(secret) => Ok(Token::new(&secret).ok()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(failed(e)),
        }
    }

    fn set(&self, name: &str, secret: &Token) -> Result<(), Error> {
        Self::entry(name)?.set_password(secret.expose()).map_err(failed)
    }

    fn delete(&self, name: &str) -> Result<(), Error> {
        match Self::entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(failed(e)),
        }
    }
}

/// Forgets everything with the application. For tests, and for people who want no trace.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, Token>>);

impl SecretStore for MemoryStore {
    fn get(&self, name: &str) -> Result<Option<Token>, Error> {
        Ok(self.0.lock().get(name).cloned())
    }

    fn set(&self, name: &str, secret: &Token) -> Result<(), Error> {
        self.0.lock().insert(name.to_owned(), secret.clone());
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), Error> {
        self.0.lock().remove(name);
        Ok(())
    }
}

/// A store, and the memory used for what it refuses.
pub(crate) struct Secrets {
    store: Arc<dyn SecretStore>,
    session: MemoryStore,
    /// Some secret could not be stored: it lasts for the session.
    degraded: AtomicBool,
    /// Held to write, so that nothing changes between looking and deleting.
    writing: Mutex<()>,
}

impl Secrets {
    pub fn new(store: Arc<dyn SecretStore>) -> Self {
        Self { store, session: MemoryStore::default(), degraded: AtomicBool::new(false), writing: Mutex::default() }
    }

    pub fn degraded(&self) -> bool {
        self.degraded.load(Ordering::Relaxed)
    }

    fn failed(&self, error: &Error) {
        tracing::warn!("secrets last for this session only: {error}");
        self.degraded.store(true, Ordering::Relaxed);
    }

    pub fn get(&self, name: &str) -> Option<Token> {
        if let Ok(Some(secret)) = self.session.get(name) {
            return Some(secret);
        }
        self.store.get(name).unwrap_or_else(|e| {
            self.failed(&e);
            None
        })
    }

    pub fn set(&self, name: &str, secret: &Token) {
        let _writing = self.writing.lock();
        let refused = self.store.set(name, secret);
        let _ = match refused {
            Ok(()) => self.session.delete(name),
            Err(e) => {
                self.failed(&e);
                self.session.set(name, secret)
            }
        };
    }

    pub fn delete(&self, name: &str) {
        let _writing = self.writing.lock();
        self.erase(name);
    }

    /// Deletes a secret unless it is not, or no longer, the one expected. Returns
    /// whether another one is there.
    pub fn delete_only(&self, name: &str, expected: &Token) -> bool {
        let _writing = self.writing.lock();
        let replaced = self.get(name).is_some_and(|stored| stored != *expected);
        if !replaced {
            self.erase(name);
        }
        replaced
    }

    fn erase(&self, name: &str) {
        let _ = self.session.delete(name);
        if let Err(e) = self.store.delete(name) {
            self.failed(&e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Broken;
    impl SecretStore for Broken {
        fn get(&self, _: &str) -> Result<Option<Token>, Error> {
            Err(Error::Secrets("locked".into()))
        }
        fn set(&self, _: &str, _: &Token) -> Result<(), Error> {
            Err(Error::Secrets("locked".into()))
        }
        fn delete(&self, _: &str) -> Result<(), Error> {
            Err(Error::Secrets("locked".into()))
        }
    }

    #[test]
    fn a_newer_secret_is_not_deleted_for_the_former_one() {
        let secrets = Secrets::new(Arc::new(MemoryStore::default()));
        let (old, new) = (Token::new("old").unwrap(), Token::new("new").unwrap());
        secrets.set("a", &new);
        assert!(secrets.delete_only("a", &old));
        assert!(!secrets.delete_only("a", &new));
        assert!(secrets.get("a").is_none());
    }

    #[test]
    fn without_a_keyring_secrets_last_for_the_session() {
        let secrets = Secrets::new(Arc::new(Broken));
        assert!(!secrets.degraded());
        secrets.set("a", &Token::new("secret").unwrap());
        assert!(secrets.degraded());
        assert_eq!(secrets.get("a").unwrap().expose(), "secret");
        secrets.delete("a");
        assert!(secrets.get("a").is_none());
    }
}
