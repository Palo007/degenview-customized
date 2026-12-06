//! Drawing arguments as an MCP client sends them, checked before anything is queued.
//!
//! Everything here is a pure function of the arguments, so a request with a bad time, price,
//! colour or id is refused on the tool thread and never reaches the app. What needs the chart's
//! candles (snapping a time to its bar, reading a bar's high or low) is left as a spec and
//! resolved on the app thread by `mcp::chart::data`.

use crate::mcp::bridge::McpError;
use crate::mcp::types::parse_color;
use crate::model::chart::kind::{LineDash, Rgba};
use crate::model::drawings::MAX_TEXT_CHARS;
use crate::model::drawings::pane::PaneRef;
use crate::model::drawings::style::MAX_STROKE_WIDTH;
use crate::model::drawings::tool::Caps;
use crate::model::pattern::elliott::{Degree, WaveKind};
use degenview_market_core::calendar::parse_timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Drawings one `degenview_add_drawings` call may create (one undo step in the app).
pub const MAX_DRAWINGS_PER_CALL: usize = 25;
/// Drawings a chart may hold once a client has added to it. The app itself has no cap; this keeps
/// a looping client from burying a chart.
pub const MAX_DRAWINGS_PER_CHART: usize = 500;
/// Most points a polyline or a path takes.
pub const MAX_OPEN_POINTS: usize = 32;
/// Drawings one `degenview_delete_drawings` call may remove.
pub const MAX_DELETES_PER_CALL: usize = 50;
/// Latest time accepted: the end of year 9999.
const MAX_TIME_MS: i64 = 253_402_300_799_000;
/// The alpha of a fill colour given without one, matching the app's own default fill.
const DEFAULT_FILL_ALPHA: u8 = 51;

/// The drawings a client can create and edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum McpDrawingTool {
    /// A line through two points (`a`, `b`), optionally prolonged to the left and/or right.
    TrendLine,
    /// A box between two opposite corners (`a`, `b`), optionally prolonged left and/or right.
    Rectangle,
    /// A line from `a` through `b`, running on to the right edge of the chart.
    Ray,
    /// A line through `a` and `b`, running to both edges of the chart.
    ExtendedLine,
    /// An arrow from `a` to `b`.
    Arrow,
    /// Fibonacci retracement levels between `a` (the start of the move) and `b` (its end).
    FibRetracement,
    /// A horizontal line across the chart at the price of `a` (give no `b`; the time is
    /// ignored).
    HorizontalLine,
    /// A horizontal ray from `a` to the right edge (give no `b`).
    HorizontalRay,
    /// A vertical line at the time of `a` (give no `b`; the price is ignored but still needed).
    VerticalLine,
    /// A horizontal and a vertical line crossing at `a` (give no `b`).
    Crossline,
    /// A text label at `a` (give no `b`); needs `text`.
    Text,
    /// Trend-based Fibonacci extension: `points` are the start and end of the first move, then
    /// the retracement point the extension levels project from (3 points).
    FibExtension,
    /// Fibonacci channel (3 points): a trend line through the first two, and the third sets
    /// the channel's width.
    FibChannel,
    /// Parallel channel (3 points): a line through the first two and a parallel through the
    /// third.
    ParallelChannel,
    /// Flat top/bottom channel (3 points): a sloped line through the first two and a flat edge
    /// at the price of the third.
    FlatChannel,
    /// Disjoint channel (3 points).
    DisjointChannel,
    /// Andrews pitchfork (3 points: the pivot, then the next swing high and low).
    Pitchfork,
    /// Schiff pitchfork (3 points).
    SchiffPitchfork,
    /// Modified Schiff pitchfork (3 points).
    ModifiedSchiffPitchfork,
    /// Inside pitchfork (3 points).
    InsidePitchfork,
    /// Elliott impulse wave (6 points: the start 0, then the ends of waves 1 to 5). Writes its own
    /// wave labels.
    ElliottImpulse,
    /// Elliott correction wave (4 points: the start 0, then the ends of A, B and C).
    ElliottCorrection,
    /// Elliott triangle (6 points: the start 0, then the ends of A to E).
    ElliottTriangle,
    /// Elliott double combination (4 points: the start 0, then the ends of W, X and Y).
    ElliottDoubleCombo,
    /// Elliott triple combination (6 points: the start 0, then the ends of W, X, Y, X and Z).
    ElliottTripleCombo,
    /// An ellipse in the box between two opposite corners (`a`, `b`); `fill_color` and `text`
    /// apply.
    Ellipse,
    /// A circle: its centre (`a`) and a point on its edge (`b`).
    Circle,
    /// A triangle through 3 points.
    Triangle,
    /// An open line through 2 to 32 points, in order.
    Polyline,
    /// A path through 2 to 32 points, in order, with its own line ends.
    Path,
    /// A curve (3 points: its two ends, then the point the curve bends towards).
    Curve,
    /// A volume weighted average price line that starts at `a` (give no `b`).
    AnchoredVwap,
    /// A volume profile of the bars between two times (`a`, `b`; the prices are ignored but
    /// still needed).
    FixedRangeVolumeProfile,
    /// A volume profile from the time of `a` to the newest bar (give no `b`; the price is
    /// ignored but still needed).
    AnchoredVolumeProfile,
}

impl McpDrawingTool {
    pub const ALL: [Self; 34] = [
        Self::TrendLine,
        Self::Rectangle,
        Self::Ray,
        Self::ExtendedLine,
        Self::Arrow,
        Self::FibRetracement,
        Self::HorizontalLine,
        Self::HorizontalRay,
        Self::VerticalLine,
        Self::Crossline,
        Self::Text,
        Self::FibExtension,
        Self::FibChannel,
        Self::ParallelChannel,
        Self::FlatChannel,
        Self::DisjointChannel,
        Self::Pitchfork,
        Self::SchiffPitchfork,
        Self::ModifiedSchiffPitchfork,
        Self::InsidePitchfork,
        Self::ElliottImpulse,
        Self::ElliottCorrection,
        Self::ElliottTriangle,
        Self::ElliottDoubleCombo,
        Self::ElliottTripleCombo,
        Self::Ellipse,
        Self::Circle,
        Self::Triangle,
        Self::Polyline,
        Self::Path,
        Self::Curve,
        Self::AnchoredVwap,
        Self::FixedRangeVolumeProfile,
        Self::AnchoredVolumeProfile,
    ];

