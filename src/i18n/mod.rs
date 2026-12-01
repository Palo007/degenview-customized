//! English-only stand-in for the message layer: `tr!` and friends return their English text.
//! The real runtime (catalogs, locales) replaces this module in a later step.

pub mod datetime;
mod list;
mod template;
#[cfg(test)]
mod tests;

pub use list::{join_list, join_sentences};
pub use template::fill;

/// The language revision; it never changes with only English.
#[allow(dead_code)]
pub fn revision() -> u64 {
    0
}

/// A name inside a sentence: lowercase in English.
#[allow(dead_code)]
pub fn in_sentence(name: &str) -> String {
    name.to_lowercase()
}

/// The text of a message: its key in English.
pub fn translate(_context: &'static str, key: &'static str) -> &'static str {
    key
}

/// Text for a `static`, written down by `tr_noop!`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Marked(&'static str);

#[allow(dead_code)]
impl Marked {
    pub const EMPTY: Marked = Marked("");

    #[doc(hidden)]
    pub const fn new(text: &'static str) -> Self {
        Self(text)
    }

    pub fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    pub fn text(self) -> &'static str {
        self.0
    }

    /// The English text, the message's key.
    pub fn msgid(self) -> &'static str {
        self.0
    }
}

/// The text of a counted message: `one` for 1, `other` otherwise.
pub fn translate_counted(count: u64, one: &'static str, other: &'static str) -> &'static str {
    if count == 1 { one } else { other }
}

/// A message. See the module documentation.
macro_rules! tr {
    ($key:literal) => {{
        $crate::i18n::translate("", $key)
    }};
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        $crate::i18n::fill(
            $crate::i18n::translate("", $key),
            &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+],
        )
    }};
}

/// Text for a `static`: a [`Marked`].
macro_rules! tr_noop {
    ($key:literal) => {{
        $crate::i18n::Marked::new($key)
    }};
}

/// A message with a context.
#[allow(unused_macros)]
macro_rules! tr_c {
    ($context:literal, $key:literal) => {{
        $crate::i18n::translate($context, $key)
    }};
    ($context:literal, $key:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        $crate::i18n::fill(
            $crate::i18n::translate($context, $key),
            &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+],
        )
    }};
}

/// A counted message.
macro_rules! tr_n {
    ($count:expr, $one:literal, $other:literal $(, $name:ident = $value:expr)* $(,)?) => {{
        let count = ($count) as u64;
        $crate::i18n::fill(
            $crate::i18n::translate_counted(count, $one, $other),
            &[
                ("count", &count as &dyn ::std::fmt::Display)
                $(, (stringify!($name), &$value as &dyn ::std::fmt::Display))*
            ],
        )
    }};
}

#[allow(unused_imports)]
pub(crate) use {tr, tr_c, tr_n, tr_noop};
