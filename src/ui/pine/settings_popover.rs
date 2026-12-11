//! Inputs, Style and Visibility for one applied Pine script. Edits preview live on the chart,
//! Cancel puts the original back and OK keeps the draft as one undo step (the fork's dialog). Ported from
//! `PineInstanceSettingsPopover`; the chart legend's chips and the chart settings sheet's script rows both open it, pointing at themselves.

use super::{inputs_form, style_view};
use crate::i18n::tr;
use crate::model::Visibility;
use crate::model::pine::defaults::ScriptDefault;
use crate::model::pine::instance::{PineInstance, StoredInput};
use crate::pine::compiler;
use crate::pine::compiler::program::InputSchema;
use crate::pine::inputs::color_links::{ColorLink, color_links, static_rows};
use crate::pine::inputs::values::{self, InputValues};
use crate::pine::outputs::style_overrides::{StyleOverrides, StyleRow};
use crate::pine::syntax::token::Limits;
use crate::store::scripts::registry::LibraryRegistry;
use crate::ui::chart::visibility_form;
use crate::ui::icons::Icon;
use crate::ui::kit::popover;
use crate::ui::kit::{self, SEMIBOLD};
use crate::ui::theme;
use eframe::egui::{self, Align, Context, Id, Label, Layout, Rect, ScrollArea, Ui};
use std::cell::Cell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const WIDTH: f32 = 480.0;
const PADDING: i8 = 16;
const MIN_PAGE_HEIGHT: f32 = 160.0;
/// What the popover spends on everything but the page: title, footer and padding.
const CHROME_HEIGHT: f32 = 104.0;
/// What the page switcher adds to that.
const SWITCHER_HEIGHT: f32 = 46.0;

/// The scrolling page takes all the height a popover can have, so a script with many inputs scrolls as
/// little as possible.
fn page_height(window_height: f32, switcher: bool) -> f32 {
    let chrome = CHROME_HEIGHT + if switcher { SWITCHER_HEIGHT } else { 0.0 };
    (popover::max_height(window_height) - chrome).max(MIN_PAGE_HEIGHT)
}

/// How long a typed input waits for the next key before the chart reruns the script with it.
const INPUT_SETTLE_MS: u64 = 400;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Page {
    Inputs,
    Style,
    Visibility,
}

/// A change to the script's saved default that the Defaults menu asks the workspace to make.
#[derive(Debug, PartialEq)]
pub enum DefaultsRequest {
    Save(ScriptDefault),
    Remove,
}

#[derive(Clone, Copy)]
enum MenuRequest {
    Reset,
    Save,
    Remove,
}

/// What the popover wants after a frame.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Open,
    /// Save or forget the script's default; the popover stays open and the workspace hands the new
    /// state back with [`PineSettingsPopover::set_saved_default`].
    Defaults(DefaultsRequest),
    /// The draft changed: show it on the chart now. The popover stays open; Cancel puts back
    /// [`PineSettingsPopover::original`].
    Preview(Preview),
    Cancel,
    /// OK: the draft is final. Each part is None when it was not changed from the original.
    Apply {
        /// None when no input was changed.
        inputs: Option<InputValues>,
        /// None when no style was changed.
        style: Option<HashMap<String, String>>,
        /// None when the timeframes were not touched.
        visibility: Option<Visibility>,
    },
}

/// The draft's changes that are due at the chart; what is None was already sent.
#[derive(Debug, Default, PartialEq)]
pub struct Preview {
    pub inputs: Option<InputValues>,
    pub style: Option<HashMap<String, String>>,
    pub visibility: Option<Visibility>,
}

pub struct PineSettingsPopover {
    chart_id: u64,
    instance_id: u64,
    anchor: Rect,
    title: String,
    schema: InputSchema,
    rows: Vec<StyleRow>,
    /// The colour inputs that colour the plots in `rows`: the Inputs page shows those plots'
    /// stroke controls beside the swatch, and their edits go to `style`.
    links: Vec<ColorLink>,
    /// Every colour link the script has, before the match with `rows`: a script that had not
    /// run when the popover opened gets its rows (and so its stroke controls) once it has.
    all_links: Vec<ColorLink>,
    /// The rows the Inputs page links colour inputs to: the run's, and for a linked plot the run
    /// has not drawn (a hidden script never runs) a stand-in read off the source.
    link_rows: Vec<StyleRow>,
    /// The stand-ins: every linked plot, read off the source.
    source_rows: Vec<StyleRow>,
    /// The script as it was when the popover opened: what Cancel puts back.
    original: PineInstance,
    /// The edits so far; each reaches the chart as a [`Preview`] as it is made.
    inputs: InputValues,
    /// `inputs` as the popover opened: the saved values, each with its declared type.
    opened: InputValues,
    style: HashMap<String, String>,
    /// `style` as the popover opened.
    opened_style: HashMap<String, String>,
    /// The timeframes the script shows on, and as the popover opened.
    visibility: Visibility,
    opened_visibility: Visibility,
    /// What the chart shows now: the last preview sent (or the script as opened).
    previewed: InputValues,
    previewed_style: HashMap<String, String>,
    previewed_visibility: Visibility,
    /// The inputs as last seen, and when they stop changing (typing is not previewed key by key).
    seen_inputs: InputValues,
    settle_at: Option<Instant>,
    /// The script's id when it comes from a saved script: only such a script has a default.
    script_id: Option<String>,
    /// What the Defaults menu has saved for the script.
    saved: Option<ScriptDefault>,
    page: Page,
}