    /// The app's tool.
    pub fn tool(self) -> crate::model::Tool {
        use crate::model::Tool;
        match self {
            Self::TrendLine => Tool::TrendLine,
            Self::Rectangle => Tool::Rectangle,
            Self::Ray => Tool::Ray,
            Self::ExtendedLine => Tool::ExtendedLine,
            Self::Arrow => Tool::Arrow,
            Self::FibRetracement => Tool::FibRetracement,
            Self::HorizontalLine => Tool::HorizontalLine,
            Self::HorizontalRay => Tool::HorizontalRay,
            Self::VerticalLine => Tool::VerticalLine,
            Self::Crossline => Tool::Crossline,
            Self::Text => Tool::Text,
            Self::FibExtension => Tool::FibExtension,
            Self::FibChannel => Tool::FibChannel,
            Self::ParallelChannel => Tool::ParallelChannel,
            Self::FlatChannel => Tool::FlatChannel,
            Self::DisjointChannel => Tool::DisjointChannel,
            Self::Pitchfork => Tool::Pitchfork,
            Self::SchiffPitchfork => Tool::SchiffPitchfork,
            Self::ModifiedSchiffPitchfork => Tool::ModifiedSchiffPitchfork,
            Self::InsidePitchfork => Tool::InsidePitchfork,
            Self::ElliottImpulse => Tool::ElliottImpulse,
            Self::ElliottCorrection => Tool::ElliottCorrection,
            Self::ElliottTriangle => Tool::ElliottTriangle,
            Self::ElliottDoubleCombo => Tool::ElliottDoubleCombo,
            Self::ElliottTripleCombo => Tool::ElliottTripleCombo,
            Self::Ellipse => Tool::Ellipse,
            Self::Circle => Tool::Circle,
            Self::Triangle => Tool::Triangle,
            Self::Polyline => Tool::Polyline,
            Self::Path => Tool::Path,
            Self::Curve => Tool::Curve,
            Self::AnchoredVwap => Tool::AnchoredVwap,
            Self::FixedRangeVolumeProfile => Tool::FixedRangeVolumeProfile,
            Self::AnchoredVolumeProfile => Tool::AnchoredVolumeProfile,
        }
    }

