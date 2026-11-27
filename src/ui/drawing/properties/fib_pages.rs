//! The Fibonacci and Gann tools' part of the Style page: the trend line, the look of the levels,
//! how far they extend, every list of levels as TradingView's two-column grid (switch, ratio,
//! colour), and the switches of the tool's labels.
//!
//! Every control here is one the drawing honours: a tool shows exactly the controls its
//! [`Features`](crate::model::fib::Features) list.

use super::rows::{Page, color_check_row, color_well, pick_row, toggle_row};
use super::{DrawingProperties, Icon, Id, Ui, number_field};
use crate::model::Tool;
use crate::model::chart::kind::LineDash;
use crate::model::drawings::style::{
    DrawingStyle, HorizontalAlign, MAX_LEVEL_RATIO, VerticalAlign,
};
use crate::model::fib;
use crate::model::fib::Caption;
use crate::model::fib::style::{FibLevel, FibStyle, LevelSet};
use crate::ui::{kit, theme};
use eframe::egui::{self, Align, Layout, vec2};

/// The font sizes a label may have.
const FONT_SIZES: std::ops::RangeInclusive<f64> = 8.0..=72.0;
/// The gap between the grid's two columns.
const COLUMN_GAP: f32 = 16.0;
/// The thicknesses the "Levels line" row offers.
const LEVEL_WIDTHS: [(f32, &str); 4] = [(1.0, "1px"), (2.0, "2px"), (3.0, "3px"), (4.0, "4px")];

/// The tool's features, or none for a tool that is not a Fibonacci or Gann one.
fn features(tool: Tool) -> Option<crate::model::fib::Features> {
    crate::model::fib::features_of(tool)
}

/// The thickness and line style of the first level that is shown (the first level when none is):
/// what the "Levels line" row shows for all of them.
pub(super) fn levels_look(fib: &FibStyle) -> (f32, LineDash) {
    let all = fib
        .levels
        .as_slice()
        .iter()
        .chain(fib.second.as_slice())
        .chain(fib.third.as_slice());
    let first = all
        .clone()
        .find(|level| level.enabled)
        .or(all.clone().next());
    first.map_or((FibLevel::default().width, LineDash::Solid), |level| {
        (level.width, level.dash)
    })
}

/// Gives every level of every list one thickness and line style.
pub(super) fn set_levels_look(fib: &mut FibStyle, width: f32, dash: LineDash) {
    for level in fib
        .levels
        .as_mut_slice()
        .iter_mut()
        .chain(fib.second.as_mut_slice())
        .chain(fib.third.as_mut_slice())
    {
        level.width = width;
        level.dash = dash;
    }
}

impl DrawingProperties {
    /// The style's Fibonacci part, as the drawing is drawn: its own, or the tool's defaults.
    fn fib_style_of(&self, style: &DrawingStyle) -> FibStyle {
        style
            .fib
            .or_else(|| FibStyle::for_tool(self.tool))
            .unwrap_or_default()
    }

    /// Whether the Style page draws the tool's trend line itself, in place of the generic line rows.
    pub(super) fn fib_has_trend_row(&self) -> bool {
        features(self.tool).is_some_and(|features| features.trend_line)
    }

    /// Whether the tool's extension is a row of the Fibonacci part rather than two switches.
    pub(super) fn fib_has_extend_row(&self) -> bool {
        features(self.tool).is_some_and(|features| features.extend)
    }

