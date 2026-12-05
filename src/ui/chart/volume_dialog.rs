//! The Volume indicator's settings dialog, TradingView's layout on the shared dialog shell: Inputs
//! (the moving average's length, colour by previous close), Style (bar colours, the Volume MA line,
//! output values) and Visibility tabs, a Defaults menu, Cancel and OK. Edits reach the chart live
//! as a preview; the workspace keeps the original to put back on Cancel and records one undo step
//! on OK. TradingView's Precision, Labels on price scale and Inputs in status line rows are left
//! out: the volume band has no price scale of its own.

use crate::model::chart::kind::Rgba;
use crate::model::indicators::VolumeSettings;
use crate::ui::chart::visibility_form;
use crate::ui::icons::Icon;
use crate::ui::kit::{self, DialogAction, DialogState, SettingsDialog, StrokeEdit, StrokeLook};
use crate::ui::theme;
use eframe::egui::color_picker::Alpha;
use eframe::egui::{self, Color32, Context, Id, Key, Ui, vec2};
use std::cell::Cell;

const WIDTH: f32 = 440.0;
/// The longest moving average the field takes.
pub const MAX_LENGTH: usize = 500;
/// The widest line the stroke popup can set, in points.
const MAX_WIDTH: f32 = 10.0;
/// The label column of the rows under a checkbox.
const SUB_LABEL: f32 = 136.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Tab {
    Inputs,
    Style,
    Visibility,
}

const TABS: [(Tab, &str); 3] = [
    (Tab::Inputs, "Inputs"),
    (Tab::Style, "Style"),
    (Tab::Visibility, "Visibility"),
];

/// What the dialog wants after a frame.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Still open; the draft when it changed since the last frame, for the chart to show.
    Open(Option<VolumeSettings>),
    Cancel,
    Ok(VolumeSettings),
    /// The Defaults menu asked to save or forget the user's default; the dialog stays open.
    Defaults(DefaultsRequest),
}

/// A change to the saved Volume default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DefaultsRequest {
    /// Save these settings as the default.
    Save(VolumeSettings),
    /// Forget the saved default.
    Remove,
}

#[derive(Clone, Copy)]
enum MenuRequest {
    Reset,
    Save,
    Remove,
}

pub struct VolumeSettingsDialog {
    chart_id: u64,
    /// The settings as they were when the dialog opened: what Cancel puts back.
    original: VolumeSettings,
    draft: VolumeSettings,
    /// The draft the chart last got.
    sent: VolumeSettings,
    /// The chart's up and down colours, which an unset Growing or Falling colour follows.
    up_down: (Color32, Color32),
    state: DialogState<Tab>,
    /// The default the user saved, which "Reset settings" goes back to.
    saved: Option<VolumeSettings>,
    /// A Defaults request a test makes without clicking the menu.
    #[cfg(test)]
    injected: Option<DefaultsRequest>,
}

impl VolumeSettingsDialog {
    pub fn open(chart_id: u64, original: VolumeSettings, up_down: (Color32, Color32)) -> Self {
        Self {
            chart_id,
            original,
            draft: original,
            sent: original,
            up_down,
            state: DialogState::new(Tab::Inputs),
            saved: None,
            #[cfg(test)]
            injected: None,
        }
    }

    #[cfg(test)]
    pub fn request_for_test(&mut self, request: DefaultsRequest) {
        self.injected = Some(request);
    }

    /// Tells the dialog the default the user has saved (or none), for its Defaults menu.
    pub fn set_saved_default(&mut self, saved: Option<VolumeSettings>) {
        self.saved = saved;
    }

    pub fn chart_id(&self) -> u64 {
        self.chart_id
    }

    pub fn original(&self) -> VolumeSettings {
        self.original
    }

    #[cfg(test)]
    pub fn set_draft_for_test(&mut self, change: impl FnOnce(&mut VolumeSettings)) {
        change(&mut self.draft);
    }