impl PineSettingsPopover {
    /// `rows` are the styleable outputs of the script's last run; with none (it has not run, or
    /// draws nothing) there is no Style page.
    pub fn open(chart_id: u64, instance: &PineInstance, rows: Vec<StyleRow>, anchor: Rect) -> Self {
        let program = compiler::compile(&instance.source, Limits::default(), &LibraryRegistry);
        let declared = program.declaration.title.trim();
        let title = if declared.is_empty() {
            tr!("Script").to_owned()
        } else {
            declared.to_owned()
        };
        let mut values = instance.input_values();
        program.input_schema.type_values(&mut values);
        let all_links = color_links(&program.statements, &program.input_schema);
        let source_rows = static_rows(&program.statements, &all_links);
        let link_rows = with_stand_ins(&rows, &source_rows);
        let links = matched_links(&all_links, &link_rows);
        Self {
            chart_id,
            instance_id: instance.id,
            anchor,
            title,
            schema: program.input_schema,
            rows,
            links,
            all_links,
            link_rows,
            source_rows,
            original: instance.clone(),
            opened: values.clone(),
            previewed: values.clone(),
            seen_inputs: values.clone(),
            settle_at: None,
            previewed_style: instance.style_overrides.clone(),
            previewed_visibility: instance.visibility,
            inputs: values,
            style: instance.style_overrides.clone(),
            opened_style: instance.style_overrides.clone(),
            visibility: instance.visibility,
            opened_visibility: instance.visibility,
            script_id: instance.script_id.clone(),
            saved: None,
            page: Page::Inputs,
        }
    }

    /// Tells the Defaults menu whether the script has a saved default.
    /// Whether the popover still waits for the script's first run to know its plots.
    pub fn needs_rows(&self) -> bool {
        self.rows.is_empty()
    }

    /// The plots of the script's run, once it has one: the Style page and the stroke controls
    /// (line width) beside linked colour inputs appear.
    pub fn set_rows(&mut self, rows: Vec<StyleRow>) {
        if !self.rows.is_empty() || rows.is_empty() {
            return;
        }
        self.link_rows = with_stand_ins(&rows, &self.source_rows);
        self.links = matched_links(&self.all_links, &self.link_rows);
        self.rows = rows;
    }

    pub fn set_saved_default(&mut self, saved: Option<ScriptDefault>) {
        self.saved = saved;
    }

    pub fn script_id(&self) -> Option<&str> {
        self.script_id.as_deref()
    }

    /// Takes in a change made to the script while the popover is up (an undo, MCP, sync): what
    /// was not edited here follows it, so Apply does not write the old values back.
    pub fn follow(&mut self, instance: &PineInstance) {
        let mut saved = instance.input_values();
        self.schema.type_values(&mut saved);
        if saved == self.previewed
            && instance.style_overrides == self.previewed_style
            && instance.visibility == self.previewed_visibility
        {
            // The chart shows what this popover sent: nothing changed underneath.
            return;
        }
        self.original = instance.clone();
        self.previewed = saved.clone();
        self.previewed_style = instance.style_overrides.clone();
        self.previewed_visibility = instance.visibility;
        rebase(&mut self.inputs, &mut self.opened, saved);
        rebase(
            &mut self.style,
            &mut self.opened_style,
            instance.style_overrides.clone(),
        );
        if self.opened_visibility != instance.visibility {
            if self.visibility == self.opened_visibility {
                self.visibility = instance.visibility;
            }
            self.opened_visibility = instance.visibility;
        }
    }