    /// The top of the Fibonacci part: the trend line, the levels' line, the extension and the lists
    /// of levels, then the switch that gives them all one colour.
    pub(super) fn fib_level_rows(
        &mut self,
        ui: &mut Ui,
        page: &mut Page,
        style: &mut DrawingStyle,
    ) {
        let Some(features) = features(self.tool) else {
            return;
        };
        let mut fib = self.fib_style_of(style);
        if features.trend_line {
            page.section(ui, "Trend line", None);
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let start = ui.cursor().left();
                kit::check_row(ui, "Trend line", &mut fib.trend_line, None);
                let used = ui.cursor().left() - start;
                ui.add_space((kit::LABEL_WIDTH - used).max(8.0));
                color_well(ui, "Trend line color", &mut style.stroke.color);
                ui.add_space(8.0);
                let labels: Vec<String> =
                    LineDash::ALL.iter().map(|d| d.label().to_owned()).collect();
                let selected = LineDash::ALL
                    .iter()
                    .position(|d| *d == style.stroke.dash)
                    .unwrap_or(0);
                if let Some(index) = kit::menu_picker(ui, 100.0, &labels, selected, true) {
                    style.stroke.dash = LineDash::ALL[index];
                }
            });
            ui.add_space(5.0);
        }
        if !features.lists[0].is_empty() {
            let (mut width, mut dash) = levels_look(&fib);
            let before = (width, dash);
            kit::prop_row(ui, "Levels line", None, |ui| {
                let labels: Vec<String> =
                    LEVEL_WIDTHS.iter().map(|(_, l)| (*l).to_owned()).collect();
                let selected = LEVEL_WIDTHS
                    .iter()
                    .position(|(w, _)| (*w - width).abs() < 0.5)
                    .unwrap_or(0);
                if let Some(index) = kit::menu_picker(ui, 64.0, &labels, selected, true) {
                    width = LEVEL_WIDTHS[index].0;
                }
                ui.add_space(8.0);
                let labels: Vec<String> =
                    LineDash::ALL.iter().map(|d| d.label().to_owned()).collect();
                let selected = LineDash::ALL.iter().position(|d| *d == dash).unwrap_or(0);
                if let Some(index) = kit::menu_picker(ui, 100.0, &labels, selected, true) {
                    dash = LineDash::ALL[index];
                }
            });
            if (width, dash) != before {
                set_levels_look(&mut fib, width, dash);
            }
        }
        if features.extend {
            let mut choice = u8::from(style.extend_left) | (u8::from(style.extend_right) << 1);
            let options = [
                (0u8, "Don't extend"),
                (1, "Extend left"),
                (2, "Extend right"),
                (3, "Extend both"),
            ];
            pick_row(ui, "Extend", None, &options, &mut choice);
            style.extend_left = choice & 1 != 0;
            style.extend_right = choice & 2 != 0;
        }
        let lists = features.lists;
        let captions = features.captions;
        let several = lists.iter().filter(|title| !title.is_empty()).count() > 1;
        if !lists[0].is_empty() {
            let list = (lists[0], captions[0]);
            level_grid(ui, page, (0, several), list, &mut fib.levels, false);
        }
        if !lists[1].is_empty() {
            let list = (lists[1], captions[1]);
            level_grid(ui, page, (1, several), list, &mut fib.second, false);
        }
        if !lists[2].is_empty() {
            let list = (lists[2], captions[2]);
            level_grid(
                ui,
                page,
                (2, several),
                list,
                &mut fib.third,
                features.corners,
            );
        }
        if !lists[0].is_empty() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if kit::push_button(ui, Some(Icon::Undo), "Restore defaults", true).clicked() {
                    fib.restore_levels(self.tool);
                }
            });
        }
        ui.add_space(6.0);
        toggle_row(
            ui,
            Icon::Palette,
            "Use one color",
            "Draw every level in the line color.",
            &mut style.use_one_color,
        );
        style.fib = Some(fib);
    }

    /// The rest of the Fibonacci part of the Style page: what the tool alone has, and its labels.
    pub(super) fn fib_style_cards(
        &mut self,
        ui: &mut Ui,
        page: &mut Page,
        style: &mut DrawingStyle,
    ) {
        let Some(features) = features(self.tool) else {
            return;
        };
        let mut fib = self.fib_style_of(style);
        if features.reverse {
            toggle_row(
                ui,
                Icon::ArrowUpRight,
                "Reverse",
                "Flip the drawing round its anchors.",
                &mut fib.reverse,
            );
        }
        if features.log_levels {
            toggle_row(
                ui,
                Icon::PriceScale,
                "Levels based on log scale",
                "On a logarithmic chart, space levels by the ratio of the prices.",
                &mut fib.log_levels,
            );
        }
        if features.full_circles {
            toggle_row(
                ui,
                Icon::Circle,
                "Full circles",
                "Draw each arc as a whole circle.",
                &mut fib.full_circles,
            );
        }
        if features.counterclockwise {
            toggle_row(
                ui,
                Icon::Repeat,
                "Counterclockwise",
                "Turn the other way round.",
                &mut fib.counterclockwise,
            );
        }
        if !features.second_fill.is_empty() {
            toggle_row(
                ui,
                Icon::RectFill,
                features.second_fill,
                "A second background, behind the other set of levels.",
                &mut fib.second_fill,
            );
        }
        if !features.grid.is_empty() {
            color_check_row(
                ui,
                features.grid,
                "Grid color",
                &mut fib.grid.color,
                &mut fib.grid.enabled,
            );
        }
        if features.scale {
            let max = f64::from(crate::model::fib::style::MAX_SCALE);
            if let Some(scale) = kit::prop_row(
                ui,
                "Price per bar",
                Some("Zero takes it from the two anchors."),
                |ui| {
                    number_field(
                        ui,
                        Id::new("fib-scale"),
                        f64::from(fib.scale),
                        0.1,
                        0.0..=max,
                        4,
                    )
                },
            ) {
                fib.scale = scale as f32;
            }
        }
        if features.readout {
            toggle_row(
                ui,
                Icon::InfoCircle,
                "Ranges and ratio",
                "Show the time range, the price range and their ratio.",
                &mut fib.readout,
            );
        }

        if features.labels {
            page.section(ui, "Labels", None);
            toggle_row(
                ui,
                Icon::Hash,
                "Levels",
                "Print each level's value.",
                &mut fib.show_labels,
            );
            if features.percent && fib.show_labels {
                toggle_row(
                    ui,
                    Icon::Percent,
                    "Percents",
                    "Print values as percentages.",
                    &mut fib.as_percent,
                );
            }
            if features.prices {
                toggle_row(
                    ui,
                    Icon::Banknote,
                    "Prices",
                    "Print each level's price.",
                    &mut fib.show_prices,
                );
            }
            if features.align {
                let horizontal: Vec<(HorizontalAlign, &str)> = HorizontalAlign::ALL
                    .iter()
                    .map(|align| (*align, align.label()))
                    .collect();
                pick_row(ui, "Label position", None, &horizontal, &mut fib.label_h);
                let vertical: Vec<(VerticalAlign, &str)> = VerticalAlign::ALL
                    .iter()
                    .map(|align| (*align, align.label()))
                    .collect();
                pick_row(
                    ui,
                    "Label placement",
                    Some("Bottom puts the text on the line, top under it."),
                    &vertical,
                    &mut fib.label_v,
                );
            }
            if features.sides {
                for (title, value) in [
                    ("Left labels", &mut fib.sides.left),
                    ("Right labels", &mut fib.sides.right),
                    ("Top labels", &mut fib.sides.top),
                    ("Bottom labels", &mut fib.sides.bottom),
                ] {
                    toggle_row(ui, Icon::Tag, title, "", value);
                }
            }
            if let Some(size) = kit::prop_row(ui, "Font size", None, |ui| {
                number_field(
                    ui,
                    Id::new("fib-font-size"),
                    f64::from(style.text.size),
                    1.0,
                    FONT_SIZES,
                    0,
                )
            }) {
                style.text.size = size as f32;
            }
        }
        style.fib = Some(fib);
    }
}