    /// The tool this server can edit, if `tool` is one.
    pub fn of_tool(tool: crate::model::Tool) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|candidate| candidate.tool() == tool)
    }

    /// How many points place it: one for a level, a marker or a label, two for a line or a box,
    /// three for a channel, a pitchfork or a Fibonacci extension, and the app's own count for an
    /// Elliott wave. A polyline or a path takes any number from this one up to
    /// [`MAX_OPEN_POINTS`] ([`Self::accepts`]).
    pub fn points(self) -> usize {
        match self {
            Self::HorizontalLine
            | Self::HorizontalRay
            | Self::VerticalLine
            | Self::Crossline
            | Self::Text
            | Self::AnchoredVwap
            | Self::AnchoredVolumeProfile => 1,
            Self::TrendLine
            | Self::Rectangle
            | Self::Ray
            | Self::ExtendedLine
            | Self::Arrow
            | Self::FibRetracement
            | Self::Ellipse
            | Self::Circle
            | Self::Polyline
            | Self::Path
            | Self::FixedRangeVolumeProfile => 2,
            Self::Triangle
            | Self::Curve
            | Self::FibExtension
            | Self::FibChannel
            | Self::ParallelChannel
            | Self::FlatChannel
            | Self::DisjointChannel
            | Self::Pitchfork
            | Self::SchiffPitchfork
            | Self::ModifiedSchiffPitchfork
            | Self::InsidePitchfork => 3,
            Self::ElliottImpulse
            | Self::ElliottCorrection
            | Self::ElliottTriangle
            | Self::ElliottDoubleCombo
            | Self::ElliottTripleCombo => {
                WaveKind::of_tool(self.tool()).map_or(0, WaveKind::points)
            }
        }
    }

    /// Whether it runs through as many points as it is given (a polyline, a path).
    pub fn is_open(self) -> bool {
        matches!(self, Self::Polyline | Self::Path)
    }

    /// Whether `count` points place it.
    pub fn accepts(self, count: usize) -> bool {
        if self.is_open() {
            (self.points()..=MAX_OPEN_POINTS).contains(&count)
        } else {
            count == self.points()
        }
    }

    /// The count a client is told to give: "3", or "2 to 32".
    pub fn points_text(self) -> String {
        if self.is_open() {
            format!("{} to {MAX_OPEN_POINTS}", self.points())
        } else {
            self.points().to_string()
        }
    }

    /// Whether it is a volume profile, which has no line, colour or fill of its own to set.
    pub fn is_profile(self) -> bool {
        matches!(
            self,
            Self::FixedRangeVolumeProfile | Self::AnchoredVolumeProfile
        )
    }

    /// Whether it is an Elliott wave, whose labels a degree writes.
    pub fn is_wave(self) -> bool {
        WaveKind::of_tool(self.tool()).is_some()
    }

    /// Whether a line width and dash apply: a text label and a profile have no line to draw them
    /// on.
    pub fn takes_stroke(self) -> bool {
        self != Self::Text && !self.is_profile()
    }

    /// Whether a fill colour applies.
    pub fn takes_fill(self) -> bool {
        matches!(self, Self::Rectangle | Self::Ellipse | Self::Circle)
            || (self.points() > 2 && self.tool().spec().caps.has(Caps::FILL))
    }

    /// Whether a text colour applies: a label, a box's label or a wave's pivot labels.
    pub fn takes_text_color(self) -> bool {
        self.takes_text() || self.is_wave()
    }

    /// Whether text applies (a label inside a box, or the label itself).
    pub fn takes_text(self) -> bool {
        matches!(
            self,
            Self::Rectangle | Self::Text | Self::Ellipse | Self::Circle
        )
    }

    /// Whether the tool has its own left and right extension to set.
    pub fn takes_extension(self) -> bool {
        matches!(self, Self::TrendLine | Self::Rectangle)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::TrendLine => "trend lines",
            Self::Rectangle => "rectangles",
            Self::Ray => "rays",
            Self::ExtendedLine => "extended lines",
            Self::Arrow => "arrows",
            Self::FibRetracement => "Fibonacci retracements",
            Self::HorizontalLine => "horizontal lines",
            Self::HorizontalRay => "horizontal rays",
            Self::VerticalLine => "vertical lines",
            Self::Crossline => "crosslines",
            Self::Text => "text labels",
            Self::FibExtension => "Fibonacci extensions",
            Self::FibChannel => "Fibonacci channels",
            Self::ParallelChannel => "parallel channels",
            Self::FlatChannel => "flat channels",
            Self::DisjointChannel => "disjoint channels",
            Self::Pitchfork => "pitchforks",
            Self::SchiffPitchfork => "Schiff pitchforks",
            Self::ModifiedSchiffPitchfork => "modified Schiff pitchforks",
            Self::InsidePitchfork => "inside pitchforks",
            Self::ElliottImpulse => "Elliott impulses",
            Self::ElliottCorrection => "Elliott corrections",
            Self::ElliottTriangle => "Elliott triangles",
            Self::ElliottDoubleCombo => "Elliott double combinations",
            Self::ElliottTripleCombo => "Elliott triple combinations",
            Self::Ellipse => "ellipses",
            Self::Circle => "circles",
            Self::Triangle => "triangles",
            Self::Polyline => "polylines",
            Self::Path => "paths",
            Self::Curve => "curves",
            Self::AnchoredVwap => "anchored VWAPs",
            Self::FixedRangeVolumeProfile => "fixed range volume profiles",
            Self::AnchoredVolumeProfile => "anchored volume profiles",
        }
    }

    /// The patch is refused when it names something this tool does not take.
    pub fn check_patch(self, patch: &StylePatch) -> Result<(), McpError> {
        // A volume profile has no line: `color` sets its up and down bars, `width` the share of
        // the range its longest bar spans (percent), and `dash` styles its point of control and
        // value area lines.
        if patch.width.is_some() && !self.takes_stroke() && !self.is_profile() {
            return Err(invalid(format!("width does not apply to {}", self.name())));
        }
        if patch.dash.is_some() && !self.takes_stroke() && !self.is_profile() {
            return Err(invalid(format!("dash does not apply to {}", self.name())));
        }
        if patch.closed.is_some() && self != Self::Polyline {
            return Err(invalid(format!("closed does not apply to {}", self.name())));
        }
        if patch.fill_color.is_some() && !self.takes_fill() {
            return Err(invalid(format!(
                "fill_color does not apply to {}",
                self.name()
            )));
        }
        if patch.text.is_some() && !self.takes_text() {
            return Err(invalid(format!("text does not apply to {}", self.name())));
        }
        if patch.text_color.is_some() && !self.takes_text_color() {
            return Err(invalid(format!(
                "text_color does not apply to {}",
                self.name()
            )));
        }
        if patch.degree.is_some() && !self.is_wave() {
            return Err(invalid(format!("degree does not apply to {}", self.name())));
        }
        // A fixed range volume profile has only "extend right": its range goes on to the last bar.
        let right_only = self == Self::FixedRangeVolumeProfile && patch.extend_left.is_none();
        if (patch.extend_left.is_some() || patch.extend_right.is_some())
            && !self.takes_extension()
            && !right_only
        {
            return Err(invalid(format!(
                "extend_left and extend_right do not apply to {}",
                self.name()
            )));
        }
        Ok(())
    }
}

/// A moment: ISO-8601 UTC text as `degenview_get_candles` writes it, or epoch milliseconds.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TimeArg {
    Millis(i64),
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PriceField {
    Open,
    High,
    Low,
    Close,
}

// A line's dash, as a drawing argument takes it and a listed drawing gives it. Not a doc
// comment: it would add a description to the input schemas of the drawing tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum McpDash {
    Solid,
    Dashed,
    Dotted,
}

impl McpDash {
    fn line_dash(self) -> LineDash {
        match self {
            Self::Solid => LineDash::Solid,
            Self::Dashed => LineDash::Dashed,
            Self::Dotted => LineDash::Dotted,
        }
    }
}

/// One point of a drawing.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnchorArg {
    /// When: a `time` copied from `degenview_get_candles` (e.g. `2026-10-20T00:00:00Z`) or epoch
    /// milliseconds. Inside the loaded candles it snaps to the start of the bar it falls in;
    /// before or after them it is kept as given, so a line can run into the future.
    pub time: TimeArg,
    /// The price level, as a plain number above zero (in a script pane: the indicator's value,
    /// any number). Give this or `price_from`, not both.
    pub price: Option<f64>,
    /// Take the price from the bar at `time` instead: its `open`, `high`, `low` or `close`.
    /// Needs a time inside the loaded candles. Not allowed in a script pane.
    pub price_from: Option<PriceField>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PriceSpec {
    Value(f64),
    Field(PriceField),
}

/// A checked anchor, waiting for the candles to place it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnchorSpec {
    pub time_ms: i64,
    pub price: PriceSpec,
}

