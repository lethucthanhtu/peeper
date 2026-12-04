//! Process-wide UI settings (language, theme mode, accent) that tests must not share.
//!
//! The app has one UI, so these are plain `static`s. Plain `cargo test` runs the unit tests as
//! threads of one process, and a test that switches the language or the accent would change
//! what a parallel test paints or reads. Under `cfg(test)` the same declaration is therefore a
//! `thread_local!`: every test thread starts from the default. Both forms are read with
//! `NAME.with(|v| ...)`.

/// A process-wide value with the `with` accessor of a `thread_local!` key.
#[cfg(not(test))]
pub struct Shared<T>(pub T);

#[cfg(not(test))]
impl<T> Shared<T> {
    pub fn with<R>(&'static self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.0)
    }
}

/// Declares a UI global: a `static` [`Shared`] in the app, a `thread_local!` under `cfg(test)`.
/// The initialiser must be a const expression.
macro_rules! ui_global {
    ($(#[$meta:meta])* static $name:ident: $ty:ty = $init:expr;) => {
        $(#[$meta])*
        #[cfg(not(test))]
        static $name: $crate::global::Shared<$ty> = $crate::global::Shared($init);
        #[cfg(test)]
        thread_local! {
            $(#[$meta])*
            static $name: $ty = const { $init };
        }
    };
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU8, Ordering};

    ui_global! {
        static VALUE: AtomicU8 = AtomicU8::new(1);
    }

    #[test]
    fn each_test_thread_starts_from_the_default() {
        VALUE.with(|v| v.store(7, Ordering::Relaxed));
        let other = std::thread::spawn(|| VALUE.with(|v| v.load(Ordering::Relaxed)))
            .join()
            .expect("thread");
        assert_eq!(other, 1);
        assert_eq!(VALUE.with(|v| v.load(Ordering::Relaxed)), 7);
    }

    #[test]
    fn the_language_set_by_one_test_does_not_reach_another() {
        crate::i18n::set_lang(crate::i18n::Lang::En);
        let other = std::thread::spawn(crate::i18n::current)
            .join()
            .expect("thread");
        assert_eq!(other, crate::i18n::Lang::Vi);
        crate::i18n::set_lang(crate::i18n::Lang::Vi);
    }
}
