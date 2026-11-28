//! The Volume settings a user saved as their default (`volume.defaults`), one portable setting for
//! every chart: a Volume added to a chart starts from it, and the dialog's "Reset settings" goes
//! back to it. A write never replaces a value this build cannot read.

use super::Store;
use crate::model::indicators::VolumeSettings;

pub const KEY: &str = "volume.defaults";

impl Store {
    /// The saved Volume default; none when nothing is saved or the value cannot be read.
    pub fn volume_default(&self) -> Option<VolumeSettings> {
        self.setting(KEY)
    }

    /// Saves `settings` as the Volume default.
    pub fn save_volume_default(&self, settings: &VolumeSettings) -> rusqlite::Result<()> {
        self.setting_strict::<VolumeSettings>(KEY)?;
        self.set_setting(KEY, settings)
    }

    /// Forgets the saved default; nothing is written when there was none.
    pub fn remove_volume_default(&self) -> rusqlite::Result<()> {
        if self.setting_strict::<VolumeSettings>(KEY)?.is_some() {
            self.remove_setting(KEY)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_default_is_read_back_and_removed() {
        let store = Store::open_in_memory().expect("store");
        assert!(store.volume_default().is_none());
        let settings = VolumeSettings {
            ma_length: 9,
            show_ma: true,
            ..VolumeSettings::default()
        };
        store.save_volume_default(&settings).expect("saved");
        assert_eq!(store.volume_default(), Some(settings));
        store.remove_volume_default().expect("removed");
        assert!(store.volume_default().is_none());
    }
}