/// Style changes a client asked for; `None` leaves that part alone (or at the tool's default
/// when the drawing is new).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StylePatch {
    pub color: Option<Rgba>,
    pub width: Option<f32>,
    pub dash: Option<LineDash>,
    pub extend_left: Option<bool>,
    pub extend_right: Option<bool>,
    /// A fill colour; rectangles only. Without an alpha it is translucent.
    pub fill_color: Option<Rgba>,
    /// A label; rectangles only. An empty string clears it.
    pub text: Option<String>,
    /// The colour of a text label, a box's label or a wave's pivot labels. Without it they follow
    /// `color`.
    pub text_color: Option<Rgba>,
    /// The degree an Elliott wave writes its labels in.
    pub degree: Option<Degree>,
    /// A polyline: join the last point back to the first.
    pub closed: Option<bool>,
}

impl StylePatch {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A drawing to create.
#[derive(Debug, Clone, PartialEq)]
pub struct NewDrawing {
    pub tool: McpDrawingTool,
    pub a: AnchorSpec,
    /// Present exactly for the tools that take two or more points.
    pub b: Option<AnchorSpec>,
    /// The points after the second, for the tools that take more than two.
    pub more: Vec<AnchorSpec>,
    pub patch: StylePatch,
    /// The instance id of the script pane to draw in; `None` is the price chart.
    pub pane: Option<u64>,
}

/// A script pane a drawing can be placed in: the pane's reference and the script's name.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneTarget {
    pub pane: PaneRef,
    pub name: String,
}

impl PaneTarget {
    /// The name a client sees for a drawing's pane: the pane's script when it is still on the
    /// chart, else the key the drawing carries.
    pub fn name_of<'a>(panes: &'a [PaneTarget], pane: &'a PaneRef) -> &'a str {
        panes
            .iter()
            .find(|target| target.pane == *pane)
            .map_or(pane.script.as_str(), |target| target.name.as_str())
    }
}

impl NewDrawing {
    /// Every point, in placement order.
    pub fn points(&self) -> Vec<AnchorSpec> {
        std::iter::once(self.a)
            .chain(self.b)
            .chain(self.more.iter().copied())
            .collect()
    }
}

/// Changes to a drawing that exists.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawingEdit {
    pub drawing_id: u64,
    pub a: Option<AnchorSpec>,
    pub b: Option<AnchorSpec>,
    /// Every point of a multi-point drawing, in placement order: as many as it has now.
    pub points: Option<Vec<AnchorSpec>>,
    pub patch: StylePatch,
    pub hidden: Option<bool>,
}

/// A drawing to create, as sent.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewDrawingArg {
    pub tool: McpDrawingTool,
    /// First point: one end of a trend line, or one corner of a rectangle. For one- and
    /// two-point tools; tools with more points take `points` instead.
    pub a: Option<AnchorArg>,
    /// Second point: the other end, or the opposite corner. Required for two-point tools
    /// (trend_line, rectangle, ray, extended_line, arrow, fib_retracement), refused for
    /// one-point tools (horizontal_line, horizontal_ray, vertical_line, crossline, text).
    pub b: Option<AnchorArg>,
    /// All the points in placement order, for any tool (required for those with three or
    /// more: channels, pitchforks, fib_extension, Elliott waves). The exact count is checked:
    /// 1 for one-point tools (horizontal_line, horizontal_ray, vertical_line, crossline, text,
    /// anchored_vwap, anchored_volume_profile), 2 for two-point tools (also ellipse, circle,
    /// fixed_range_volume_profile), 3 for channels, pitchforks, fib_extension, fib_channel,
    /// triangle and curve, 2 to 32 for polyline and path, 6 for elliott_impulse,
    /// elliott_triangle and elliott_triple_combo, 4 for elliott_correction and
    /// elliott_double_combo. Give this or `a`/`b`, not both.
    #[schemars(length(max = 32))]
    pub points: Option<Vec<AnchorArg>>,
    /// Line colour as `#RRGGBB` or `#RRGGBBAA`. Default: the app's own for that tool. A volume
    /// profile: the colour of its up and down bars (an alpha is kept from the defaults unless
    /// given).
    #[schemars(length(max = 9))]
    pub color: Option<String>,
    /// Line width in pixels, 0.5 to 60. Not for `text`, which has no line. A volume profile: how
    /// wide its longest bar is, in percent of the range (5 to 60).
    #[schemars(range(min = 0.5, max = 60.0))]
    pub width: Option<f64>,
    /// Line dash. Not for `text`.
    pub dash: Option<McpDash>,
    /// Prolong to the left edge of the chart.
    pub extend_left: Option<bool>,
    /// Prolong to the right edge of the chart.
    pub extend_right: Option<bool>,
    /// Polylines only: join the last point back to the first (needs three or more points).
    pub closed: Option<bool>,
    /// Rectangles, ellipses, circles and the filled 3-point tools: the fill as `#RRGGBB`
    /// (translucent) or `#RRGGBBAA`.
    #[schemars(length(max = 9))]
    pub fill_color: Option<String>,
    /// Rectangles, ellipses and circles: a label inside the shape. Text: the label itself
    /// (required).
    #[schemars(length(max = 500))]
    pub text: Option<String>,
    /// Colour of a `text` drawing, a rectangle's label or an Elliott wave's pivot labels, as
    /// `#RRGGBB` or `#RRGGBBAA`. Without it they take `color`.
    #[schemars(length(max = 9))]
    pub text_color: Option<String>,
    /// Elliott waves only: the degree that writes the labels, one of grand_supercycle,
    /// supercycle, cycle, primary, intermediate (default), minor, minute, minuette,
    /// subminuette.
    #[schemars(length(max = 20))]
    pub degree: Option<String>,
    /// A script pane to draw in: an `instance_id` from the chart's `panes`. Without it the
    /// drawing goes on the price chart. In a pane, `price` is the indicator's value;
    /// `price_from` is not allowed.
    pub pane: Option<u64>,
}

