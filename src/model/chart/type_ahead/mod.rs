//! Typing on a chart, as on TradingView: a number starts a timeframe ("5", "4h", "1D") and a
//! letter starts a symbol search ("btc"). Which picker the first keys open, and with what text.
//! Pure: the workspace decides when the keyboard is free and opens the picker.

#[cfg(test)]
mod tests;

/// The picker the typed text opens, holding the text to start it with.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TypeAhead {
    /// The timeframe picker, its field holding the text.
    Timeframe(String),
    /// The symbol picker, searching for the text.
    Symbol(String),
}

impl TypeAhead {
    /// What `typed`, the text struck on the chart this frame, opens. A digit opens the timeframe
    /// picker; a comma does too, without itself (TradingView's interval key); a letter opens the
    /// symbol search. Anything else (a space, punctuation, nothing) opens nothing, so the keys
    /// that mean something of their own on the chart keep it.
    pub fn of(typed: &str) -> Option<Self> {
        let typed: String = typed.chars().filter(|c| !c.is_control()).collect();
        let first = typed.chars().next()?;
        if first.is_ascii_digit() {
            Some(Self::Timeframe(typed))
        } else if first == ',' {
            Some(Self::Timeframe(typed[1..].trim_start().to_owned()))
        } else if first.is_alphabetic() {
            Some(Self::Symbol(typed))
        } else {
            None
        }
    }
}
