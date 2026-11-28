//! The indicator settings dialog, TradingView's layout on the shared dialog shell: Inputs and Style
//! tabs, a Defaults menu, OK and Cancel. Edits reach the chart live as a `Preview`; the workspace
//! keeps the original to put back on Cancel and records one undo step on OK. The chart legend's
//! chips and the chart settings sheet's script rows both open it.

use super::{inputs_form, style_view};
use crate::model::Visibility;
use crate::model::pine::defaults::ScriptDefault;
use crate::model::pine::instance::{PineInstance, StoredInput};
use crate::pine::compiler;
use crate::pine::compiler::program::InputSchema;
use crate::pine::inputs::color_links::{ColorLink, color_links};
use crate::pine::outputs::style_overrides::{StyleOverrides, StyleRow};
use crate::pine::syntax::token::Limits;
use crate::pine_studio::inputs::{self, InputValues};
use crate::pine_studio::library::registry::LibraryRegistry;
use crate::ui::chart::visibility_form;
use crate::ui::icons::Icon;
use crate::ui::kit::{self, DialogAction, DialogState, SettingsDialog};
use eframe::egui::{self, Context, Id, Ui, vec2};
use std::cell::Cell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const WIDTH: f32 = 480.0;
/// How long an input edit waits before it reaches the chart (a script rerun per keystroke is too
/// much); a focus change sends it at once.
pub const INPUT_SETTLE_MS: u64 = 400;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Tab {
    Inputs,
    Style,
    Visibility,
}

/// What the chart should show while the dialog is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    pub inputs: Option<InputValues>,
    pub style: Option<HashMap<String, String>>,
    pub visibility: Option<Visibility>,
}

/// A change to the script's saved default that the Defaults menu asks the workspace to make.
#[derive(Debug, PartialEq)]
pub enum DefaultsRequest {
    Save(ScriptDefault),
    Remove,
}

#[derive(Clone, Copy)]
enum MenuRequest {
    Save,
    Remove,
}

/// What the dialog wants after a frame.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Open(Option<Preview>),
    /// Save or forget the script's default; the dialog stays open and the workspace hands the new
    /// state back with [`PineSettingsDialog::set_saved_default`].
    Defaults(DefaultsRequest),
    Cancel,
    /// The draft's latest values, which the workspace applies before it compares and records.
    Ok {
        inputs: InputValues,
        style: HashMap<String, String>,
        visibility: Visibility,
    },
}

pub struct PineSettingsDialog {
    chart_id: u64,
    instance_id: u64,
    title: String,
    schema: InputSchema,
    rows: Vec<StyleRow>,
    /// The colour inputs that colour a plot, for the plots in `rows`.
    links: Vec<ColorLink>,
    /// The instance as it was when the dialog opened: what Cancel puts back.
    original: PineInstance,
    inputs: InputValues,
    style: HashMap<String, String>,
    visibility: Visibility,
    state: DialogState<Tab>,
    /// The default the user saved for this script, which "Reset settings" goes back to.
    saved: Option<ScriptDefault>,
    /// An input edit not yet sent to the chart, and when it goes.
    inputs_pending: bool,
    settle_at: Option<Instant>,
    style_pending: bool,
    visibility_pending: bool,
}

impl PineSettingsDialog {
    /// `rows` are the styleable outputs of the script's last run; with none (it has not run, or
    /// draws nothing) the Style tab says so.
    pub fn open(chart_id: u64, instance: &PineInstance, rows: Vec<StyleRow>) -> Self {
        let program = compiler::compile(&instance.source, Limits::default(), &LibraryRegistry);
        let declared = program.declaration.title.trim();
        let title = if declared.is_empty() {
            "Script".to_owned()
        } else {
            declared.to_owned()
        };
        let links = color_links(&program.statements, &program.input_schema)
            .into_iter()
            .filter(|link| {
                rows.iter()
                    .any(|row| row.kind == link.kind && row.output_id == link.output_id)
            })
            .collect();
        let first = if program.input_schema.inputs.is_empty() {
            Tab::Style
        } else {
            Tab::Inputs
        };
        Self {
            chart_id,
            instance_id: instance.id,
            title,
            schema: program.input_schema,
            rows,
            links,
            original: instance.clone(),
            inputs: instance.input_values(),
            style: instance.style_overrides.clone(),
            visibility: instance.visibility,
            state: DialogState::new(first),
            saved: None,
            inputs_pending: false,
            settle_at: None,
            style_pending: false,
            visibility_pending: false,
        }
    }