/// A degree from its snake_case name.
pub fn parse_degree(name: &str) -> Result<Degree, McpError> {
    Degree::ALL
        .into_iter()
        .find(|degree| {
            let mut snake = String::new();
            for (index, c) in format!("{degree:?}").chars().enumerate() {
                if c.is_uppercase() && index > 0 {
                    snake.push('_');
                }
                snake.extend(c.to_lowercase());
            }
            snake == name
        })
        .ok_or_else(|| {
            invalid(format!(
                "degree must be one of grand_supercycle, supercycle, cycle, primary, intermediate, minor, minute, minuette, subminuette, not '{name}'"
            ))
        })
}

fn invalid(message: impl Into<String>) -> McpError {
    McpError::InvalidArgument(message.into())
}

/// The milliseconds in the digits after a decimal point (`5` is 500, `250Z` is 250, `1239` is
/// 123: finer than a millisecond is cut off, never rounded up into the next one). One to nine
/// digits and an optional `Z`; anything else, including no digits at all, is not a fraction.
fn fraction_millis(fraction: &str) -> Option<i64> {
    let digits = fraction.strip_suffix(['Z', 'z']).unwrap_or(fraction);
    if digits.is_empty() || digits.len() > 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut millis = 0;
    for position in 0..3 {
        let digit = digits
            .as_bytes()
            .get(position)
            .map_or(0, |b| i64::from(b - b'0'));
        millis = millis * 10 + digit;
    }
    Some(millis)
}

/// Epoch milliseconds from a client's time: an integer, digits as text, or ISO-8601 UTC with
/// optional fractional seconds (kept to the millisecond) and a `Z`. Offsets other than UTC are
/// refused.
pub fn parse_time(arg: &TimeArg) -> Result<i64, McpError> {
    let bad = |what: &str| {
        invalid(format!(
            "{what} is not a time; use e.g. 2026-10-20T00:00:00Z"
        ))
    };
    let ms = match arg {
        TimeArg::Millis(ms) => *ms,
        TimeArg::Text(text) => {
            let text = text.trim();
            if text.is_empty() || text.len() > 40 {
                return Err(bad("An empty or very long value"));
            }
            if text.chars().all(|c| c.is_ascii_digit()) {
                text.parse::<i64>().map_err(|_| bad(text))?
            } else {
                let (head, fraction) = match text.split_once('.') {
                    Some((head, fraction)) => (head, Some(fraction)),
                    None => (text, None),
                };
                let whole = parse_timestamp(head).ok_or_else(|| bad(text))?;
                let millis = match fraction {
                    None => 0,
                    Some(fraction) => fraction_millis(fraction).ok_or_else(|| bad(text))?,
                };
                whole.checked_add(millis).ok_or_else(|| bad(text))?
            }
        }
    };
    if !(1..=MAX_TIME_MS).contains(&ms) {
        return Err(invalid(format!("Time {ms} is outside the supported range")));
    }
    Ok(ms)
}

impl AnchorArg {
    /// Checks the time and the price choice; `name` ("a" or "b") only labels errors.
    #[cfg(test)]
    pub fn check(&self, name: &str) -> Result<AnchorSpec, McpError> {
        self.check_in(name, false)
    }

    /// [`Self::check`]; `any_value` lets a price be any finite number (a script pane's value, or
    /// an edit whose drawing is not known yet: the placement checks it again).
    pub fn check_in(&self, name: &str, any_value: bool) -> Result<AnchorSpec, McpError> {
        let time_ms = parse_time(&self.time).map_err(|e| match e {
            McpError::InvalidArgument(message) => invalid(format!("Point {name}: {message}")),
            other => other,
        })?;
        let price = match (self.price, self.price_from) {
            (Some(_), Some(_)) => {
                return Err(invalid(format!(
                    "Point {name}: give price or price_from, not both"
                )));
            }
            (None, None) => {
                return Err(invalid(format!(
                    "Point {name}: give price or price_from (open, high, low or close)"
                )));
            }
            (Some(price), None) => {
                if !price.is_finite() || (price <= 0.0 && !any_value) {
                    return Err(invalid(format!(
                        "Point {name}: price must be a number{}",
                        if any_value { "" } else { " above zero" }
                    )));
                }
                PriceSpec::Value(price)
            }
            (None, Some(field)) => PriceSpec::Field(field),
        };
        Ok(AnchorSpec { time_ms, price })
    }
}

impl StylePatch {
    /// Checks every style argument; the same rules for a new drawing and an edit.
    pub fn check(
        color: Option<&str>,
        width: Option<f64>,
        dash: Option<McpDash>,
        extend: (Option<bool>, Option<bool>),
        fill_color: Option<&str>,
        text: Option<&str>,
    ) -> Result<Self, McpError> {
        let colour = |name: &str, value: &str| {
            parse_color(value).ok_or_else(|| {
                invalid(format!(
                    "{name} must be #RRGGBB or #RRGGBBAA, not '{value}'"
                ))
            })
        };
        let width = match width {
            None => None,
            Some(width)
                if width.is_finite() && (0.5..=f64::from(MAX_STROKE_WIDTH)).contains(&width) =>
            {
                Some(width as f32)
            }
            Some(width) => {
                return Err(invalid(format!(
                    "width must be between 0.5 and {MAX_STROKE_WIDTH}, not {width}"
                )));
            }
        };
        let text = match text {
            None => None,
            Some(text) => {
                if text.chars().count() > MAX_TEXT_CHARS {
                    return Err(invalid(format!(
                        "text is limited to {MAX_TEXT_CHARS} characters"
                    )));
                }
                if text.chars().any(|c| c.is_control() && c != '\n') {
                    return Err(invalid("text must not contain control characters"));
                }
                Some(text.to_owned())
            }
        };
        Ok(Self {
            color: color
                .map(|value| colour("color", value))
                .transpose()?
                .map(|(rgba, _)| rgba),
            width,
            dash: dash.map(McpDash::line_dash),
            extend_left: extend.0,
            extend_right: extend.1,
            fill_color: fill_color
                .map(|value| colour("fill_color", value))
                .transpose()?
                .map(|(mut rgba, had_alpha)| {
                    if !had_alpha {
                        rgba[3] = DEFAULT_FILL_ALPHA;
                    }
                    rgba
                }),
            text,
            text_color: None,
            degree: None,
            closed: None,
        })
    }
}

