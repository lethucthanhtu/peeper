//! Puts a secret on the clipboard and takes it off again (ADR-0047).
//!
//! The copied token is excluded from Windows' clipboard history and cloud sync, and after
//! [`CLEAR_AFTER`] the clipboard is emptied if it still holds exactly that text. A clipboard the
//! user filled with something else in the meantime is left alone. The system clipboard is behind
//! the [`Clipboard`] trait so the rule is tested with a fake one.

use std::thread::JoinHandle;
use std::time::Duration;

use secrecy::{ExposeSecret as _, SecretString};
use sha2::{Digest, Sha256};

/// How long a copied token stays on the clipboard.
pub const CLEAR_AFTER: Duration = Duration::from_secs(30);

/// The two things the clearing rule needs from a clipboard.
pub trait Clipboard {
    /// The text on the clipboard, or `None` when there is none or it cannot be read.
    fn text(&mut self) -> Option<String>;
    /// Empties the clipboard; false when that failed.
    fn clear(&mut self) -> bool;
}

/// Empties `clip` only while it still holds `copied`. True when it was emptied.
pub fn clear_if_unchanged(clip: &mut dyn Clipboard, copied_hash: &[u8; 32]) -> bool {
    match clip.text() {
        Some(now) if Sha256::digest(now.as_bytes()).as_slice() == copied_hash => clip.clear(),
        _ => false,
    }
}

struct System(arboard::Clipboard);

impl Clipboard for System {
    fn text(&mut self) -> Option<String> {
        self.0.get_text().ok()
    }

    fn clear(&mut self) -> bool {
        self.0.clear().is_ok()
    }
}

fn open_system() -> Option<Box<dyn Clipboard>> {
    let clip = arboard::Clipboard::new().ok()?;
    Some(Box::new(System(clip)))
}

/// Copies `secret` so that Windows keeps it out of the clipboard history and the cloud
/// clipboard. False when the system clipboard could not be used.
pub fn put_secret(secret: &SecretString) -> bool {
    let Ok(mut clip) = arboard::Clipboard::new() else {
        return false;
    };
    let set = clip.set();
    #[cfg(windows)]
    let set = {
        use arboard::SetExtWindows as _;
        set.exclude_from_history().exclude_from_cloud()
    };
    set.text(secret.expose_secret().to_owned()).is_ok()
}

/// After `after`, clears the clipboard `open` returns if it still holds `copied`. Runs on its own
/// thread, which holds the secret until then; `None` when no thread could be started.
pub fn clear_later_with(
    copied_hash: [u8; 32],
    after: Duration,
    open: impl FnOnce() -> Option<Box<dyn Clipboard>> + Send + 'static,
) -> Option<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("mcp-clipboard".to_owned())
        .spawn(move || {
            std::thread::sleep(after);
            if let Some(mut clip) = open() {
                clear_if_unchanged(clip.as_mut(), &copied_hash);
            }
        })
        .ok()
}

/// [`clear_later_with`] on the system clipboard, after [`CLEAR_AFTER`].
pub fn clear_later(copied: SecretString) {
    let hash = Sha256::digest(copied.expose_secret().as_bytes()).into();
    drop(clear_later_with(hash, CLEAR_AFTER, open_system));
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct Fake {
        text: Arc<Mutex<Option<String>>>,
        clear_fails: bool,
    }

    impl Fake {
        fn holding(text: &str) -> Self {
            Self {
                text: Arc::new(Mutex::new(Some(text.to_owned()))),
                clear_fails: false,
            }
        }

        fn now(&self) -> Option<String> {
            self.text.lock().expect("lock").clone()
        }
    }

    impl Clipboard for Fake {
        fn text(&mut self) -> Option<String> {
            self.text.lock().expect("lock").clone()
        }

        fn clear(&mut self) -> bool {
            if self.clear_fails {
                return false;
            }
            *self.text.lock().expect("lock") = None;
            true
        }
    }

    fn secret() -> SecretString {
        SecretString::from("pmcp_fake_token_for_tests".to_owned())
    }

    #[test]
    fn the_token_is_cleared_while_it_is_still_on_the_clipboard() {
        let mut clip = Fake::holding("pmcp_fake_token_for_tests");
        let hash = Sha256::digest(secret().expose_secret().as_bytes()).into();
        assert!(clear_if_unchanged(&mut clip, &hash));
        assert_eq!(clip.now(), None);
    }

    #[test]
    fn something_the_user_copied_since_is_left_alone() {
        let mut clip = Fake::holding("my own text");
        let hash = Sha256::digest(secret().expose_secret().as_bytes()).into();
        assert!(!clear_if_unchanged(&mut clip, &hash));
        assert_eq!(clip.now().as_deref(), Some("my own text"));
    }

    #[test]
    fn a_clipboard_without_text_is_left_alone() {
        let mut clip = Fake::default();
        let hash = Sha256::digest(secret().expose_secret().as_bytes()).into();
        assert!(!clear_if_unchanged(&mut clip, &hash));
    }

    #[test]
    fn a_failed_clear_is_reported_not_raised() {
        let mut clip = Fake::holding("pmcp_fake_token_for_tests");
        clip.clear_fails = true;
        let hash = Sha256::digest(secret().expose_secret().as_bytes()).into();
        assert!(!clear_if_unchanged(&mut clip, &hash));
        assert!(clip.now().is_some());
    }

    #[test]
    fn the_timer_clears_a_clipboard_that_still_holds_the_token() {
        let clip = Fake::holding("pmcp_fake_token_for_tests");
        let shared = clip.clone();
        let hash = Sha256::digest(secret().expose_secret().as_bytes()).into();
        let handle = clear_later_with(hash, Duration::from_millis(10), move || {
            Some(Box::new(clip) as Box<dyn Clipboard>)
        })
        .expect("thread");
        handle.join().expect("join");
        assert_eq!(shared.now(), None);
    }

    #[test]
    fn the_timer_keeps_what_the_user_copied_meanwhile() {
        let clip = Fake::holding("pmcp_fake_token_for_tests");
        let shared = clip.clone();
        *shared.text.lock().expect("lock") = Some("something else".to_owned());
        let hash = Sha256::digest(secret().expose_secret().as_bytes()).into();
        let handle = clear_later_with(hash, Duration::from_millis(10), move || {
            Some(Box::new(clip) as Box<dyn Clipboard>)
        })
        .expect("thread");
        handle.join().expect("join");
        assert_eq!(shared.now().as_deref(), Some("something else"));
    }

    #[test]
    fn an_unavailable_clipboard_ends_the_timer_quietly() {
        let hash = Sha256::digest(secret().expose_secret().as_bytes()).into();
        let handle = clear_later_with(hash, Duration::from_millis(1), || None).expect("thread");
        handle.join().expect("join");
    }
}