    /// The script as it was when the popover opened (or as it last changed underneath), which
    /// Cancel puts back on the chart.
    pub fn original(&self) -> &PineInstance {
        &self.original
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

    pub fn show(&mut self, ctx: &Context) -> Outcome {
        let id = Id::unique(("pine-settings-popover", self.chart_id, self.instance_id));
        let mut outcome = Outcome::Open;
        let content_width = WIDTH - 2.0 * f32::from(PADDING) - 2.0;
        let pages = self.pages();
        let switcher = pages.len() > 1;
        let page_height = page_height(ctx.content_rect().height(), switcher);
        let dismissed = popover::show_movable(ctx, id, self.anchor, WIDTH, PADDING, true, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // One line: a wrapped title would push the footer out of a full-height popover.
            ui.add(
                Label::new(kit::text(
                    &self.title,
                    kit::size::BODY + 1.0,
                    SEMIBOLD,
                    theme::text_primary(),
                ))
                .truncate(),
            );
            ui.add_space(12.0);
            // A script with a single page opens straight on it.
            self.page = self.visible_page();
            if switcher {
                // The app's icon tab bar: a tall track with a raised plate under the page in view,
                // and how many settings each page holds.
                kit::tab_bar(
                    ui,
                    id.with("page"),
                    &pages
                        .iter()
                        .map(|page| match page {
                            Page::Inputs => kit::TabItem {
                                value: Page::Inputs,
                                title: tr!("Inputs"),
                                icon: Icon::Sliders,
                                count: self.schema.inputs.len(),
                            },
                            Page::Style => kit::TabItem {
                                value: Page::Style,
                                title: tr!("Style"),
                                icon: Icon::Palette,
                                count: self.rows.len(),
                            },
                            Page::Visibility => kit::TabItem {
                                value: Page::Visibility,
                                title: tr!("Visibility"),
                                icon: Icon::Eye,
                                count: 0,
                            },
                        })
                        .collect::<Vec<_>>(),
                    &mut self.page,
                );
                ui.add_space(12.0);
            }
            ScrollArea::vertical()
                .id_salt(("pine-settings-page", self.page as u8))
                .max_height(page_height)
                // Without this the area's own first guess at its size caps the page.
                .min_scrolled_height(page_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.set_width(content_width);
                    self.page_content(ui);
                });
            ui.add_space(12.0);
            outcome = self.footer(ui);
        });
        if dismissed {
            return Outcome::Cancel;
        }
        if outcome == Outcome::Open
            && let Some(preview) = self.take_preview(ctx, Instant::now())
        {
            return Outcome::Preview(preview);
        }
        outcome
    }

    /// The draft's changes that are due at the chart: style and visibility at once, inputs when
    /// the typing stops.
    fn take_preview(&mut self, ctx: &Context, now: Instant) -> Option<Preview> {
        let mut preview = Preview::default();
        if self.style != self.previewed_style {
            self.previewed_style = self.style.clone();
            preview.style = Some(self.applied_style());
        }
        if self.visibility != self.previewed_visibility {
            self.previewed_visibility = self.visibility;
            preview.visibility = Some(self.visibility);
        }
        if self.inputs != self.previewed {
            if self.inputs != self.seen_inputs {
                self.seen_inputs = self.inputs.clone();
                self.settle_at = Some(now + Duration::from_millis(INPUT_SETTLE_MS));
            }
            let settled = self.settle_at.is_none_or(|at| now >= at);
            if settled || !ctx.egui_wants_keyboard_input() {
                self.settle_at = None;
                self.previewed = self.inputs.clone();
                preview.inputs = Some(self.inputs.clone());
            } else if let Some(at) = self.settle_at {
                ctx.request_repaint_after(at.saturating_duration_since(now));
            }
        }
        (preview != Preview::default()).then_some(preview)
    }

    fn has_inputs(&self) -> bool {
        !self.schema.inputs.is_empty()
    }

    fn has_style(&self) -> bool {
        !self.rows.is_empty()
    }

    /// The pages the script has: Inputs and Style when it has any, Visibility always.
    fn pages(&self) -> Vec<Page> {
        let mut pages = Vec::new();
        if self.has_inputs() {
            pages.push(Page::Inputs);
        }
        if self.has_style() {
            pages.push(Page::Style);
        }
        pages.push(Page::Visibility);
        pages
    }

    /// The page to show: the chosen one when the script has it, else its first.
    fn visible_page(&self) -> Page {
        let pages = self.pages();
        if pages.contains(&self.page) {
            self.page
        } else {
            pages[0]
        }
    }

    fn page_content(&mut self, ui: &mut Ui) {
        match self.page {
            Page::Visibility => {
                if !self.has_inputs() && !self.has_style() {
                    ui.label(kit::text(
                        tr!("This script has no inputs or style options."),
                        kit::size::BODY,
                        kit::REGULAR,
                        theme::text_secondary(),
                    ));
                    ui.add_space(8.0);
                }
                visibility_form::show(ui, &mut self.visibility);
            }
            Page::Style => {
                if let Some(next) = style_view::show(ui, &self.rows, &self.style) {
                    self.style = next;
                }
            }
            Page::Inputs => {
                let linked = inputs_form::Linked {
                    rows: &self.link_rows,
                    links: &self.links,
                    style: &self.style,
                };
                let edits = inputs_form::show_linked(ui, &self.schema, &self.inputs, &linked);
                if let Some(next) = edits.style {
                    self.style = next;
                }
                for edit in edits.inputs {
                    values::apply_edit(&mut self.inputs, &self.schema, edit);
                }
            }
        }
    }

    /// "Reset Style" on the Style page, then Cancel and OK at the trailing edge.
    fn footer(&mut self, ui: &mut Ui) -> Outcome {
        let mut outcome = Outcome::Open;
        let request = Cell::new(None);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if self.page == Page::Style
                && kit::push_button(ui, None, tr!("Reset Style"), !self.style.is_empty()).clicked()
            {
                self.style.clear();
            }
            self.defaults_menu(ui, &request);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if kit::sheet_button(ui, tr!("OK"), true, true).clicked() {
                    outcome = self.applied();
                }
                if kit::sheet_button(ui, tr!("Cancel"), false, true).clicked() {
                    outcome = Outcome::Cancel;
                }
            });
        });
        match request.get() {
            Some(MenuRequest::Reset) => self.reset_settings(),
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
        outcome
    }

    /// "Reset settings": the draft goes back to the saved default, or to the script's own
    /// defaults when none is saved. The timeframes stay.
    fn reset_settings(&mut self) {
        (self.inputs, self.style) = match &self.saved {
            Some(saved) => (
                saved
                    .inputs
                    .iter()
                    .map(|(id, value)| (id.clone(), value.clone().into()))
                    .collect(),
                saved.style.clone(),
            ),
            None => (InputValues::new(), HashMap::new()),
        };
        self.schema.type_values(&mut self.inputs);
        // A reset is not typing: it reaches the chart at once.
        self.seen_inputs = self.inputs.clone();
        self.settle_at = None;
    }

    /// The footer's leading slot: reset to the saved default (or to none), save the draft as the
    /// default, or forget the saved one.
    fn defaults_menu(&self, ui: &mut Ui, request: &Cell<Option<MenuRequest>>) {
        let button = kit::push_button(ui, Some(Icon::Layers), tr!("Defaults"), true);
        kit::fitted_menu(
            ui,
            &button,
            egui::RectAlign::TOP_START,
            &[
                tr!("Reset settings"),
                tr!("Save as default"),
                tr!("Remove my default"),
            ],
            |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                if kit::menu_item(ui, Icon::Undo, tr!("Reset settings"), true, false) {
                    request.set(Some(MenuRequest::Reset));
                    ui.close();
                }
                if kit::menu_item(
                    ui,
                    Icon::Check,
                    tr!("Save as default"),
                    self.script_id.is_some(),
                    false,
                ) {
                    request.set(Some(MenuRequest::Save));
                    ui.close();
                }
                if kit::menu_item(
                    ui,
                    Icon::Trash,
                    tr!("Remove my default"),
                    self.saved.is_some(),
                    false,
                ) {
                    request.set(Some(MenuRequest::Remove));
                    ui.close();
                }
            },
        );
    }

    /// What Apply asks for. Values nobody touched stay as they were saved: handing them back
    /// retyped would count as a change to the script.
    fn applied(&self) -> Outcome {
        Outcome::Apply {
            inputs: (self.inputs != self.opened).then(|| self.inputs.clone()),
            style: (self.style != self.opened_style).then(|| self.applied_style()),
            visibility: (self.visibility != self.opened_visibility).then_some(self.visibility),
        }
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

/// Moves `draft`, edited from `opened`, onto `now`: the entries edited keep their edit, every
/// other one is `now`'s.
fn rebase<V: Clone + PartialEq>(
    draft: &mut HashMap<String, V>,
    opened: &mut HashMap<String, V>,
    now: HashMap<String, V>,
) {
    if *opened == now {
        return;
    }
    let mut next = now.clone();
    for key in draft.keys().chain(opened.keys()) {
        if draft.get(key) != opened.get(key) {
            match draft.get(key) {
                Some(value) => next.insert(key.clone(), value.clone()),
                None => next.remove(key),
            };
        }
    }
    *draft = next;
    *opened = now;
}

/// `rows`, then each stand-in for a plot `rows` lacks.
fn with_stand_ins(rows: &[StyleRow], stand_ins: &[StyleRow]) -> Vec<StyleRow> {
    let mut out = rows.to_vec();
    for row in stand_ins {
        if !rows
            .iter()
            .any(|have| have.kind == row.kind && have.output_id == row.output_id)
        {
            out.push(row.clone());
        }
    }
    out
}

/// The links whose plot is one of `rows`.
fn matched_links(links: &[ColorLink], rows: &[StyleRow]) -> Vec<ColorLink> {
    links
        .iter()
        .filter(|link| {
            rows.iter()
                .any(|row| row.kind == link.kind && row.output_id == link.output_id)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::compiler::program::InputValue;
    use crate::pine::outputs::style_overrides::StyleKind;
    use eframe::egui::{self, pos2, vec2};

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
            default_join: None,
            default_kind: None,
            default_line_style: None,
            default_price_line: None,
        }
    }

    fn anchor() -> Rect {
        Rect::from_min_size(pos2(300.0, 40.0), vec2(80.0, 20.0))
    }

    fn draw(popover: &mut PineSettingsPopover) -> Outcome {
        let ctx = Context::default();
        let mut outcome = Outcome::Open;
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let shown = popover.show(ui.ctx());
                if shown != Outcome::Open {
                    outcome = shown;
                }
            });
            output.textures_delta.clear();
        }
        outcome
    }

    #[test]
    fn the_title_is_the_declaration_and_the_schema_comes_from_the_source() {
        let source =
            "//@version=5\nindicator(\"My RSI\")\nlen = input.int(14, \"Length\")\nplot(close)";
        let popover = PineSettingsPopover::open(3, &instance(source), Vec::new(), anchor());
        assert_eq!(popover.title, "My RSI");
        assert_eq!(popover.schema.inputs.len(), 1);
        assert!(popover.is_for(3, 1) && !popover.is_for(2, 1));
    }

    #[test]
    fn the_popover_draws_both_pages_and_waits_for_a_choice() {
        let source = "//@version=5\nindicator(\"X\")\nlen = input.int(14, \"Length\")\nplot(close)";
        let mut popover = PineSettingsPopover::open(1, &instance(source), vec![row()], anchor());
        assert_eq!(draw(&mut popover), Outcome::Open);
        popover.page = Page::Style;
        popover
            .style
            .insert("plot.0.visible".into(), "false".into());
        let Outcome::Preview(preview) = draw(&mut popover) else {
            panic!("a style edit goes to the chart at once");
        };
        assert_eq!(preview.style.map(|style| style.len()), Some(1));
        assert_eq!(preview.inputs, None);
        assert_eq!(draw(&mut popover), Outcome::Open, "sent once");
    }

    #[test]
    fn apply_hands_back_inputs_only_when_one_changed() {
        let source =
            "//@version=6\nindicator(\"X\")\nlevel = input.price(100, \"Level\")\nplot(close)";
        let mut saved = instance(source);
        // Saved before decimal inputs were typed: a whole number for a price.
        saved.set_input_values(&InputValues::from([(
            "level".to_owned(),
            InputValue::Int(100),
        )]));
        let mut popover = PineSettingsPopover::open(1, &saved, Vec::new(), anchor());
        assert!(matches!(
            popover.applied(),
            Outcome::Apply { inputs: None, .. }
        ));
        popover
            .inputs
            .insert("level".to_owned(), InputValue::Float(101.5));
        assert!(matches!(
            popover.applied(),
            Outcome::Apply {
                inputs: Some(_),
                ..
            }
        ));
    }

    /// An undo while the popover is up: Apply must not put the undone values back.
    #[test]
    fn what_was_not_edited_follows_the_script_as_it_changes_underneath() {
        let source = "//@version=6\nindicator(\"X\")\na = input.int(1, \"A\")\n\
            b = input.int(2, \"B\")\nplot(close)";
        let mut changed = instance(source);
        changed.set_input_values(&InputValues::from([("a".to_owned(), InputValue::Int(5))]));
        changed
            .style_overrides
            .insert("plot.0.visible".into(), "false".into());
        let mut popover = PineSettingsPopover::open(1, &changed, Vec::new(), anchor());
        let undone = instance(source);
        popover.follow(&undone);
        assert_eq!(
            popover.applied(),
            Outcome::Apply {
                inputs: None,
                style: None,
                visibility: None
            }
        );

        let mut popover = PineSettingsPopover::open(1, &changed, Vec::new(), anchor());
        popover.inputs.insert("b".to_owned(), InputValue::Int(7));
        popover.follow(&undone);
        assert_eq!(
            popover.applied(),
            Outcome::Apply {
                inputs: Some(InputValues::from([("b".to_owned(), InputValue::Int(7))])),
                style: None,
                visibility: None
            }
        );
    }

    #[test]
    fn a_script_with_nothing_to_style_stays_on_its_inputs() {
        let source = "//@version=5\nindicator(\"X\")\nlen = input.int(14, \"Length\")\nplot(close)";
        let mut popover = PineSettingsPopover::open(1, &instance(source), Vec::new(), anchor());
        popover.page = Page::Style;
        draw(&mut popover);
        assert_eq!(popover.page, Page::Inputs);
    }

    #[test]
    fn the_pages_follow_what_the_script_has() {
        let with_inputs =
            "//@version=5\nindicator(\"X\")\nlen = input.int(14, \"Length\")\nplot(close)";
        let page = |source: &str, rows: Vec<StyleRow>, chosen: Page| {
            let mut popover = PineSettingsPopover::open(1, &instance(source), rows, anchor());
            popover.page = chosen;
            draw(&mut popover);
            (popover.has_inputs(), popover.has_style(), popover.page)
        };
        // Both: the switcher is there and the choice is kept.
        assert_eq!(
            page(with_inputs, vec![row()], Page::Style),
            (true, true, Page::Style)
        );
        assert_eq!(
            page(with_inputs, vec![row()], Page::Inputs),
            (true, true, Page::Inputs)
        );
        // Only inputs: no Style page to be on.
        assert_eq!(
            page(with_inputs, Vec::new(), Page::Style),
            (true, false, Page::Inputs)
        );
        // Only style: straight to it, whatever page was remembered.
        assert_eq!(
            page("plot(close)", vec![row()], Page::Inputs),
            (false, true, Page::Style)
        );
        // Neither: only the Visibility page.
        assert_eq!(
            page("plot(close)", Vec::new(), Page::Style),
            (false, false, Page::Visibility)
        );
    }

    #[test]
    fn visibility_edits_come_back_in_apply_and_the_menu_asks_for_defaults() {
        let source = "//@version=5\nindicator(\"X\")\nlen = input.int(14, \"Length\")\nplot(close)";
        let mut script = instance(source);
        script.script_id = Some("x".into());
        let mut popover = PineSettingsPopover::open(1, &script, Vec::new(), anchor());
        assert!(matches!(
            popover.applied(),
            Outcome::Apply {
                visibility: None,
                ..
            }
        ));
        popover.visibility = Visibility::ALL.with_row(crate::model::VisibilityRow::ALL[0], false);
        let Outcome::Apply { visibility, .. } = popover.applied() else {
            panic!("an Apply");
        };
        assert_eq!(visibility, Some(popover.visibility));
        popover.page = Page::Visibility;
        assert!(matches!(draw(&mut popover), Outcome::Preview(_)));
        assert_eq!(draw(&mut popover), Outcome::Open);
        assert_eq!(popover.script_id(), Some("x"));
        popover.set_saved_default(Some(ScriptDefault::default()));
        assert!(popover.saved.is_some());
    }

    #[test]
    fn apply_drops_style_choices_for_outputs_that_are_gone() {
        let mut popover =
            PineSettingsPopover::open(1, &instance("plot(close)"), vec![row()], anchor());
        popover
            .style
            .insert("plot.0.visible".into(), "false".into());
        popover
            .style
            .insert("plot.9.visible".into(), "false".into());
        let kept = popover.applied_style();
        assert_eq!(kept.len(), 1);
        assert!(kept.contains_key("plot.0.visible"));
        // With no rows to judge by (the script has not run) nothing is dropped.
        popover.rows.clear();
        assert_eq!(popover.applied_style().len(), 2);
    }

    const LINKED: &str = "//@version=5\nindicator(\"X\")\nup = input.color(color.green, \"Up\")\nplot(close, color = close > open ? up : na)";
    const REASSIGNED: &str = "//@version=5\nindicator(\"X\")\nc = input.color(color.red, \"C\")\nc := color.blue\nplot(close, color = c)";

    fn links_of(source: &str) -> Vec<ColorLink> {
        let program = compiler::compile(source, Limits::default(), &LibraryRegistry);
        color_links(&program.statements, &program.input_schema)
    }

    #[test]
    fn a_colour_input_that_colours_a_plot_is_linked_even_before_the_script_has_run() {
        let links = links_of(LINKED);
        assert_eq!(links.len(), 1);
        let plot = StyleRow {
            output_id: links[0].output_id,
            ..row()
        };
        let popover = PineSettingsPopover::open(1, &instance(LINKED), vec![plot], anchor());
        assert_eq!(popover.links, links);
        // A hidden script never runs: its plot is read off the source, so the colour input still
        // gets its line width, but there is no Style page.
        let mut popover = PineSettingsPopover::open(1, &instance(LINKED), Vec::new(), anchor());
        assert_eq!(popover.links, links);
        assert_eq!(popover.link_rows.len(), 1);
        assert_eq!(popover.link_rows[0].default_width, Some(1));
        assert!(popover.needs_rows());
        // Once it runs, the run's rows take over.
        let ran = StyleRow {
            output_id: links[0].output_id,
            default_width: Some(4),
            ..row()
        };
        popover.set_rows(vec![ran]);
        assert_eq!(popover.link_rows.len(), 1);
        assert_eq!(popover.link_rows[0].default_width, Some(4));
        assert!(links_of(REASSIGNED).is_empty());
    }

    #[test]
    fn the_inputs_page_of_a_linked_script_draws_without_edits() {
        let plot = StyleRow {
            output_id: links_of(LINKED)[0].output_id,
            ..row()
        };
        let mut popover = PineSettingsPopover::open(1, &instance(LINKED), vec![plot], anchor());
        popover.page = Page::Inputs;
        assert_eq!(draw(&mut popover), Outcome::Open);
        assert!(popover.style.is_empty());
    }

    /// Many inputs, a legend chip half way down the window: the popover takes the window's whole
    /// height instead of one side of the chip, and stays inside it, with and without the page
    /// switcher.
    #[test]
    fn a_long_list_of_inputs_takes_the_windows_height() {
        let inputs: String = (0..40)
            .map(|n| format!("i{n} = input.int({n}, \"Input {n}\")\n"))
            .collect();
        let title = "A very long indicator name ".repeat(6);
        let source = format!("//@version=6\nindicator(\"{title}\")\n{inputs}plot(close)");
        let id = Id::unique(("pine-settings-popover", 1_u64, 1_u64));
        for (height, rows) in [(900.0, Vec::new()), (1400.0, vec![row()])] {
            let anchor = Rect::from_min_size(pos2(300.0, height / 2.0), vec2(80.0, 20.0));
            let mut popover = PineSettingsPopover::open(1, &instance(&source), rows, anchor);
            let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, height));
            let ctx = Context::default();
            for _ in 0..4 {
                let raw = egui::RawInput {
                    screen_rect: Some(window),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(raw, |ui| {
                    popover.show(ui.ctx());
                });
                output.textures_delta.clear();
            }
            let panel = ctx
                .memory(|memory| memory.area_rect(id))
                .expect("the popover");
            assert!(panel.height() > height - 80.0, "{panel:?}");
            assert!(window.contains_rect(panel), "{panel:?}");
            // Clear of the tab strip and its window buttons.
            assert!(
                panel.top() >= crate::ui::window::tab_bar::HEIGHT,
                "{panel:?}"
            );
        }
    }

    /// Draws `popover` once in a 1000 by 900 window and returns where its panel is.
    fn frame_in(
        ctx: &Context,
        popover: &mut PineSettingsPopover,
        events: Vec<egui::Event>,
    ) -> (Outcome, Rect) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 900.0))),
            events,
            ..Default::default()
        };
        let mut outcome = Outcome::Open;
        let mut output = ctx.run_ui(raw, |ui| outcome = popover.show(ui.ctx()));
        output.textures_delta.clear();
        let id = Id::unique(("pine-settings-popover", 1_u64, 1_u64));
        let panel = ctx
            .memory(|memory| memory.area_rect(id))
            .expect("the popover");
        (outcome, panel)
    }

    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// A page or a density that makes the popover shorter must neither close it nor move the part
    /// under the pointer.
    #[test]
    fn a_click_that_shortens_the_popover_leaves_it_open_and_its_top_in_place() {
        let inputs: String = (0..40)
            .map(|n| format!("i{n} = input.int({n}, \"Input {n}\")\n"))
            .collect();
        let source = format!("//@version=6\nindicator(\"X\")\n{inputs}plot(close)");
        for top in [120.0, 450.0, 800.0] {
            for in_one_frame in [true, false] {
                let anchor = Rect::from_min_size(pos2(300.0, top), vec2(80.0, 20.0));
                let mut popover =
                    PineSettingsPopover::open(1, &instance(&source), vec![row()], anchor);
                let ctx = Context::default();
                let mut tall = Rect::NOTHING;
                for _ in 0..4 {
                    tall = frame_in(&ctx, &mut popover, Vec::new()).1;
                }
                // The Style half of the page switcher.
                let at = pos2(tall.left() + tall.width() * 0.5, tall.top() + 66.0);
                frame_in(&ctx, &mut popover, vec![egui::Event::PointerMoved(at)]);
                let mut seen = Vec::new();
                if in_one_frame {
                    seen.push(frame_in(
                        &ctx,
                        &mut popover,
                        vec![button(at, true), button(at, false)],
                    ));
                } else {
                    seen.push(frame_in(&ctx, &mut popover, vec![button(at, true)]));
                    seen.push(frame_in(&ctx, &mut popover, vec![button(at, false)]));
                }
                for _ in 0..4 {
                    seen.push(frame_in(&ctx, &mut popover, Vec::new()));
                }
                let case = format!("anchor {top}, one frame {in_one_frame}: {tall:?} {seen:?}");
                assert_eq!(popover.page, Page::Style, "{case}");
                assert!(
                    seen.iter().all(|(outcome, _)| *outcome == Outcome::Open),
                    "{case}"
                );
                let short = seen.last().expect("frames").1;
                assert!(short.height() < tall.height(), "{case}");
                assert!(short.contains(at), "{case}");
            }
        }
    }

    /// Above its anchor the popover hangs from its bottom, so a shorter page moves the switcher
    /// away from the pointer: that click is still one inside the popover.
    #[test]
    fn a_shorter_page_does_not_close_a_popover_above_its_anchor() {
        let inputs: String = (0..8)
            .map(|n| format!("i{n} = input.int({n}, \"Input {n}\")\n"))
            .collect();
        let source = format!("//@version=6\nindicator(\"X\")\n{inputs}plot(close)");
        let anchor = Rect::from_min_size(pos2(300.0, 850.0), vec2(80.0, 20.0));
        let mut popover = PineSettingsPopover::open(1, &instance(&source), vec![row()], anchor);
        let ctx = Context::default();
        let mut tall = Rect::NOTHING;
        for _ in 0..4 {
            tall = frame_in(&ctx, &mut popover, Vec::new()).1;
        }
        assert!(tall.bottom() <= anchor.top(), "{tall:?}");
        let at = pos2(tall.left() + tall.width() * 0.5, tall.top() + 66.0);
        frame_in(&ctx, &mut popover, vec![egui::Event::PointerMoved(at)]);
        let click = vec![button(at, true), button(at, false)];
        let mut outcomes = vec![frame_in(&ctx, &mut popover, click).0];
        for _ in 0..3 {
            outcomes.push(frame_in(&ctx, &mut popover, Vec::new()).0);
        }
        assert_eq!(popover.page, Page::Style);
        assert!(
            outcomes.iter().all(|outcome| *outcome == Outcome::Open),
            "{outcomes:?}"
        );
    }

    /// The popover as pictures. Run by hand with `DEGENVIEW_GALLERY_DIR` set.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn gallery_of_the_popover() {
        use crate::ui::render_tests::{Screen, gallery_dir};
        if gallery_dir().is_none() {
            return;
        }
        let source = "//@version=5\nindicator(\"Squeeze Momentum\")\nlen = input.int(20, \"Length\")\nmult = input.float(2.0, \"Multiplier\")\nplot(close)";
        for (name, page) in [
            ("popover-inputs", Page::Inputs),
            ("popover-style", Page::Style),
        ] {
            let mut popover =
                PineSettingsPopover::open(1, &instance(source), vec![row()], anchor());
            popover.page = page;
            let mut screen = Screen::new(vec2(560.0, 520.0));
            let mut last = None;
            for _ in 0..4 {
                last = Some(screen.run(Vec::new(), |ui| {
                    popover.show(ui.ctx());
                }));
            }
            screen.save(name, last.expect("a frame"));
        }
        let inputs: String = (0..30)
            .map(|n| format!("i{n} = input.int({n}, \"Input {n}\")\n"))
            .collect();
        let source = format!("//@version=6\nindicator(\"Many inputs\")\n{inputs}plot(close)");
        for (name, top) in [("popover-long-top", 100.0), ("popover-long-middle", 450.0)] {
            let anchor = Rect::from_min_size(pos2(300.0, top), vec2(80.0, 20.0));
            let mut popover = PineSettingsPopover::open(1, &instance(&source), vec![row()], anchor);
            let mut screen = Screen::new(vec2(900.0, 900.0));
            let mut last = None;
            for _ in 0..4 {
                last = Some(screen.run(Vec::new(), |ui| {
                    popover.show(ui.ctx());
                }));
            }
            screen.save(name, last.expect("a frame"));
        }
    }

    #[test]
    fn escape_in_an_input_leaves_the_field_before_the_popover() {
        use crate::ui::kit::focus::testing::{key, type_into};
        use eframe::egui::{Event, Id, Key, Modifiers};
        let source = "//@version=5\nindicator(\"X\")\nlen = input.int(14, \"Length\")\nplot(close)";
        let mut popover = PineSettingsPopover::open(1, &instance(source), Vec::new(), anchor());
        let input = popover.schema.inputs[0].id.clone();
        let edit = Id::unique(("input-int", &input)).with("edit");
        let ctx = Context::default();
        let mut frame = |events: Vec<Event>| {
            let raw = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut outcome = Outcome::Open;
            let mut output = ctx.run_ui(raw, |ui| outcome = popover.show(ui.ctx()));
            output.textures_delta.clear();
            (outcome, popover.inputs.len())
        };
        let escape = || vec![key(Key::Escape, Modifiers::NONE)];

        type_into(&ctx, edit, Some("30"), |events| {
            frame(events);
        });
        assert_eq!(frame(escape()), (Outcome::Open, 0));
        assert_eq!(frame(Vec::new()), (Outcome::Open, 0), "nothing was set");
        assert_ne!(frame(escape()).0, Outcome::Open, "the next Esc closes it");
    }
}