impl StylePatch {
    /// Adds the text colour and the wave degree to a checked patch.
    pub fn with_extras(
        mut self,
        text_color: Option<&str>,
        degree: Option<&str>,
    ) -> Result<Self, McpError> {
        self.text_color = text_color
            .map(|value| {
                parse_color(value).map(|(rgba, _)| rgba).ok_or_else(|| {
                    invalid(format!(
                        "text_color must be #RRGGBB or #RRGGBBAA, not '{value}'"
                    ))
                })
            })
            .transpose()?;
        self.degree = degree.map(parse_degree).transpose()?;
        Ok(self)
    }
}

impl NewDrawingArg {
    pub fn check(&self) -> Result<NewDrawing, McpError> {
        let mut patch = StylePatch::check(
            self.color.as_deref(),
            self.width,
            self.dash,
            (self.extend_left, self.extend_right),
            self.fill_color.as_deref(),
            self.text.as_deref(),
        )?
        .with_extras(self.text_color.as_deref(), self.degree.as_deref())?;
        patch.closed = self.closed;
        self.tool.check_patch(&patch)?;
        if self.tool == McpDrawingTool::Text
            && patch
                .text
                .as_deref()
                .is_none_or(|text| text.trim().is_empty())
        {
            return Err(invalid("a text drawing needs text"));
        }
        let count = self.tool.points();
        let in_pane = self.pane.is_some();
        if in_pane
            && self
                .points
                .iter()
                .flatten()
                .chain(self.a.iter())
                .chain(self.b.iter())
                .any(|point| point.price_from.is_some())
        {
            return Err(invalid(
                "price_from reads the price bars; give price for a pane drawing",
            ));
        }
        if let Some(points) = &self.points {
            if self.a.is_some() || self.b.is_some() {
                return Err(invalid("give `points` or `a`/`b`, not both"));
            }
            if !self.tool.accepts(points.len()) {
                return Err(invalid(format!(
                    "{:?} takes {} point{} in `points`, not {}",
                    self.tool,
                    self.tool.points_text(),
                    if count == 1 { "" } else { "s" },
                    points.len()
                )));
            }
            let mut specs = Vec::with_capacity(points.len());
            for (index, point) in points.iter().enumerate() {
                specs.push(point.check_in(&format!("points[{index}]"), in_pane)?);
            }
            let mut specs = specs.into_iter();
            let a = specs.next().ok_or_else(|| invalid("`points` is empty"))?;
            let b = specs.next();
            return Ok(NewDrawing {
                tool: self.tool,
                a,
                b,
                more: specs.collect(),
                patch,
                pane: self.pane,
            });
        }
        if count > 2 {
            return Err(invalid(format!(
                "{:?} takes {count} points: give them in `points`",
                self.tool
            )));
        }
        let a = self
            .a
            .as_ref()
            .ok_or_else(|| invalid(format!("{:?} needs a first point `a`", self.tool)))?
            .check_in("a", in_pane)?;
        let b = match (count, &self.b) {
            (2, Some(b)) => Some(b.check_in("b", in_pane)?),
            (2, None) => {
                return Err(invalid(format!("{:?} needs a second point `b`", self.tool)));
            }
            (_, None) => None,
            (_, Some(_)) => {
                return Err(invalid(format!(
                    "{:?} takes one point: leave `b` out",
                    self.tool
                )));
            }
        };
        Ok(NewDrawing {
            tool: self.tool,
            a,
            b,
            more: Vec::new(),
            patch,
            pane: self.pane,
        })
    }
}

