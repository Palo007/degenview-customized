//! The main window as it was at quit, so a launch opens it there again.

use super::window::Placement;
use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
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
    /// The window was fullscreen at quit. Older saved values have none: not fullscreen.
    #[serde(default)]
    pub fullscreen: bool,
    /// [`display_fingerprint`] of the screens the frame was saved on; 0 where unknown (older
    /// values, platforms that cannot say), which always trusts the position.
    #[serde(default)]
    pub displays: u64,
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
            fullscreen: false,
            displays: 0,
        }
    }

    pub fn with_fullscreen(mut self, fullscreen: bool) -> Self {
        self.fullscreen = fullscreen;
        self
    }

    pub fn on_displays(mut self, displays: u64) -> Self {
        self.displays = displays;
        self
    }

    /// The placement to open with, or none for a record that cannot be a real window. A position
    /// off any plausible screen is dropped (the OS places the window) but its size is kept.
    #[cfg(test)]
    fn placement(&self) -> Option<Placement> {
        self.placement_on(0, None)
    }

    /// Like [`Self::placement`], for the screens there are now (`displays` from
    /// [`display_fingerprint`], `area` the main screen's usable part in points). When both the
    /// saved and the current screens are known and differ, the saved position would be off or on
    /// another screen: the size (cut to the area) opens centered on the main screen instead.
    pub fn placement_on(&self, displays: u64, area: Option<Rect>) -> Option<Placement> {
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
        if self.displays != 0 && displays != 0 && self.displays != displays {
            return Some(match area {
                Some(area) => {
                    let size = size.min(area.size());
                    Placement {
                        position: Some(area.center() - size / 2.0),
                        size,
                    }
                }
                None => Placement {
                    position: None,
                    size,
                },
            });
        }
        Some(Placement { position, size })
    }
}

/// A number naming the screens attached now (count, size and arrangement), to tell whether a saved
/// position still belongs to them. 0 where the platform cannot say.
pub fn display_fingerprint() -> u64 {
    fingerprint(&os::screens())
}

/// The main screen's usable part in points (top-left origin), where known.
pub fn main_work_area(pixels_per_point: f32) -> Option<Rect> {
    os::work_area(pixels_per_point)
}

fn fingerprint(screens: &[i32]) -> u64 {
    if screens.is_empty() {
        return 0;
    }
    // FNV-1a: stable across builds, unlike the std hashers.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for value in screens {
        for byte in value.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash.max(1)
}

#[cfg(windows)]
mod os {
    use eframe::egui::{Rect, pos2};

    #[repr(C)]
    #[derive(Default)]
    struct WinRect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
        fn SystemParametersInfoW(action: u32, param: u32, data: *mut WinRect, flags: u32) -> i32;
    }

    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const SM_XVIRTUALSCREEN: i32 = 76;
    const SM_YVIRTUALSCREEN: i32 = 77;
    const SM_CXVIRTUALSCREEN: i32 = 78;
    const SM_CYVIRTUALSCREEN: i32 = 79;
    const SM_CMONITORS: i32 = 80;
    const SPI_GETWORKAREA: u32 = 0x0030;

    /// Monitor count, the primary's size and the virtual screen's rectangle, in pixels.
    pub fn screens() -> Vec<i32> {
        [
            SM_CMONITORS,
            SM_CXSCREEN,
            SM_CYSCREEN,
            SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
            SM_CXVIRTUALSCREEN,
            SM_CYVIRTUALSCREEN,
        ]
        // SAFETY: GetSystemMetrics takes any index and has no pointer arguments.
        .map(|index| unsafe { GetSystemMetrics(index) })
        .to_vec()
    }

    pub fn work_area(pixels_per_point: f32) -> Option<Rect> {
        let mut rect = WinRect::default();
        // SAFETY: `rect` is a valid RECT the call fills in.
        let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut rect, 0) };
        let scale = pixels_per_point;
        (ok != 0
            && scale.is_finite()
            && scale > 0.0
            && rect.right > rect.left
            && rect.bottom > rect.top)
            .then(|| {
                Rect::from_min_max(
                    pos2(rect.left as f32 / scale, rect.top as f32 / scale),
                    pos2(rect.right as f32 / scale, rect.bottom as f32 / scale),
                )
            })
    }
}

#[cfg(not(windows))]
mod os {
    use eframe::egui::Rect;

    pub fn screens() -> Vec<i32> {
        Vec::new()
    }

    pub fn work_area(_pixels_per_point: f32) -> Option<Rect> {
        None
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
    fn a_value_saved_before_fullscreen_and_displays_still_loads() {
        let old = r#"{"maximized":true,"position":[10.0,20.0],"size":[1500.0,950.0]}"#;
        let saved: SavedWindow = serde_json::from_str(old).unwrap();
        assert!(saved.maximized && !saved.fullscreen);
        assert_eq!(saved.displays, 0);
        assert_eq!(saved.placement().unwrap().position, Some(pos2(10.0, 20.0)));
        // Unknown saved screens always trust the position, whatever the screens are now.
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1040.0));
        assert_eq!(
            saved.placement_on(77, Some(area)).unwrap().position,
            Some(pos2(10.0, 20.0))
        );
    }

    #[test]
    fn fullscreen_round_trips() {
        let saved = SavedWindow::new(false, None, vec2(1500.0, 950.0))
            .with_fullscreen(true)
            .on_displays(9);
        let json = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<SavedWindow>(&json).unwrap(), saved);
    }

    #[test]
    fn the_same_displays_keep_the_position() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1040.0));
        let saved =
            SavedWindow::new(false, Some(pos2(120.0, 80.0)), vec2(1400.0, 900.0)).on_displays(5);
        let placement = saved.placement_on(5, Some(area)).unwrap();
        assert_eq!(placement.position, Some(pos2(120.0, 80.0)));
        assert_eq!(placement.size, vec2(1400.0, 900.0));
    }

    #[test]
    fn other_displays_center_the_size_cut_to_the_screen() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let saved =
            SavedWindow::new(false, Some(pos2(2500.0, 80.0)), vec2(1400.0, 900.0)).on_displays(5);
        let placement = saved.placement_on(6, Some(area)).unwrap();
        assert_eq!(placement.size, vec2(1280.0, 720.0));
        assert_eq!(placement.position, Some(pos2(0.0, 0.0)));
        let small = SavedWindow::new(false, Some(pos2(2500.0, 80.0)), vec2(1000.0, 640.0))
            .on_displays(5)
            .placement_on(6, Some(area))
            .unwrap();
        assert_eq!(small.position, Some(pos2(140.0, 40.0)));
        // No screen known: the OS places it, the size stays.
        let none = saved.placement_on(6, None).unwrap();
        assert_eq!(none.position, None);
        assert_eq!(none.size, vec2(1400.0, 900.0));
    }

    #[test]
    fn a_fingerprint_follows_the_screens_and_is_never_zero_when_known() {
        assert_eq!(fingerprint(&[]), 0);
        assert_ne!(fingerprint(&[2, 1920, 1080]), fingerprint(&[1, 1920, 1080]));
        assert_eq!(fingerprint(&[2, 1920, 1080]), fingerprint(&[2, 1920, 1080]));
        assert_ne!(fingerprint(&[0]), 0);
    }

    #[test]
    fn round_trips_through_json() {
        let saved = SavedWindow::new(true, Some(pos2(10.0, 20.0)), vec2(1500.0, 950.0));
        let json = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<SavedWindow>(&json).unwrap(), saved);
    }
}
