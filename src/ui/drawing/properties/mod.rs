//! The properties dialog of a drawing: Style, Text, Coordinates and Visibility, each offering
//! only what the drawing's tool supports (`Tool::caps`). It edits a working copy that the chart
//! shows live; OK commits it as one change and Cancel (or Escape) throws it away, so a dialog
//! session is at most one undo step and a cancelled one is none.

use crate::format;
use crate::i18n::tr;
use crate::model::chart::template::TemplateId;
use crate::model::drawings::style::DrawingStyle;
use crate::model::{Caps, Drawing, Geometry, Tool};
use crate::store::drawing_template::DrawingTemplateStore;
use crate::ui::chart::settings::style::number_field;
use crate::ui::icons::Icon;
use crate::ui::kit;
use crate::ui::kit::date_picker;
use eframe::egui::{self, Context, Id, Ui};

const WIDTH: f32 = 440.0;
/// The vertical rhythm between the cards of a page, as on the chart settings pages.
const CARD_SPACING: f32 = 8.0;
/// The outer width of a menu picker, which the other right-hand inputs match.
const CONTROL_WIDTH: f32 = 130.0;
/// How many anchors the Coordinates tab lists; a long path keeps the rest on the chart.
const MAX_LISTED: usize = 40;

mod content;
mod coordinates;
mod fib_pages;
mod forecast_pages;
mod levels;
mod rows;
mod style;
mod templates;
mod text;
mod visibility;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Tab {
    Style,
    /// The regression trend's source, deviations and lines.
    Inputs,
    /// The extra lines of a channel or a pitchfork.
    Levels,
    Text,
    /// What a content tool shows: an image's picture, name and opacity.
    Content,
    /// A Post card's link, preview and size.
    Link,
    Coordinates,
    Visibility,
}

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Self::Style => tr!("Style"),
            Self::Inputs => tr!("Inputs"),
            Self::Levels => tr!("Levels"),
            Self::Text => tr!("Text"),
            Self::Content => tr!("Image"),
            Self::Link => tr!("Link"),
            Self::Coordinates => tr!("Coordinates"),
            Self::Visibility => tr!("Visibility"),
        }
    }
}

/// What the dialog wants done this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Open,
    /// OK: replace the drawing with this one.
    Apply(Box<Drawing>),
    Cancel,
}

/// The text a coordinate field is being edited as: the time as the date picker reads and
/// writes it, UTC `YYYY-MM-DD HH:MM`.
#[derive(Clone, Default)]
struct CoordinateText {
    time: String,
}

/// A name being asked for: a new template's, or a template's new name.
struct Prompt {
    rename: Option<TemplateId>,
    name: String,
    error: Option<String>,
    focus: bool,
}

/// What the template menu last did, shown beside it.
struct Notice {
    text: String,
    error: bool,
    /// The frame time it was first drawn at; it clears four seconds later.
    since: Option<f64>,
}

pub struct DrawingProperties {
    pub chart_id: u64,
    draft: Drawing,
    tool: Tool,
    /// The look the user has not chosen here: the one the dialog opened with, or the one it
    /// showed when they forgot the tool's default. OK remembers a look only when it differs.
    look_baseline: Option<DrawingStyle>,
    tab: Tab,
    coordinates: Vec<CoordinateText>,
    /// No frame has been drawn yet, so a calendar an earlier dialog left open is still to close.
    fresh: bool,
    prompt: Option<Prompt>,
    notice: Option<Notice>,
    rename: kit::RenameState,
    /// The tallest page content seen, so switching tabs does not resize the dialog.
    page_height: f32,
    /// The sheet's width: `WIDTH`, or wider when the tab bar needs more.
    width: f32,
    /// The picture the Image tab previews, with the texture it was uploaded as.
    preview: Option<(String, egui::TextureHandle)>,
    /// A new picture was asked for; the workspace takes the request and runs the picker.
    replace_requested: bool,
}