    pub fn show(&mut self, ctx: &Context) -> Outcome {
        let id = Id::unique(("volume-settings-dialog", self.chart_id));
        let request = Cell::new(None);
        let has_saved = self.saved.is_some();
        let mut draft = self.draft;
        let mut state = self.state.clone();
        let up_down = self.up_down;
        let action = SettingsDialog {
            id,
            title: "Volume",
            rename: None,
            tabs: &TABS,
            width: WIDTH,
            blocked: false,
            live: false,
        }
        .show(
            ctx,
            &mut state,
            |ui, tab| match tab {
                Tab::Inputs => inputs_tab(ui, id, &mut draft),
                Tab::Style => style_tab(ui, id, &mut draft, up_down),
                Tab::Visibility => {
                    visibility_form::show(ui, &mut draft.visibility);
                }
            },
            |ui| defaults_menu(ui, has_saved, &request),
        );
        self.state = state;
        self.draft = draft;
        if let Some(MenuRequest::Reset) = request.get() {
            self.draft = self.saved.unwrap_or_default();
            // A number typed into the length field would otherwise stay on screen.
            let field = id.with("length").with("field");
            ctx.data_mut(|data| data.remove::<String>(field));
            ctx.memory_mut(|memory| memory.surrender_focus(field));
        }
        #[cfg(test)]
        if let Some(injected) = self.injected.take() {
            return Outcome::Defaults(injected);
        }
        match request.get() {
            // The draft is still previewed: `sent` is left, so the next frame sends it.
            Some(MenuRequest::Save) => {
                return Outcome::Defaults(DefaultsRequest::Save(self.draft));
            }
            Some(MenuRequest::Remove) => return Outcome::Defaults(DefaultsRequest::Remove),
            _ => {}
        }
        match action {
            DialogAction::Cancel => Outcome::Cancel,
            DialogAction::Ok => Outcome::Ok(self.draft),
            DialogAction::None | DialogAction::Renamed(_) => {
                let changed = self.draft != self.sent;
                self.sent = self.draft;
                Outcome::Open(changed.then_some(self.draft))
            }
        }
    }
}

fn inputs_tab(ui: &mut Ui, id: Id, draft: &mut VolumeSettings) {
    kit::prop_row(ui, "MA Length", None, |ui| {
        if let Some(length) = length_field(ui, id.with("length"), draft.ma_length) {
            draft.ma_length = length;
        }
    });
    ui.add_space(5.0);
    kit::check_row(
        ui,
        "Color based on previous close",
        &mut draft.color_by_previous_close,
        Some(
            "A bar is growing when it closes at or above the close before it, not when it closes above its open.",
        ),
    );
}

fn style_tab(ui: &mut Ui, id: Id, draft: &mut VolumeSettings, up_down: (Color32, Color32)) {
    ui.add_space(5.0);
    kit::check_row(ui, "Volume", &mut draft.show_bars, None);
    kit::dimmed(ui, draft.show_bars, |ui| {
        ui.indent(id.with("bars"), |ui| {
            let (up, down) = up_down;
            let growing = bar_color(draft.growing, up);
            if let Some(picked) = color_row(ui, "Growing", growing) {
                draft.growing = Some(picked);
            }
            let falling = bar_color(draft.falling, down);
            if let Some(picked) = color_row(ui, "Falling", falling) {
                draft.falling = Some(picked);
            }
        });
    });
    ui.add_space(8.0);
    kit::check_row(ui, "Volume MA", &mut draft.show_ma, None);
    kit::dimmed(ui, draft.show_ma, |ui| {
        ui.indent(id.with("ma"), |ui| {
            kit::prop_row_in(ui, SUB_LABEL, "Line", None, |ui| {
                let [r, g, b, a] = draft.ma_color;
                let look = StrokeLook {
                    color: Some(Color32::from_rgba_unmultiplied(r, g, b, a)),
                    width: Some(f32::from(draft.ma_width)),
                    dash: Some(draft.ma_dash),
                };
                let edits = kit::stroke_well(
                    ui,
                    vec2(56.0, 28.0),
                    "Volume MA line",
                    &look,
                    Alpha::OnlyBlend,
                );
                for edit in edits {
                    match edit {
                        StrokeEdit::Color(color) => draft.ma_color = rgba_of(color),
                        StrokeEdit::Width(width) => {
                            draft.ma_width = width.round().clamp(1.0, MAX_WIDTH) as u8;
                        }
                        StrokeEdit::Dash(dash) => draft.ma_dash = dash,
                    }
                }
            });
        });
    });
    kit::prop_section(ui, "Output values");
    kit::check_row(
        ui,
        "Values in status line",
        &mut draft.values_in_status_line,
        None,
    );
}

/// A Growing or Falling colour as the well shows it: the one chosen, else the chart's own at the
/// translucency the bars take.
fn bar_color(chosen: Option<Rgba>, chart: Color32) -> Color32 {
    match chosen {
        Some([r, g, b, a]) => Color32::from_rgba_unmultiplied(r, g, b, a),
        None => theme::with_alpha_byte(chart, 89),
    }
}

fn rgba_of(color: Color32) -> Rgba {
    color.to_srgba_unmultiplied()
}

fn color_row(ui: &mut Ui, label: &str, color: Color32) -> Option<Rgba> {
    kit::prop_row_in(ui, SUB_LABEL, label, None, |ui| {
        kit::color_well(ui, vec2(56.0, 28.0), label, color, Alpha::OnlyBlend).map(rgba_of)
    })
}

