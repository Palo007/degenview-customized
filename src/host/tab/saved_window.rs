//! The main window as it was at quit, so a launch opens it there again.

use super::window::Placement;
use eframe::egui::{Pos2, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

/// The `setting` key holding a [`SavedWindow`]. Device-local: screens differ per Mac.
pub const KEY: &str = "window.main";

/// Where the first window was, and whether it was maximized. The frame is the last one the window
/// had while it was neither maximized, minimized nor fullscreen, so un-maximizing after a launch
/// lands where the user left it.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct SavedWindow {
    pub maximized: bool,
    /// The window's outer top-left in points; none where the platform hides positions.
    pub position: Option<[f32; 2]>,
    /// The inner size in points.
    pub size: [f32; 2],
}

impl SavedWindow {
    const MIN_SIZE: Vec2 = vec2(960.0, 620.0);
    const MAX_SIZE: Vec2 = vec2(8192.0, 8192.0);
    /// A corner further out than this is a display that is gone, or garbage: the OS would place
    /// the window where nobody can reach its title bar.
    const X_RANGE: (f32, f32) = (-4000.0, 8000.0);
    const Y_RANGE: (f32, f32) = (0.0, 4000.0);

    pub fn new(maximized: bool, position: Option<Pos2>, size: Vec2) -> Self {
        Self {
            maximized,
            position: position.map(|position| [position.x, position.y]),
            size: [size.x, size.y],
        }
    }

    /// The placement to open with, or none for a record that cannot be a real window. A position
    /// off any plausible screen is dropped (the OS places the window) but its size is kept.
    pub fn placement(&self) -> Option<Placement> {
        let [width, height] = self.size;
        if !(width.is_finite() && height.is_finite()) {
            return None;
        }
        let size = vec2(width, height).max(Self::MIN_SIZE).min(Self::MAX_SIZE);
        let position = self.position.and_then(|[x, y]| {
            let reachable = x.is_finite()
                && y.is_finite()
                && (Self::X_RANGE.0..=Self::X_RANGE.1).contains(&x)
                && (Self::Y_RANGE.0..=Self::Y_RANGE.1).contains(&y);
            reachable.then(|| pos2(x, y))
        });
        Some(Placement { position, size })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_frame_opens_where_it_was() {
        let saved = SavedWindow::new(false, Some(pos2(120.0, 80.0)), vec2(1400.0, 900.0));
        let placement = saved.placement().unwrap();
        assert_eq!(placement.position, Some(pos2(120.0, 80.0)));
        assert_eq!(placement.size, vec2(1400.0, 900.0));
    }

    #[test]
    fn a_second_screen_to_the_left_is_reachable() {
        let saved = SavedWindow::new(false, Some(pos2(-1800.0, 40.0)), vec2(1200.0, 800.0));
        assert_eq!(
            saved.placement().unwrap().position,
            Some(pos2(-1800.0, 40.0))
        );
    }

    #[test]
    fn an_unreachable_corner_is_dropped_but_the_size_kept() {
        for position in [
            pos2(-32000.0, -32000.0),
            pos2(100.0, -300.0),
            pos2(f32::NAN, 0.0),
        ] {
            let saved = SavedWindow::new(false, Some(position), vec2(1300.0, 850.0));
            let placement = saved.placement().unwrap();
            assert_eq!(placement.position, None);
            assert_eq!(placement.size, vec2(1300.0, 850.0));
        }
    }

    #[test]
    fn sizes_are_kept_within_what_a_window_can_be() {
        let tiny = SavedWindow::new(false, None, vec2(10.0, 10.0))
            .placement()
            .unwrap();
        assert_eq!(tiny.size, SavedWindow::MIN_SIZE);
        let huge = SavedWindow::new(false, None, vec2(90000.0, 90000.0))
            .placement()
            .unwrap();
        assert_eq!(huge.size, SavedWindow::MAX_SIZE);
        assert!(
            SavedWindow::new(false, None, vec2(f32::NAN, 800.0))
                .placement()
                .is_none()
        );
    }

    #[test]
    fn round_trips_through_json() {
        let saved = SavedWindow::new(true, Some(pos2(10.0, 20.0)), vec2(1500.0, 950.0));
        let json = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<SavedWindow>(&json).unwrap(), saved);
    }
}
