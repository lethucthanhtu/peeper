//! Puts a secret on the clipboard and takes it off again (ADR-0047).
//!
//! The copied token is excluded from Windows' clipboard history and cloud sync, and after
//! [`CLEAR_AFTER`] the clipboard is emptied if it still holds exactly that text. A clipboard the
//! user filled with something else in the meantime is left alone. A copy still pending when Peeper
//! exits is cleared by [`clear_now_if_unchanged`], so quitting never leaves the token behind. The
//! system clipboard is behind the [`Clipboard`] trait so the rule is tested with a fake one.

use std::sync::Mutex;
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

/// Wait before the second clear attempt: another program may hold the clipboard open for a moment.
const RETRY_AFTER: Duration = Duration::from_millis(150);

/// The hash of the copy that has not been cleared yet. The clipboard holds one thing, so a newer
/// copy replaces an older one.
static PENDING: Mutex<Option<[u8; 32]>> = Mutex::new(None);

fn pending() -> std::sync::MutexGuard<'static, Option<[u8; 32]>> {
    PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Empties `clip` only while it still holds `copied`; one retry if the first clear fails. True when
/// it was emptied.
pub fn clear_if_unchanged(clip: &mut dyn Clipboard, copied_hash: &[u8; 32]) -> bool {
    for attempt in 0..2 {
        match clip.text() {
            Some(now) if Sha256::digest(now.as_bytes()).as_slice() == copied_hash => {
                if clip.clear() {
                    return true;
                }
            }
            _ => return false,
        }
        if attempt == 0 {
            std::thread::sleep(RETRY_AFTER);
        }
    }
    false
}

/// Clears the copy that is still waiting for its timer, now. For app exit: the timer thread would
/// die with the process and leave the token on the clipboard. Does nothing when no copy is pending
/// or the user has copied something else since.
pub fn clear_now_if_unchanged() -> bool {
    clear_pending_with(open_system)
}

fn clear_pending_with(open: impl FnOnce() -> Option<Box<dyn Clipboard>>) -> bool {
    let Some(hash) = pending().take() else {
        return false;
    };
    open().is_some_and(|mut clip| clear_if_unchanged(clip.as_mut(), &hash))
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
        set.exclude_from_monitoring()
            .exclude_from_history()
            .exclude_from_cloud()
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
    *pending() = Some(copied_hash);
    std::thread::Builder::new()
        .name("mcp-clipboard".to_owned())
        .spawn(move || {
            std::thread::sleep(after);
            // Another copy, or app exit, may have taken this one already.
            let mine = {
                let mut slot = pending();
                if *slot == Some(copied_hash) {
                    slot.take()
                } else {
                    None
                }
            };
            if let (Some(hash), Some(mut clip)) = (mine, open()) {
                clear_if_unchanged(clip.as_mut(), &hash);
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
        let _serial = serial();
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
        let _serial = serial();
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
        let _serial = serial();
        let hash = Sha256::digest(secret().expose_secret().as_bytes()).into();
        let handle = clear_later_with(hash, Duration::from_millis(1), || None).expect("thread");
        handle.join().expect("join");
    }

    /// A clipboard whose first clear fails, as when another program holds it open.
    struct Flaky {
        inner: Fake,
        failures_left: u32,
    }

    impl Clipboard for Flaky {
        fn text(&mut self) -> Option<String> {
            self.inner.text()
        }

        fn clear(&mut self) -> bool {
            if self.failures_left > 0 {
                self.failures_left -= 1;
                return false;
            }
            self.inner.clear()
        }
    }

    /// The pending hash is process-wide, so every test that touches it takes this lock.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn a_clear_that_fails_once_is_retried() {
        let hash = Sha256::digest(secret().expose_secret().as_bytes()).into();
        let mut clip = Flaky {
            inner: Fake::holding("pmcp_fake_token_for_tests"),
            failures_left: 1,
        };
        assert!(clear_if_unchanged(&mut clip, &hash));
        assert_eq!(clip.inner.now(), None);
        let mut stuck = Flaky {
            inner: Fake::holding("pmcp_fake_token_for_tests"),
            failures_left: 2,
        };
        assert!(!clear_if_unchanged(&mut stuck, &hash), "only one retry");
    }

    #[test]
    fn exit_clears_a_copy_whose_timer_has_not_fired() {
        let _serial = serial();
        let clip = Fake::holding("pmcp_fake_token_for_tests");
        let shared = clip.clone();
        *pending() = Some(Sha256::digest(secret().expose_secret().as_bytes()).into());
        assert!(clear_pending_with(move || Some(
            Box::new(clip) as Box<dyn Clipboard>
        )));
        assert_eq!(shared.now(), None);
        assert!(!clear_pending_with(|| None), "nothing is pending any more");
    }

    #[test]
    fn exit_keeps_what_the_user_copied_since() {
        let _serial = serial();
        let clip = Fake::holding("my own text");
        let shared = clip.clone();
        *pending() = Some(Sha256::digest(secret().expose_secret().as_bytes()).into());
        assert!(!clear_pending_with(move || Some(
            Box::new(clip) as Box<dyn Clipboard>
        )));
        assert_eq!(shared.now().as_deref(), Some("my own text"));
    }
    #[test]
    fn the_hint_tells_the_user_the_real_clearing_time_in_both_languages() {
        use crate::i18n::{self, Key, Lang};
        let seconds = CLEAR_AFTER.as_secs().to_string();
        for lang in [Lang::En, Lang::Vi] {
            let hint = i18n::tr(lang, Key::McpHttpCopyHint);
            assert!(hint.contains(&seconds), "{lang:?}: {hint}");
        }
    }
}