/// A whole-number field with the stepper beside it. Returns the length when it changes; a typed
/// number counts as it is typed, one that is not a length in range waits until it is.
fn length_field(ui: &mut Ui, id: Id, value: usize) -> Option<usize> {
    let field = id.with("field");
    let focused = ui.memory(|memory| memory.has_focus(field));
    let mut text = if focused {
        ui.data(|data| data.get_temp::<String>(field))
            .unwrap_or_else(|| value.to_string())
    } else {
        value.to_string()
    };
    let frame = kit::field_frame(focused).inner_margin(egui::Margin::symmetric(8, 3));
    let response = frame
        .show(ui, |ui| {
            kit::plain_field(
                ui,
                field,
                &mut text,
                "",
                kit::size::BODY,
                kit::REGULAR,
                44.0,
            )
        })
        .inner;
    let response = crate::ui::accessibility::label(response, "Moving average length");
    let mut result = None;
    if response.changed() {
        ui.data_mut(|data| data.insert_temp(field, text.clone()));
        result = text
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|length| (1..=MAX_LENGTH).contains(length));
    }
    if response.lost_focus() || (focused && ui.input(|input| input.key_pressed(Key::Enter))) {
        ui.data_mut(|data| data.remove::<String>(field));
    }
    ui.add_space(6.0);
    if let Some(next) = kit::stepper(ui, id.with("step"), value as i64, 1..=MAX_LENGTH as i64, 1) {
        ui.data_mut(|data| data.remove::<String>(field));
        ui.memory_mut(|memory| memory.surrender_focus(field));
        result = Some(next as usize);
    }
    result.filter(|length| *length != value)
}