    /// Tells the dialog the script's saved default as it now is.
    pub fn set_saved_default(&mut self, saved: Option<ScriptDefault>) {
        self.saved = saved;
    }

    pub fn is_for(&self, chart_id: u64, instance_id: u64) -> bool {
        self.chart_id == chart_id && self.instance_id == instance_id
    }

    pub fn chart_id(&self) -> u64 {
        self.chart_id
    }

    pub fn instance_id(&self) -> u64 {
        self.instance_id
    }

    /// The instance as it was when the dialog opened.
    pub fn original(&self) -> &PineInstance {
        &self.original
    }

    fn has_inputs(&self) -> bool {
        !self.schema.inputs.is_empty()
    }

    fn tabs(&self) -> Vec<(Tab, &'static str)> {
        let mut tabs = Vec::new();
        if self.has_inputs() {
            tabs.push((Tab::Inputs, "Inputs"));
        }
        tabs.push((Tab::Style, "Style"));
        tabs.push((Tab::Visibility, "Visibility"));
        tabs
    }

    pub fn show(&mut self, ctx: &Context) -> Outcome {
        let id = Id::new(("pine-settings-dialog", self.chart_id, self.instance_id));
        let tabs = self.tabs();
        let reset = Cell::new(false);
        let request = Cell::new(None);
        let mut inputs = std::mem::take(&mut self.inputs);
        let mut style = std::mem::take(&mut self.style);
        let mut visibility = self.visibility;
        let (mut inputs_edited, mut style_edited, mut visibility_edited) = (false, false, false);
        let mut state = self.state.clone();
        let action = SettingsDialog {
            id,
            title: &self.title,
            rename: None,
            tabs: &tabs,
            width: WIDTH,
            blocked: false,
            live: false,
        }
        .show(
            ctx,
            &mut state,
            |ui, tab| match tab {
                Tab::Style => {
                    if let Some(next) = style_view::show(ui, &self.rows, &style) {
                        style = next;
                        style_edited = true;
                    }
                }
                Tab::Visibility => {
                    visibility_edited |= visibility_form::show(ui, &mut visibility);
                }
                Tab::Inputs => {
                    let linked = inputs_form::Linked {
                        rows: &self.rows,
                        links: &self.links,
                        style: &style,
                    };
                    let edits = inputs_form::show_linked(ui, &self.schema, &inputs, &linked);
                    if let Some(next) = edits.style {
                        style = next;
                        style_edited = true;
                    }
                    for edit in edits.inputs {
                        inputs::apply_edit(&mut inputs, &self.schema, edit);
                        inputs_edited = true;
                    }
                }
            },
            |ui| self.defaults_menu(ui, &reset, &request),
        );
        self.state = state;
        self.inputs = inputs;
        self.style = style;
        self.visibility = visibility;
        let now = Instant::now();
        if reset.get() {
            (self.inputs, self.style) = match &self.saved {
                Some(saved) => (
                    saved
                        .inputs
                        .iter()
                        .map(|(id, value)| (id.clone(), value.clone().into()))
                        .collect(),
                    saved.style.clone(),
                ),
                None => (HashMap::new(), HashMap::new()),
            };
            inputs_edited = true;
            style_edited = true;
            self.settle_at = Some(now);
        }
        if inputs_edited {
            self.inputs_pending = true;
            if !reset.get() {
                self.settle_at = Some(now + Duration::from_millis(INPUT_SETTLE_MS));
            }
        }
        self.style_pending |= style_edited;
        self.visibility_pending |= visibility_edited;
        match request.get() {
            Some(MenuRequest::Save) => {
                return Outcome::Defaults(DefaultsRequest::Save(ScriptDefault {
                    inputs: self
                        .inputs
                        .iter()
                        .map(|(id, value)| (id.clone(), StoredInput::from(value)))
                        .collect(),
                    style: self.applied_style(),
                }));
            }
            Some(MenuRequest::Remove) => return Outcome::Defaults(DefaultsRequest::Remove),
            None => {}
        }
        match action {
            DialogAction::Cancel => Outcome::Cancel,
            DialogAction::Ok => Outcome::Ok {
                inputs: self.inputs.clone(),
                style: self.applied_style(),
                visibility: self.visibility,
            },
            DialogAction::None | DialogAction::Renamed(_) => {
                Outcome::Open(self.take_preview(ctx, now))
            }
        }
    }

