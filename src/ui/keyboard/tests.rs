use super::catalog::{GROUPS, Keys};
use super::*;
use crate::ui::shortcut::tests::ALL;

/// Each chord the catalog shows, as its labels on a Mac and elsewhere.
fn listed() -> Vec<(String, String)> {
    GROUPS
        .iter()
        .flat_map(|group| group.rows)
        .filter_map(|row| match row.keys {
            Keys::Chord(shortcut) => Some((shortcut.label_for(true), shortcut.label_for(false))),
            Keys::Key(_) | Keys::Typed(_) => None,
        })
        .collect()
}

#[test]
fn every_shortcut_of_the_table_is_listed() {
    let listed = listed();
    for (name, shortcut) in ALL {
        let labels = (shortcut.label_for(true), shortcut.label_for(false));
        assert!(
            listed.contains(&labels),
            "{name} ({labels:?}) is not on the sheet"
        );
    }
}

#[test]
fn no_action_is_listed_twice_in_a_group() {
    for group in GROUPS {
        let mut seen = Vec::new();
        for row in group.rows {
            assert!(
                !seen.contains(&row.action),
                "{} lists {} twice",
                group.title,
                row.action
            );
            seen.push(row.action);
        }
    }
}

#[test]
fn a_chord_is_its_caps_on_each_platform() {
    assert_eq!(caps("Ctrl+Shift+S", false), ["Ctrl", "Shift", "S"]);
    assert_eq!(caps("Alt+R", false), ["Alt", "R"]);
    assert_eq!(caps("F1", false), ["F1"]);
    assert_eq!(caps("⇧⌘S", true), ["⇧", "⌘", "S"]);
    assert_eq!(caps("⌃⌥H", true), ["⌃", "⌥", "H"]);
    assert_eq!(caps("⌘,", true), ["⌘", ","]);
    assert_eq!(caps("F12", true), ["F12"]);
}

#[test]
fn the_filter_matches_words_of_the_action_the_group_or_the_keys() {
    let row = |action: &str| {
        GROUPS
            .iter()
            .flat_map(|group| group.rows.iter().map(move |row| (group, row)))
            .find(|(_, row)| row.action == action)
            .expect("listed")
    };
    let (group, reset) = row("Reset chart view");
    assert!(reset.matches(group, ""));
    assert!(reset.matches(group, "reset"));
    assert!(reset.matches(group, "CHART reset"));
    assert!(reset.matches(group, "r"));
    assert!(!reset.matches(group, "watchlist"));
    let (group, next) = row("Next market");
    assert!(next.matches(group, "watchlist space"));
    let (group, symbol) = row("Change symbol");
    assert!(symbol.matches(group, "letter"));
}

/// Pictures of the sheet, open, filtered and with nothing matching, in both themes. Run by hand
/// with `DEGENVIEW_GALLERY_DIR` set.
#[test]
#[ignore]
fn gallery_of_the_shortcuts_sheet() {
    use crate::ui::render_tests::{Screen, gallery_dir};
    if gallery_dir().is_none() {
        return;
    }
    let _restore = theme::RestoreDefaultTheme;
    for (name, query) in [("open", ""), ("filtered", "watch"), ("none", "zzz")] {
        for light in [false, true] {
            let mut screen = Screen::new(vec2(900.0, 760.0));
            screen.ctx.set_theme(if light {
                egui::ThemePreference::Light
            } else {
                egui::ThemePreference::Dark
            });
            let id = Id::unique("shortcuts-gallery");
            screen.ctx.data_mut(|data| {
                data.insert_temp(
                    id,
                    State {
                        open: true,
                        query: query.to_owned(),
                        focused: true,
                    },
                );
            });
            let mut last = None;
            for _ in 0..5 {
                last = Some(screen.run(Vec::new(), |ui| {
                    theme::sync(ui.ctx());
                    show(ui.ctx(), id);
                }));
            }
            screen.save(
                &format!("shortcuts-{name}-{}", if light { "light" } else { "dark" }),
                last.expect("ran"),
            );
        }
    }
}
