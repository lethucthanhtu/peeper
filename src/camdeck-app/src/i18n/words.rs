//! The `words!` macro: one line per string keeps the English and Vietnamese pairs together.
//!
//! Declared first in `i18n/mod.rs` with `#[macro_use]`, so every words module can use it.

/// Picks the words of the current language. One line per string keeps the pairs together.
macro_rules! words {
    ($(#[$doc:meta])* $name:ident, $name_in:ident, $en:expr, $vi:expr) => {
        $(#[$doc])*
        pub fn $name() -> &'static str {
            $name_in(current())
        }

        #[doc = concat!("Same as [`", stringify!($name), "`], in a chosen language.")]
        pub fn $name_in(lang: Lang) -> &'static str {
            match lang {
                Lang::En => $en,
                Lang::Vi => $vi,
            }
        }
    };
}