/// A drawing id from `degenview_list_drawings`.
pub fn parse_drawing_id(raw: &str) -> Result<u64, McpError> {
    raw.trim()
        .parse::<u64>()
        .ok()
        .filter(|id| *id != 0)
        .ok_or_else(|| invalid("drawing_id must be an id returned by degenview_list_drawings"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(time: TimeArg, price: Option<f64>, from: Option<PriceField>) -> AnchorArg {
        AnchorArg {
            time,
            price,
            price_from: from,
        }
    }

    fn text(value: &str) -> TimeArg {
        TimeArg::Text(value.to_owned())
    }

    #[test]
    fn times_are_read_from_iso_text_digits_or_milliseconds() {
        let day = 1_760_918_400_000;
        for arg in [
            text("2025-10-20T00:00:00Z"),
            text("2025-10-20T00:00:00.000Z"),
            text("2025-10-20T00:00:00.0Z"),
            text("2025-10-20 00:00:00"),
            text("2025-10-20"),
            text(" 1760918400000 "),
            TimeArg::Millis(day),
        ] {
            assert_eq!(parse_time(&arg).unwrap(), day, "{arg:?}");
        }
        assert_eq!(
            parse_time(&text("2025-10-20T01:30:00Z")).unwrap(),
            day + 5_400_000
        );
    }

    #[test]
    fn fractional_seconds_are_kept_to_the_millisecond_and_never_rounded_up() {
        let day = 1_760_918_400_000;
        for (written, extra) in [
            ("2025-10-20T00:00:00.999Z", 999),
            ("2025-10-20T00:00:00.5Z", 500),
            ("2025-10-20T00:00:00.25", 250),
            ("2025-10-20T00:00:00.007Z", 7),
            ("2025-10-20T00:00:00.1239Z", 123),
            ("2025-10-20T00:00:00.999999999Z", 999),
        ] {
            assert_eq!(
                parse_time(&text(written)).unwrap(),
                day + extra,
                "{written}"
            );
        }
    }

    #[test]
    fn bad_times_are_refused() {
        for arg in [
            text(""),
            text("tomorrow"),
            text("2025-13-01T00:00:00Z"),
            text("2025-02-30T00:00:00Z"),
            text("2025-10-20T00:00:00+02:00"),
            text("2025-10-20T00:00:00.5x"),
            text("2025-10-20T00:00:00."),
            text("2025-10-20T00:00:00.Z"),
            text("2025-10-20T00:00:00.5ZZ"),
            text("2025-10-20T00:00:00.1234567890Z"),
            text(&"9".repeat(41)),
            text("99999999999999999999"),
            TimeArg::Millis(0),
            TimeArg::Millis(-5),
            TimeArg::Millis(MAX_TIME_MS + 1),
        ] {
            assert!(
                matches!(parse_time(&arg), Err(McpError::InvalidArgument(_))),
                "{arg:?}"
            );
        }
    }

    #[test]
    fn an_anchor_needs_exactly_one_way_to_say_its_price() {
        let ok = |a: AnchorArg| a.check("a");
        let t = || text("2025-10-20T00:00:00Z");
        assert_eq!(
            ok(anchor(t(), Some(1.5), None)).unwrap().price,
            PriceSpec::Value(1.5)
        );
        assert_eq!(
            ok(anchor(t(), None, Some(PriceField::Low))).unwrap().price,
            PriceSpec::Field(PriceField::Low)
        );
        // Prices a DEX token really has.
        assert!(ok(anchor(t(), Some(0.000_000_278), None)).is_ok());
        for bad in [
            anchor(t(), Some(1.0), Some(PriceField::High)),
            anchor(t(), None, None),
            anchor(t(), Some(0.0), None),
            anchor(t(), Some(-3.0), None),
            anchor(t(), Some(f64::NAN), None),
            anchor(t(), Some(f64::INFINITY), None),
            anchor(text("nope"), Some(1.0), None),
        ] {
            let error = ok(bad.clone()).unwrap_err();
            assert!(
                matches!(&error, McpError::InvalidArgument(m) if m.contains("Point a")),
                "{bad:?}: {error:?}"
            );
        }
    }

    #[test]
    fn colours_widths_and_text_are_checked() {
        let check = |color, width, fill, text| {
            StylePatch::check(color, width, None, (None, None), fill, text)
        };
        let patch = check(Some("#FFC107"), Some(2.5), Some("#2962FF"), Some("Supply")).unwrap();
        assert_eq!(patch.color, Some([255, 193, 7, 255]));
        assert_eq!(patch.width, Some(2.5));
        // A fill without an alpha is translucent; one with an alpha is taken as given.
        assert_eq!(patch.fill_color, Some([41, 98, 255, DEFAULT_FILL_ALPHA]));
        assert_eq!(
            check(None, None, Some("2962FF80"), None)
                .unwrap()
                .fill_color,
            Some([41, 98, 255, 0x80])
        );
        assert!(check(None, None, None, Some("")).unwrap().text.is_some());
        assert!(check(None, None, None, None).unwrap().is_empty());
        for bad in [
            check(Some("red"), None, None, None),
            check(Some("#12345"), None, None, None),
            check(Some("#GGGGGG"), None, None, None),
            check(Some("#ÄÄÄ"), None, None, None),
            check(None, Some(0.0), None, None),
            check(None, Some(61.0), None, None),
            check(None, Some(f64::NAN), None, None),
            check(None, None, Some("#12"), None),
            check(None, None, None, Some("bell\u{7}")),
        ] {
            assert!(matches!(bad, Err(McpError::InvalidArgument(_))), "{bad:?}");
        }
        let long = "x".repeat(MAX_TEXT_CHARS + 1);
        assert!(check(None, None, None, Some(&long)).is_err());
        assert!(check(None, None, None, Some(&"x".repeat(MAX_TEXT_CHARS))).is_ok());
    }

    #[test]
    fn a_trend_line_has_no_fill_or_label() {
        let arg = |fill: Option<&str>, label: Option<&str>| NewDrawingArg {
            tool: McpDrawingTool::TrendLine,
            a: Some(anchor(TimeArg::Millis(1_000), Some(1.0), None)),
            b: Some(anchor(TimeArg::Millis(2_000), Some(2.0), None)),
            points: None,
            color: None,
            width: None,
            dash: None,
            extend_left: None,
            extend_right: Some(true),
            closed: None,
            fill_color: fill.map(str::to_owned),
            text: label.map(str::to_owned),
            text_color: None,
            degree: None,
            pane: None,
        };
        let line = arg(None, None).check().unwrap();
        assert_eq!(line.patch.extend_right, Some(true));
        assert!(arg(Some("#FFFFFF"), None).check().is_err());
        assert!(arg(None, Some("hi")).check().is_err());
    }

    fn arg(json: serde_json::Value) -> Result<NewDrawing, McpError> {
        serde_json::from_value::<NewDrawingArg>(json)
            .map_err(|error| invalid(error.to_string()))?
            .check()
    }

    fn pt(day: i64, price: f64) -> serde_json::Value {
        serde_json::json!({"time": 1_000_000 + day * 86_400_000, "price": price})
    }

    #[test]
    fn points_carry_the_right_count_for_every_tool() {
        use serde_json::json;
        let counts = [
            (McpDrawingTool::FibExtension, 3),
            (McpDrawingTool::FibChannel, 3),
            (McpDrawingTool::ParallelChannel, 3),
            (McpDrawingTool::FlatChannel, 3),
            (McpDrawingTool::DisjointChannel, 3),
            (McpDrawingTool::Pitchfork, 3),
            (McpDrawingTool::SchiffPitchfork, 3),
            (McpDrawingTool::ModifiedSchiffPitchfork, 3),
            (McpDrawingTool::InsidePitchfork, 3),
            (McpDrawingTool::ElliottImpulse, 6),
            (McpDrawingTool::ElliottCorrection, 4),
            (McpDrawingTool::ElliottTriangle, 6),
            (McpDrawingTool::ElliottDoubleCombo, 4),
            (McpDrawingTool::ElliottTripleCombo, 6),
        ];
        for (tool, count) in counts {
            assert_eq!(tool.points(), count, "{tool:?}");
            let make = |n: usize| {
                let points: Vec<_> = (0..n).map(|i| pt(i as i64, 100.0 + i as f64)).collect();
                arg(json!({"tool": snake(tool), "points": points}))
            };
            let ok = make(count).unwrap_or_else(|e| panic!("{tool:?}: {e:?}"));
            assert_eq!(ok.points().len(), count);
            for wrong in [count - 1, count + 1] {
                let error = make(wrong).unwrap_err();
                assert!(
                    matches!(&error, McpError::InvalidArgument(m) if m.contains(&count.to_string())),
                    "{tool:?} {wrong}: {error:?}"
                );
            }
            // A three-or-more point tool refuses a/b.
            let ab = arg(json!({"tool": snake(tool), "a": pt(0, 1.0), "b": pt(1, 2.0)}));
            assert!(ab.is_err(), "{tool:?}");
        }
    }

    fn snake(tool: McpDrawingTool) -> String {
        let mut out = String::new();
        for (index, c) in format!("{tool:?}").chars().enumerate() {
            if c.is_uppercase() && index > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        }
        out
    }

    #[test]
    fn a_b_still_works_and_points_may_not_be_mixed_with_it() {
        use serde_json::json;
        let old = arg(json!({"tool": "trend_line", "a": pt(0, 1.0), "b": pt(1, 2.0)})).unwrap();
        assert_eq!(old.points().len(), 2);
        assert!(old.more.is_empty());
        let new = arg(json!({"tool": "trend_line", "points": [pt(0, 1.0), pt(1, 2.0)]})).unwrap();
        assert_eq!(new.points(), old.points());
        let one = arg(json!({"tool": "text", "points": [pt(0, 1.0)], "text": "x"})).unwrap();
        assert_eq!(one.points().len(), 1);
        assert!(
            arg(json!({"tool": "trend_line", "a": pt(0, 1.0), "points": [pt(0, 1.0), pt(1, 2.0)]}))
                .is_err()
        );
        assert!(arg(json!({"tool": "elliott_impulse"})).is_err());
        assert!(arg(json!({"tool": "parallel_channel", "a": pt(0, 1.0)})).is_err());
    }

    #[test]
    fn degree_and_text_colour_apply_where_they_show() {
        use serde_json::json;
        let six: Vec<_> = (0..6).map(|i| pt(i, 100.0 + i as f64)).collect();
        let wave = arg(json!({
            "tool": "elliott_impulse", "points": six, "degree": "minor", "text_color": "#00FF00"
        }))
        .unwrap();
        assert_eq!(wave.patch.degree, Some(Degree::Minor));
        assert_eq!(wave.patch.text_color, Some([0, 255, 0, 255]));
        assert!(arg(json!({"tool": "elliott_impulse", "points": six, "degree": "huge"})).is_err());
        assert!(
            arg(json!({"tool": "trend_line", "a": pt(0, 1.0), "b": pt(1, 2.0), "degree": "minor"}))
                .is_err()
        );
        assert!(
            arg(json!({"tool": "trend_line", "a": pt(0, 1.0), "b": pt(1, 2.0), "text_color": "#00FF00"}))
                .is_err()
        );
        let label =
            arg(json!({"tool": "text", "a": pt(0, 1.0), "text": "x", "text_color": "#FF0000"}))
                .unwrap();
        assert_eq!(label.patch.text_color, Some([255, 0, 0, 255]));
        for name in ["grand_supercycle", "intermediate", "subminuette"] {
            assert!(parse_degree(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn drawing_ids_are_plain_nonzero_numbers() {
        assert_eq!(parse_drawing_id(" 12 ").unwrap(), 12);
        for bad in ["", "0", "-1", "1.5", "abc", "99999999999999999999999"] {
            assert!(parse_drawing_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_tool_takes_only_the_style_fields_that_show() {
        use crate::model::chart::kind::LineDash;
        let one = |patch: StylePatch| patch;
        for tool in McpDrawingTool::ALL {
            let fields = [
                (
                    "width",
                    one(StylePatch {
                        width: Some(2.0),
                        ..StylePatch::default()
                    }),
                    tool.takes_stroke() || tool.is_profile(),
                ),
                (
                    "dash",
                    one(StylePatch {
                        dash: Some(LineDash::Dashed),
                        ..StylePatch::default()
                    }),
                    tool.takes_stroke() || tool.is_profile(),
                ),
                (
                    "fill_color",
                    one(StylePatch {
                        fill_color: Some([1, 2, 3, 4]),
                        ..StylePatch::default()
                    }),
                    tool.takes_fill(),
                ),
                (
                    "text",
                    one(StylePatch {
                        text: Some("x".into()),
                        ..StylePatch::default()
                    }),
                    tool.takes_text(),
                ),
                (
                    "extend_left",
                    one(StylePatch {
                        extend_left: Some(true),
                        ..StylePatch::default()
                    }),
                    tool.takes_extension(),
                ),
                (
                    "extend_right",
                    one(StylePatch {
                        extend_right: Some(true),
                        ..StylePatch::default()
                    }),
                    tool.takes_extension() || tool == McpDrawingTool::FixedRangeVolumeProfile,
                ),
                (
                    "color",
                    one(StylePatch {
                        color: Some([1, 2, 3, 255]),
                        ..StylePatch::default()
                    }),
                    true,
                ),
                (
                    "closed",
                    one(StylePatch {
                        closed: Some(true),
                        ..StylePatch::default()
                    }),
                    tool == McpDrawingTool::Polyline,
                ),
            ];
            for (field, patch, applies) in fields {
                assert_eq!(
                    tool.check_patch(&patch).is_ok(),
                    applies,
                    "{field} on {}",
                    tool.name()
                );
            }
        }
        assert!(!McpDrawingTool::Text.takes_stroke());
        assert!(McpDrawingTool::Crossline.takes_stroke());
    }
}