/// One list of levels as a grid of two columns, each cell a switch, a ratio and a colour (and, for
/// an arc, the corner it is centred on); a level that is off is dimmed, its switch still live.
fn level_grid<const N: usize>(
    ui: &mut Ui,
    page: &mut Page,
    (list, titled): (usize, bool),
    (title, caption): (&str, Caption),
    levels: &mut LevelSet<N>,
    corners: bool,
) {
    if titled {
        page.titled_section(ui, title, None);
    } else {
        ui.add_space(8.0);
    }
    let cell = ((ui.available_width() - COLUMN_GAP) / 2.0).floor();
    let ratio_width = if corners {
        36.0
    } else if caption != Caption::None {
        44.0
    } else {
        64.0
    };
    let count = levels.len();
    for (row, chunk) in levels.as_mut_slice().chunks_mut(2).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = COLUMN_GAP;
            for (column, level) in chunk.iter_mut().enumerate() {
                let index = row * 2 + column;
                let id = Id::new(("fib-level", list, index));
                ui.allocate_ui_with_layout(
                    vec2(cell, 30.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        level_cell(ui, id, caption, corners, ratio_width, level);
                    },
                );
            }
        });
    }
    debug_assert_eq!(count, levels.len());
    if !levels.is_full() {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if kit::push_button(ui, Some(Icon::Plus), "Add level", true).clicked() {
                levels.push(levels.next_level());
            }
        });
    }
}

/// One level of the grid.
fn level_cell(
    ui: &mut Ui,
    id: Id,
    caption: Caption,
    corners: bool,
    ratio_width: f32,
    level: &mut FibLevel,
) {
    kit::checkbox(ui, &mut level.enabled);
    let enabled = level.enabled;
    kit::dimmed(ui, enabled, |ui| {
        let name = match caption {
            Caption::None => None,
            Caption::Angle => Some(fib::gann::angle_label(level.ratio)),
            Caption::Arc if !corners => Some(fib::gann::arc_label(level)),
            Caption::Arc => None,
        };
        if let Some(name) = name {
            ui.add_sized(
                [38.0, 22.0],
                egui::Label::new(kit::text(
                    name,
                    11.5,
                    kit::SEMIBOLD,
                    theme::text_secondary(),
                )),
            );
        }
        let max = f64::from(MAX_LEVEL_RATIO);
        if let Some(ratio) = number_field_row(ui, id, level.ratio, max, ratio_width) {
            level.ratio = ratio;
        }
        color_well(ui, "Level color", &mut level.color);
        if corners {
            let label = if level.alt { "Far" } else { "Near" };
            if kit::value_chip(ui, label, level.alt)
                .on_hover_text("The corner the arc is centred on")
                .clicked()
            {
                level.alt = !level.alt;
            }
        }
    });
}

fn number_field_row(ui: &mut Ui, id: Id, ratio: f32, max: f64, width: f32) -> Option<f32> {
    crate::ui::chart::settings::style::number_field_sized(
        ui,
        id.with("ratio"),
        f64::from(ratio),
        0.05,
        -max..=max,
        3,
        width,
    )
    .map(|value| value as f32)
}
