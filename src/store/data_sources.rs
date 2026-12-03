//! The market data sources switched off in Settings ▸ Data sources, kept as one `setting` holding
//! their names. A source is on unless it is listed, so a source a later version adds starts on.

use super::Store;
use degenview_market_core::DataSource;

/// Where the list is kept (`sync::record::policy` keeps it local to this Mac).
pub const KEY: &str = "disabled_sources";

impl Store {
    /// The sources switched off. A name this build does not know is dropped.
    pub fn disabled_sources(&self) -> Vec<DataSource> {
        let names = self.setting::<Vec<String>>(KEY).unwrap_or_default();
        DataSource::ALL
            .into_iter()
            .filter(|source| {
                names.iter().any(|name| {
                    serde_json::from_value::<DataSource>(name.clone().into())
                        .is_ok_and(|named| named == *source)
                })
            })
            .collect()
    }

    pub fn set_disabled_sources(&self, sources: &[DataSource]) -> rusqlite::Result<()> {
        self.set_setting(KEY, &sources)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switched_off_sources_are_kept_by_name() {
        let store = Store::open_in_memory().expect("open");
        assert!(store.disabled_sources().is_empty());
        store
            .set_disabled_sources(&[DataSource::Okx, DataSource::CoinMarketCap])
            .unwrap();
        assert_eq!(
            store.setting::<Vec<String>>(KEY).unwrap(),
            ["okx", "coin_market_cap"]
        );
        assert_eq!(
            store.disabled_sources(),
            [DataSource::Okx, DataSource::CoinMarketCap]
        );
    }

    #[test]
    fn a_name_this_build_does_not_know_is_dropped() {
        let store = Store::open_in_memory().expect("open");
        store
            .set_setting(KEY, &["kalshi", "someFutureExchange"])
            .unwrap();
        assert_eq!(store.disabled_sources(), [DataSource::Kalshi]);
    }
}
