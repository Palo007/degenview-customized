//! Which hours a stock chart shows. TradingView's "Session" setting: **Regular** keeps the
//! exchange's main session, **Extended** adds the pre-market before it, the after-hours after
//! it and, on stocks traded through the night, the overnight session. Markets that trade round the clock (crypto, FX) have one session and no switch.
//! Plan: `docs/plans/session-regular-extended.md`.

use serde::{Deserialize, Serialize};

/// The hours a chart asks its source for. Charts saved before the setting existed read as
/// `Regular`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionMode {
    #[default]
    Regular,
    Extended,
}

/// The part of the trading day a bar opens in.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum SessionKind {
    Pre,
    Regular,
    Post,
    /// Between the after-hours and the next pre-market, on a stock a source trades through the
    /// night.
    Overnight,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_is_saved_in_snake_case_and_defaults_to_regular() {
        assert_eq!(SessionMode::default(), SessionMode::Regular);
        assert_eq!(
            serde_json::to_string(&SessionMode::Extended).unwrap(),
            "\"extended\""
        );
        assert_eq!(
            serde_json::from_str::<SessionMode>("\"regular\"").unwrap(),
            SessionMode::Regular
        );
    }
}