/// Whether the style page has anything to show for these capabilities.
fn has_style_page(caps: Caps) -> bool {
    [
        Caps::COLOR,
        Caps::WIDTH,
        Caps::DASH,
        Caps::FILL,
        Caps::EXTEND,
        Caps::MIDDLE_LINE,
        Caps::ENDS,
        Caps::STATS,
        Caps::PRICE_LABELS,
        Caps::TIME_LABEL,
        Caps::MIDDLE_POINT,
        Caps::BOX,
        Caps::EMOJI,
        Caps::PROFILE,
    ]
    .into_iter()
    .any(|cap| caps.has(cap))
}

/// Whether the tool has inputs of its own: a regression's, a pattern's, a wave's, a position's, a
/// forecast's, a bars pattern's, a ghost feed's, a VWAP's, a profile's or a measurer's.
fn has_inputs_page(caps: Caps) -> bool {
    [
        Caps::REGRESSION,
        Caps::PATTERN,
        Caps::WAVE,
        Caps::POSITION,
        Caps::FORECAST,
        Caps::BARS,
        Caps::GHOST,
        Caps::VWAP,
        Caps::PROFILE,
        Caps::MEASURE,
    ]
    .into_iter()
    .any(|cap| caps.has(cap))
}

impl DrawingProperties {
    /// A dialog for `drawing`; `None` for a ruler or a row this version cannot read, which
    /// have no properties.
    pub fn new(chart_id: u64, drawing: &Drawing) -> Option<Self> {
        let tool = drawing.tool()?;
        if drawing.is_ruler() {
            return None;
        }
        let mut dialog = Self {
            chart_id,
            draft: drawing.clone(),
            tool,
            look_baseline: drawing.style().copied(),
            tab: Tab::Style,
            coordinates: Vec::new(),
            fresh: true,
            prompt: None,
            notice: None,
            rename: kit::RenameState::default(),
            page_height: 0.0,
            width: WIDTH,
            preview: None,
            replace_requested: false,
        };
        dialog.tab = dialog.tabs()[0];
        dialog.reset_coordinate_text();
        Some(dialog)
    }

    #[cfg(test)]
    pub fn set_draft_text_for_test(&mut self, text: &str) {
        self.draft.set_text(text);
    }

    /// The drawing as edited so far; the chart shows it in place of the stored one.
    pub fn draft(&self) -> &Drawing {
        &self.draft
    }

    /// Whether OK would give the drawing a look the user chose, one to remember for the
    /// tool's next drawing.
    pub fn has_new_look(&self) -> bool {
        self.draft.style().copied() != self.look_baseline
    }

    /// Whether the user asked for another picture since this was last called.
    pub fn take_replace_request(&mut self) -> bool {
        std::mem::take(&mut self.replace_requested)
    }

    /// Hands the dialog the picture a replacement stored, so the draft shows it and keeps the
    /// drawing's own size, opacity and name when the user has set one.
    pub fn replace_picture(
        &mut self,
        content: &crate::model::annotation::image_content::ImageContent,
    ) {
        if let Some(Geometry::Image(image)) = self.draft.geometry_mut() {
            image.swap_picture(content);
        }
    }

    fn tabs(&self) -> Vec<Tab> {
        let caps = self.tool.caps();
        let mut tabs = Vec::new();
        // TradingView puts a volume profile's Inputs before its Style.
        let inputs_first = caps.has(Caps::PROFILE);
        if inputs_first && has_inputs_page(caps) {
            tabs.push(Tab::Inputs);
        }
        if has_style_page(caps) {
            tabs.push(Tab::Style);
        }
        if !inputs_first && has_inputs_page(caps) {
            tabs.push(Tab::Inputs);
        }
        if caps.has(Caps::LEVELS) {
            tabs.push(Tab::Levels);
        }
        if caps.has(Caps::TEXT) || caps.has(Caps::AUTO_TEXT) {
            tabs.push(Tab::Text);
        }
        match self.draft.geometry() {
            Some(Geometry::Image(_)) => tabs.push(Tab::Content),
            Some(Geometry::Card { .. }) => tabs.push(Tab::Link),
            _ => {}
        }
        if !matches!(self.tool, Tool::Brush | Tool::Highlighter) {
            tabs.push(Tab::Coordinates);
        }
        tabs.push(Tab::Visibility);
        tabs
    }