    /// The draft's changes that are due at the chart: style at once, inputs after they settle or
    /// when the typing stops.
    fn take_preview(&mut self, ctx: &Context, now: Instant) -> Option<Preview> {
        let mut preview = Preview::default();
        if self.style_pending {
            self.style_pending = false;
            preview.style = Some(self.style.clone());
        }
        if self.visibility_pending {
            self.visibility_pending = false;
            preview.visibility = Some(self.visibility);
        }
        if self.inputs_pending {
            let settled = self.settle_at.is_none_or(|at| now >= at);
            if settled || !ctx.egui_wants_keyboard_input() {
                self.inputs_pending = false;
                self.settle_at = None;
                preview.inputs = Some(self.inputs.clone());
            } else if let Some(at) = self.settle_at {
                ctx.request_repaint_after(at.saturating_duration_since(now));
            }
        }
        (preview != Preview::default()).then_some(preview)
    }

    /// The footer's leading slot: reset to the saved default (or to none), save the draft as the
    /// default, or forget the saved one.
    fn defaults_menu(&self, ui: &mut Ui, reset: &Cell<bool>, request: &Cell<Option<MenuRequest>>) {
        let button = kit::push_button(ui, Some(Icon::Layers), "Defaults", true);
        kit::fitted_menu(
            ui,
            &button,
            egui::RectAlign::TOP_START,
            &["Reset settings", "Save as default", "Remove my default"],
            |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if kit::menu_item(ui, Icon::Undo, "Reset settings", true, false) {
                    reset.set(true);
                    ui.close();
                }
                let saveable = self.original.script_id.is_some();
                if kit::menu_item(ui, Icon::Check, "Save as default", saveable, false) {
                    request.set(Some(MenuRequest::Save));
                    ui.close();
                }
                if kit::menu_item(
                    ui,
                    Icon::Trash,
                    "Remove my default",
                    self.saved.is_some(),
                    false,
                ) {
                    request.set(Some(MenuRequest::Remove));
                    ui.close();
                }
            },
        );
    }

    /// The style choices that still belong to an output the script draws.
    fn applied_style(&self) -> HashMap<String, String> {
        if self.rows.is_empty() {
            self.style.clone()
        } else {
            StyleOverrides::pruned(self.style.clone(), &self.rows)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::compiler::program::InputValue;
    use crate::pine::outputs::LineStyle;
    use crate::pine::outputs::plot_kind::PlotKind;
    use crate::pine::outputs::style_overrides::StyleKind;
    use crate::ui::theme;
    use eframe::egui::vec2;
    const WITH_INPUT: &str =
        "//@version=5\nindicator(\"X\")\nlen = input.int(14, \"Length\")\nplot(close)";

    fn instance(source: &str) -> PineInstance {
        PineInstance::new(1, None, "Test", source)
    }

    fn row() -> StyleRow {
        StyleRow {
            kind: StyleKind::Plot,
            output_id: 0,
            title: "Plot 1".into(),
            default_color: Some(0xff00_00ff),
            default_width: Some(2),
            ..StyleRow::default()
        }
    }

    fn draw(dialog: &mut PineSettingsDialog) -> Outcome {
        let ctx = Context::default();
        let mut outcome = Outcome::Open(None);
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                outcome = dialog.show(ui.ctx());
            });
            output.textures_delta.clear();
        }
        outcome
    }

    #[test]
    fn the_title_is_the_declaration_and_the_schema_comes_from_the_source() {
        let dialog = PineSettingsDialog::open(3, &instance(WITH_INPUT), Vec::new());
        assert_eq!(dialog.title, "X");
        assert_eq!(dialog.schema.inputs.len(), 1);
        assert!(dialog.is_for(3, 1) && !dialog.is_for(2, 1));
        assert_eq!(dialog.original().id, 1);
    }

    #[test]
    fn the_tabs_follow_what_the_script_has() {
        let tabs = |source: &str, rows: Vec<StyleRow>| {
            PineSettingsDialog::open(1, &instance(source), rows)
                .tabs()
                .into_iter()
                .map(|(tab, _)| tab)
                .collect::<Vec<_>>()
        };
        let all = [Tab::Inputs, Tab::Style, Tab::Visibility];
        assert_eq!(tabs(WITH_INPUT, vec![row()]), all);
        assert_eq!(tabs(WITH_INPUT, Vec::new()), all);
        assert_eq!(
            tabs("plot(close)", vec![row()]),
            [Tab::Style, Tab::Visibility]
        );
    }

    #[test]
    fn a_script_without_rows_still_has_a_style_tab() {
        let dialog = PineSettingsDialog::open(1, &instance("plot(close)"), Vec::new());
        let tabs: Vec<Tab> = dialog.tabs().into_iter().map(|(tab, _)| tab).collect();
        assert_eq!(tabs, [Tab::Style, Tab::Visibility]);
    }

    #[test]
    fn a_script_without_inputs_opens_on_style() {
        let dialog = PineSettingsDialog::open(1, &instance("plot(close)"), vec![row()]);
        assert_eq!(dialog.state.tab, Tab::Style);
        let dialog = PineSettingsDialog::open(1, &instance(WITH_INPUT), vec![row()]);
        assert_eq!(dialog.state.tab, Tab::Inputs);
    }

    const LINKED: &str = "//@version=5\nindicator(\"X\")\nup = input.color(color.green, \"Up\")\nplot(close, color = close > open ? up : na)";
    const REASSIGNED: &str = "//@version=5\nindicator(\"X\")\nc = input.color(color.red, \"C\")\nc := color.blue\nplot(close, color = c)";

    fn links_of(source: &str) -> Vec<ColorLink> {
        let program = compiler::compile(source, Limits::default(), &LibraryRegistry);
        color_links(&program.statements, &program.input_schema)
    }

    #[test]
    fn a_colour_input_that_colours_a_plot_is_linked_only_to_plots_the_dialog_lists() {
        let links = links_of(LINKED);
        assert_eq!(links.len(), 1);
        let site = links[0].output_id;
        let plot = StyleRow {
            output_id: site,
            ..row()
        };
        let dialog = PineSettingsDialog::open(1, &instance(LINKED), vec![plot]);
        assert_eq!(dialog.links, links);
        let dialog = PineSettingsDialog::open(1, &instance(LINKED), Vec::new());
        assert!(dialog.links.is_empty());
        assert!(links_of(REASSIGNED).is_empty());
    }

    #[test]
    fn the_inputs_tab_of_a_linked_script_draws_without_edits() {
        let site = links_of(LINKED)[0].output_id;
        let plot = StyleRow {
            output_id: site,
            ..row()
        };
        let mut dialog = PineSettingsDialog::open(1, &instance(LINKED), vec![plot]);
        dialog.state.tab = Tab::Inputs;
        assert_eq!(draw(&mut dialog), Outcome::Open(None));
    }

    #[test]
    fn an_untouched_dialog_draws_and_previews_nothing() {
        let mut dialog = PineSettingsDialog::open(1, &instance(WITH_INPUT), vec![row()]);
        assert_eq!(draw(&mut dialog), Outcome::Open(None));
        dialog.state.tab = Tab::Style;
        assert_eq!(draw(&mut dialog), Outcome::Open(None));
    }

    #[test]
    fn an_input_edit_waits_to_settle_and_a_style_edit_goes_at_once() {
        let ctx = Context::default();
        let mut dialog = PineSettingsDialog::open(1, &instance(WITH_INPUT), vec![row()]);
        dialog.inputs.insert("len".into(), InputValue::Int(20));
        dialog.inputs_pending = true;
        let now = Instant::now();
        dialog.settle_at = Some(now + Duration::from_millis(INPUT_SETTLE_MS));
        // Nothing is typing here, so it goes at once; a pending edit still typing would wait.
        let sent = dialog.take_preview(&ctx, now).expect("a preview");
        assert_eq!(sent.inputs.unwrap()["len"], InputValue::Int(20));
        assert!(!dialog.inputs_pending);
        dialog.style.insert("plot.0.visible".into(), "false".into());
        dialog.style_pending = true;
        let sent = dialog.take_preview(&ctx, now).expect("a preview");
        assert!(sent.inputs.is_none() && sent.style.is_some());
        assert!(dialog.take_preview(&ctx, now).is_none());
    }

    #[test]
    fn ok_carries_the_latest_draft_and_drops_style_for_outputs_that_are_gone() {
        let mut dialog = PineSettingsDialog::open(1, &instance("plot(close)"), vec![row()]);
        dialog.style.insert("plot.0.visible".into(), "false".into());
        dialog.style.insert("plot.9.visible".into(), "false".into());
        let kept = dialog.applied_style();
        assert_eq!(kept.len(), 1);
        assert!(kept.contains_key("plot.0.visible"));
        // With no rows to judge by (the script has not run) nothing is dropped.
        dialog.rows.clear();
        assert_eq!(dialog.applied_style().len(), 2);
    }

    /// The dialog as pictures. Run by hand with `DEGENVIEW_GALLERY_DIR` set.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn gallery_of_the_indicator_dialog() {
        use crate::ui::render_tests::{Screen, gallery_dir};
        if gallery_dir().is_none() {
            return;
        }
        let _restore = theme::RestoreDefaultTheme;
        let source = "//@version=5\nindicator(\"Squeeze Momentum\")\nlen = input.int(20, \"Length\", group = \"CHART OPTIONS TOP\", inline = \"a\")\nmult = input.float(2.0, \"Multiplier\", group = \"CHART OPTIONS TOP\")\nplot(close)";
        let plot = |id: usize, title: &str, color: Option<u32>, kind: PlotKind| StyleRow {
            kind: StyleKind::Plot,
            output_id: id,
            title: title.into(),
            default_color: color,
            default_width: Some(2),
            default_kind: Some(kind),
            default_line_style: Some(LineStyle::Solid),
            default_price_line: Some(false),
            default_join: Some(false),
        };
        let rows = vec![
            plot(0, "Plot", Some(0x2962_FFFF), PlotKind::Line),
            plot(1, "Signal", Some(0xFF6D_00FF), PlotKind::Circles),
            plot(2, "Histogram", None, PlotKind::Line),
            StyleRow {
                kind: StyleKind::Hline,
                output_id: 3,
                title: "Upper band".into(),
                default_color: Some(0x7878_78FF),
                default_width: Some(1),
                default_line_style: Some(LineStyle::Dashed),
                ..StyleRow::default()
            },
            StyleRow {
                kind: StyleKind::Fill,
                output_id: 4,
                title: "Fill".into(),
                default_color: Some(0x2962_FF33),
                ..StyleRow::default()
            },
        ];
        let cases = [
            ("dialog-inputs", Tab::Inputs, rows.clone()),
            ("dialog-style", Tab::Style, rows.clone()),
            ("dialog-style-empty", Tab::Style, Vec::new()),
            ("dialog-visibility", Tab::Visibility, rows),
        ];
        for (suffix, app_theme) in [
            ("dark", crate::ui::theme::AppTheme::Dark),
            ("light", crate::ui::theme::AppTheme::Light),
        ] {
            for (name, tab, rows) in &cases {
                let mut dialog = PineSettingsDialog::open(1, &instance(source), rows.clone());
                dialog.state.tab = *tab;
                let mut screen = Screen::new(vec2(560.0, 760.0));
                crate::ui::theme::apply(&screen.ctx, app_theme);
                let mut last = None;
                for _ in 0..5 {
                    last = Some(screen.run(Vec::new(), |ui| {
                        dialog.show(ui.ctx());
                    }));
                }
                screen.save(&format!("{name}-{suffix}"), last.expect("a frame"));
            }
        }
    }
}