/// The footer's leading slot: reset to the saved default (or the factory one), save the draft as
/// the default, or forget the saved one.
fn defaults_menu(ui: &mut Ui, has_saved: bool, request: &Cell<Option<MenuRequest>>) {
    let button = kit::push_button(ui, Some(Icon::Layers), "Defaults", true);
    kit::fitted_menu(
        ui,
        &button,
        egui::RectAlign::TOP_START,
        &["Reset settings", "Save as default", "Remove my default"],
        |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            if kit::menu_item(ui, Icon::Undo, "Reset settings", true, false) {
                request.set(Some(MenuRequest::Reset));
                ui.close();
            }
            if kit::menu_item(ui, Icon::Check, "Save as default", true, false) {
                request.set(Some(MenuRequest::Save));
                ui.close();
            }
            if kit::menu_item(ui, Icon::Trash, "Remove my default", has_saved, false) {
                request.set(Some(MenuRequest::Remove));
                ui.close();
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::render_tests::{Screen, gallery_dir};

    fn up_down() -> (Color32, Color32) {
        (
            Color32::from_rgb(38, 166, 154),
            Color32::from_rgb(239, 83, 80),
        )
    }

    #[test]
    fn an_untouched_dialog_previews_nothing_and_ok_returns_the_original() {
        let ctx = Context::default();
        let original = VolumeSettings::default();
        let mut dialog = VolumeSettingsDialog::open(1, original, up_down());
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert_eq!(dialog.show(ui.ctx()), Outcome::Open(None));
            });
            output.textures_delta.clear();
        }
        assert_eq!(dialog.original(), original);
        assert_eq!(dialog.chart_id(), 1);
    }

    #[test]
    fn a_draft_that_differs_from_what_was_sent_is_previewed_once() {
        let ctx = Context::default();
        let mut dialog = VolumeSettingsDialog::open(1, VolumeSettings::default(), up_down());
        dialog.draft.show_ma = true;
        let mut previews = Vec::new();
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                if let Outcome::Open(Some(settings)) = dialog.show(ui.ctx()) {
                    previews.push(settings);
                }
            });
            output.textures_delta.clear();
        }
        assert_eq!(previews.len(), 1);
        assert!(previews[0].show_ma);
    }

    /// Runs the dialog on a screen with a screen reader, so rows can be found by name.
    struct Rig {
        screen: Screen,
        dialog: VolumeSettingsDialog,
        labels: std::collections::HashMap<String, egui::Rect>,
        outcomes: Vec<Outcome>,
    }

    impl Rig {
        fn new(dialog: VolumeSettingsDialog) -> Self {
            let screen = Screen::new(vec2(520.0, 620.0));
            screen.ctx.enable_accesskit();
            Self {
                screen,
                dialog,
                labels: Default::default(),
                outcomes: Vec::new(),
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let dialog = &mut self.dialog;
            let outcomes = &mut self.outcomes;
            let full = self.screen.run(events, |ui| {
                theme::sync(ui.ctx());
                outcomes.push(dialog.show(ui.ctx()));
            });
            if let Some(update) = &full.platform_output.accesskit_update {
                self.labels.clear();
                for (_, node) in &update.nodes {
                    if let (Some(label), Some(bounds)) = (node.label(), node.bounds()) {
                        self.labels.insert(
                            label.to_owned(),
                            egui::Rect::from_min_max(
                                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                            ),
                        );
                    }
                }
            }
        }

        fn settle(&mut self) {
            for _ in 0..4 {
                self.frame(Vec::new());
            }
        }

        fn click_named(&mut self, label: &str) {
            let at = self
                .labels
                .get(label)
                .unwrap_or_else(|| panic!("no {label:?} in {:?}", self.labels.keys()))
                .center();
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
            self.settle();
        }

        /// Opens the Defaults menu and clicks `row`.
        fn choose(&mut self, row: &str) {
            self.settle();
            self.click_named("Defaults");
            self.click_named(row);
        }

        fn last_preview(&self) -> Option<VolumeSettings> {
            self.outcomes
                .iter()
                .rev()
                .find_map(|outcome| match outcome {
                    Outcome::Open(Some(settings)) => Some(*settings),
                    _ => None,
                })
        }
    }

    fn edited() -> VolumeSettings {
        VolumeSettings {
            ma_length: 9,
            show_ma: true,
            ..VolumeSettings::default()
        }
    }

    #[test]
    fn reset_settings_goes_back_to_the_factory_defaults_and_previews_them() {
        let mut dialog = VolumeSettingsDialog::open(1, edited(), up_down());
        dialog.draft.ma_length = 33;
        let mut rig = Rig::new(dialog);
        rig.choose("Reset settings");
        assert_eq!(rig.dialog.draft, VolumeSettings::default());
        assert_eq!(rig.last_preview(), Some(VolumeSettings::default()));
    }

    #[test]
    fn reset_settings_goes_back_to_the_saved_default() {
        let mut dialog = VolumeSettingsDialog::open(1, VolumeSettings::default(), up_down());
        dialog.set_saved_default(Some(edited()));
        let mut rig = Rig::new(dialog);
        rig.choose("Reset settings");
        assert_eq!(rig.dialog.draft, edited());
        assert_eq!(rig.last_preview(), Some(edited()));
    }

    #[test]
    fn save_as_default_and_remove_my_default_ask_for_it() {
        let mut dialog = VolumeSettingsDialog::open(1, edited(), up_down());
        dialog.set_saved_default(Some(VolumeSettings::default()));
        let mut rig = Rig::new(dialog);
        rig.choose("Save as default");
        assert!(
            rig.outcomes
                .contains(&Outcome::Defaults(DefaultsRequest::Save(edited())))
        );
        rig.choose("Remove my default");
        assert!(
            rig.outcomes
                .contains(&Outcome::Defaults(DefaultsRequest::Remove))
        );
    }

    #[test]
    fn an_unset_bar_colour_shows_the_charts_own_translucent() {
        let (up, _) = up_down();
        assert_eq!(bar_color(None, up).a(), 89);
        assert_eq!(
            bar_color(Some([1, 2, 3, 255]), up),
            Color32::from_rgb(1, 2, 3)
        );
    }

    /// Pictures of the dialog's three tabs in both themes. Run by hand with
    /// `DEGENVIEW_GALLERY_DIR` set.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn gallery_of_the_volume_dialog() {
        if gallery_dir().is_none() {
            return;
        }
        let _restore = theme::RestoreDefaultTheme;
        for light in [false, true] {
            for (tab, name) in [
                (Tab::Inputs, "inputs"),
                (Tab::Style, "style"),
                (Tab::Visibility, "visibility"),
            ] {
                let mut screen = Screen::new(vec2(520.0, 560.0));
                screen.ctx.set_theme(if light {
                    egui::ThemePreference::Light
                } else {
                    egui::ThemePreference::Dark
                });
                let mut dialog =
                    VolumeSettingsDialog::open(1, VolumeSettings::default(), up_down());
                dialog.state = DialogState::new(tab);
                dialog.draft.show_ma = true;
                let mut last = None;
                for _ in 0..5 {
                    last = Some(screen.run(Vec::new(), |ui| {
                        theme::sync(ui.ctx());
                        dialog.show(ui.ctx());
                    }));
                }
                screen.save(
                    &format!(
                        "volume-dialog-{name}-{}",
                        if light { "light" } else { "dark" }
                    ),
                    last.expect("ran"),
                );
            }
        }
    }
}