    fn reset_coordinate_text(&mut self) {
        self.coordinates = self
            .draft
            .anchors()
            .iter()
            .map(|anchor| CoordinateText {
                time: format::timestamp(anchor.time_ms),
            })
            .collect();
    }

    /// Shows the dialog. Call every frame while it is open.
    pub fn show(&mut self, ctx: &Context, templates: &mut DrawingTemplateStore) -> Outcome {
        if self.fresh {
            self.close_calendars(ctx);
        }
        // Escape and Return belong to an open calendar before they reach the dialog.
        let calendar_open = self.calendar_open(ctx);
        let tabs: Vec<(Tab, &str)> = self
            .tabs()
            .into_iter()
            .map(|tab| (tab, tab.title()))
            .collect();
        self.width = {
            let measure = egui::Ui::new(
                ctx.clone(),
                Id::unique("drawing-properties-measure"),
                egui::UiBuilder::new()
                    .layer_id(egui::LayerId::background())
                    .max_rect(ctx.content_rect()),
            );
            kit::SettingsDialog::width_for(&measure, &tabs, WIDTH)
        };
        let title = match self.draft.filing().map_or("", |filing| filing.name.trim()) {
            "" => self.tool.label().to_string(),
            name => name.to_string(),
        };
        let mut state = kit::DialogState::new(self.tab);
        state.page_height = self.page_height;
        state.fresh = self.fresh;
        let mut rename = std::mem::take(&mut self.rename);
        let id = Id::unique(("drawing-properties", self.draft.id()));
        let width = self.width;
        let has_style = self.draft.style().is_some();
        let action = {
            let this = std::cell::RefCell::new(&mut *self);
            kit::SettingsDialog {
                id,
                title: &title,
                rename: Some(&mut rename),
                tabs: &tabs,
                width,
                blocked: calendar_open,
                live: false,
            }
            .show(
                ctx,
                &mut state,
                |ui, tab| kit::sheet::per_window(ui, |ui| this.borrow_mut().page(ui, tab)),
                |ui| {
                    if has_style {
                        this.borrow_mut().template_footer(ui, templates);
                    }
                },
            )
        };
        self.rename = rename;
        self.tab = state.tab;
        self.page_height = state.page_height;
        self.fresh = state.fresh;
        let outcome = match action {
            kit::DialogAction::None => Outcome::Open,
            kit::DialogAction::Ok => Outcome::Apply(Box::new(self.draft.clone())),
            kit::DialogAction::Cancel => Outcome::Cancel,
            kit::DialogAction::Renamed(name) => {
                if let Some(filing) = self.draft.filing_mut() {
                    filing.name = crate::model::drawings::filing::clean_name(&name);
                }
                Outcome::Open
            }
        };
        if !matches!(outcome, Outcome::Open) {
            self.close_calendars(ctx);
        }
        outcome
    }

    fn time_id(&self, index: usize) -> Id {
        Id::unique(("drawing-time", self.draft.id(), index))
    }

    fn calendar_open(&self, ctx: &Context) -> bool {
        (0..self.coordinates.len().min(MAX_LISTED))
            .any(|index| date_picker::is_open(ctx, self.time_id(index)))
    }

    fn close_calendars(&self, ctx: &Context) {
        for index in 0..self.coordinates.len().min(MAX_LISTED) {
            date_picker::close(ctx, self.time_id(index));
        }
    }

    fn page(&mut self, ui: &mut Ui, tab: Tab) {
        ui.spacing_mut().item_spacing.y = CARD_SPACING;
        match tab {
            Tab::Style => self.style_page(ui),
            Tab::Inputs => self.inputs_page(ui),
            Tab::Levels => self.levels_page(ui),
            Tab::Text => self.text_page(ui),
            Tab::Content => self.content_page(ui),
            Tab::Link => self.link_page(ui),
            Tab::Coordinates => self.coordinates_page(ui),
            Tab::Visibility => self.visibility_page(ui),
        }
    }

    fn style(&self) -> DrawingStyle {
        self.draft.style().copied().unwrap_or_default()
    }

    fn set_style(&mut self, style: DrawingStyle) {
        self.draft.set_style(style);
    }
}

#[cfg(test)]
mod tests;
