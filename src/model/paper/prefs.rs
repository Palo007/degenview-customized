//! How the user wants paper trading to behave on this Mac. Local (`paper.prefs` is never synced):
//! whether this Mac makes a sound is not another Mac's business.

use serde::{Deserialize, Serialize};

pub const KEY: &str = "paper.prefs";

/// What a replay account starts with unless the user chose otherwise.
pub const DEFAULT_REPLAY_BALANCE: f64 = 100_000.0;

fn default_replay_balance() -> f64 {
    DEFAULT_REPLAY_BALANCE
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct PaperPrefs {
    /// Play a sound when a paper order is filled.
    pub fill_sound: bool,
    /// The cash a replay account starts with. It lives in memory only and starts over whenever a
    /// replay ends or steps back.
    #[serde(default = "default_replay_balance")]
    pub replay_balance: f64,
}

impl PaperPrefs {
    /// The replay balance, at least 1 (a saved zero, negative or non-number would make an account
    /// that cannot trade).
    pub fn replay_balance(&self) -> f64 {
        if self.replay_balance.is_finite() {
            self.replay_balance.max(1.0)
        } else {
            DEFAULT_REPLAY_BALANCE
        }
    }
}

impl Default for PaperPrefs {
    fn default() -> Self {
        Self {
            fill_sound: true,
            replay_balance: DEFAULT_REPLAY_BALANCE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sound_is_on_by_default_and_for_a_value_saved_without_it() {
        assert!(PaperPrefs::default().fill_sound);
        let saved: PaperPrefs = serde_json::from_str("{}").unwrap();
        assert!(saved.fill_sound);
    }

    #[test]
    fn a_choice_survives_a_round_trip() {
        let muted = PaperPrefs {
            fill_sound: false,
            replay_balance: 5_000.0,
        };
        let text = serde_json::to_string(&muted).unwrap();
        assert_eq!(serde_json::from_str::<PaperPrefs>(&text).unwrap(), muted);
    }

    #[test]
    fn old_prefs_read_the_default_replay_balance() {
        let saved: PaperPrefs = serde_json::from_str(r#"{"fill_sound":false}"#).unwrap();
        assert!(!saved.fill_sound);
        assert_eq!(saved.replay_balance, 100_000.0);
    }

    #[test]
    fn a_replay_balance_is_at_least_one() {
        let prefs = |replay_balance| PaperPrefs {
            replay_balance,
            ..PaperPrefs::default()
        };
        assert_eq!(prefs(0.0).replay_balance(), 1.0);
        assert_eq!(prefs(-5.0).replay_balance(), 1.0);
        assert_eq!(prefs(f64::NAN).replay_balance(), DEFAULT_REPLAY_BALANCE);
        assert_eq!(prefs(2_500.0).replay_balance(), 2_500.0);
    }
}
