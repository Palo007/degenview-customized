//! What Copy puts on the clipboard and Paste accepts: a versioned, bounded envelope of drawings.
//!
//! The text is `degenview-clipboard/v1` on its own line, then JSON. Anything else on the system
//! clipboard (a price, a URL, a different version) is refused before a byte of it is trusted, and
//! every drawing inside is checked the way a saved chart's rows are, so a hostile or corrupt
//! payload cannot put a non-finite price, a rogue vertex count or a ruler on a chart.
//!
//! Pure: no egui, no clipboard access. The caller owns where the text comes from and goes.

use crate::model::drawings::pane::PaneRef;
use crate::model::drawings::{self, Anchor, Drawing, MAX_POINTS};
use serde::{Deserialize, Serialize};

const HEADER: &str = "degenview-clipboard/v1\n";
/// A clip of price-chart drawings only: what every build reads.
const VERSION_MAIN: u32 = 1;
/// A clip with a drawing in an indicator pane: older builds refuse it rather than paste an
/// indicator's values as prices.
const VERSION_PANES: u32 = 2;
const KIND: &str = "drawings";
/// The longest payload decoded: far above any hand-drawn selection, far below a memory problem.
pub const MAX_BYTES: usize = 256 * 1024;
/// The most drawings one payload may carry.
pub const MAX_DRAWINGS: usize = 500;

/// Why a payload was refused, in words a toast can show.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ClipError {
    /// Nothing DegenView wrote.
    #[error("The clipboard holds no DegenView drawings.")]
    NotDrawings,
    /// Larger than [`MAX_BYTES`].
    #[error("The copied drawings are too large to paste.")]
    TooLarge,
    /// A DegenView payload this version cannot read.
    #[error("These drawings come from a different version of DegenView.")]
    Unsupported,
    /// Readable but empty or holding a drawing that cannot be drawn.
    #[error("The copied drawings are damaged and were not pasted.")]
    Invalid,
    /// The target price cannot take the copy (log scale needs positive prices).
    #[error("The drawings do not fit at that price on this scale.")]
    OutOfRange,
}

#[derive(Deserialize, Serialize)]
struct Wire {
    version: u32,
    kind: String,
    /// The chart they were copied from, for the notice only; never used to route anything.
    #[serde(default)]
    symbol: String,
    #[serde(default, with = "drawings::lenient")]
    drawings: Vec<Drawing>,
}

/// What [`DrawingClip::placed`] made.
#[derive(Debug, PartialEq)]
pub struct Placed {
    pub drawings: Vec<Drawing>,
    /// Pane drawings left out because the target chart has no matching indicator.
    pub skipped: usize,
}

/// Drawings taken off a chart, ready to be written or pasted.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawingClip {
    pub symbol: String,
    drawings: Vec<Drawing>,
}

impl DrawingClip {
    /// The pasteable part of `drawings` (rulers are transient and unreadable rows are not ours to
    /// copy); `None` when nothing is left.
    pub fn copy<'a>(symbol: &str, drawings: impl IntoIterator<Item = &'a Drawing>) -> Option<Self> {
        let drawings: Vec<Drawing> = drawings
            .into_iter()
            .filter(|drawing| drawing.tool().is_some() && !drawing.is_ruler())
            .take(MAX_DRAWINGS)
            .cloned()
            .collect();
        (!drawings.is_empty()).then(|| Self {
            symbol: symbol.to_owned(),
            drawings,
        })
    }

    /// How many drawings it holds.
    pub fn count(&self) -> usize {
        self.drawings.len()
    }

    /// The text for the clipboard.
    pub fn encode(&self) -> String {
        let wire = Wire {
            version: if self.drawings.iter().any(|drawing| drawing.pane().is_some()) {
                VERSION_PANES
            } else {
                VERSION_MAIN
            },
            kind: KIND.to_owned(),
            symbol: self.symbol.clone(),
            drawings: self.drawings.clone(),
        };
        // A drawing is plain data; serializing it cannot fail.
        let json = serde_json::to_string(&wire).unwrap_or_default();
        format!("{HEADER}{json}")
    }

    /// Reads and validates clipboard text.
    pub fn decode(text: &str) -> Result<Self, ClipError> {
        if text.len() > MAX_BYTES {
            return Err(ClipError::TooLarge);
        }
        let body = text.strip_prefix(HEADER).ok_or(ClipError::NotDrawings)?;
        let wire: Wire = serde_json::from_str(body).map_err(|_| ClipError::Invalid)?;
        if !matches!(wire.version, VERSION_MAIN | VERSION_PANES) || wire.kind != KIND {
            return Err(ClipError::Unsupported);
        }
        let sound = !wire.drawings.is_empty()
            && wire.drawings.len() <= MAX_DRAWINGS
            && wire
                .drawings
                .iter()
                .all(|drawing| drawing.tool().is_some() && !drawing.is_ruler())
            && wire
                .drawings
                .iter()
                .map(|d| d.anchors().len())
                .sum::<usize>()
                <= MAX_POINTS * 2;
        if !sound {
            return Err(ClipError::Invalid);
        }
        Ok(Self {
            symbol: wire.symbol,
            drawings: wire.drawings,
        })
    }

    /// The point the copy is positioned by: the first anchor of the first drawing.
    pub fn origin(&self) -> Option<Anchor> {
        self.drawings
            .iter()
            .find_map(|drawing| drawing.anchors().first().copied())
    }

    /// New drawings with this copy's shapes, every anchor moved together so the first sits at
    /// `at`: the same time shift for all, and the same price shift (or, on a log scale, the same
    /// price ratio) for all, so the shapes keep their relationships. Ids count up from
    /// `first_id`; a pasted drawing is unlocked and shown.
    ///
    /// A drawing in an indicator pane goes to the pane `map` names (None: the target chart has no
    /// such indicator, the drawing is skipped). The value shift reaches only drawings that land on
    /// the surface under the pointer (`at_pane`; None is the price chart), measured from the first
    /// such drawing's first anchor; the log rule applies on the price chart only. Other drawings
    /// keep their values and move in time only.
    pub fn placed(
        &self,
        at: Anchor,
        at_pane: Option<&PaneRef>,
        log: bool,
        first_id: u64,
        map: impl Fn(&PaneRef) -> Option<PaneRef>,
    ) -> Result<Placed, ClipError> {
        let origin = self.origin().ok_or(ClipError::Invalid)?;
        let log = log && at_pane.is_none();
        let targets: Vec<(&Drawing, Option<PaneRef>)> = self
            .drawings
            .iter()
            .filter_map(|drawing| match drawing.pane() {
                None => Some((drawing, None)),
                Some(pane) => map(pane).map(|mapped| (drawing, Some(mapped))),
            })
            .collect();
        let skipped = self.drawings.len() - targets.len();
        let shift_time = at.time_ms.saturating_sub(origin.time_ms);
        let reference = targets
            .iter()
            .find(|(_, pane)| pane.as_ref() == at_pane)
            .and_then(|(drawing, _)| drawing.anchors().first().copied());
        if let Some(reference) = reference
            && (!at.price.is_finite() || (log && (at.price <= 0.0 || reference.price <= 0.0)))
        {
            return Err(ClipError::OutOfRange);
        }
        let (shift_price, ratio) = reference
            .map(|reference| (at.price - reference.price, at.price / reference.price))
            .unwrap_or((0.0, 1.0));
        let mut drawings = Vec::with_capacity(targets.len());
        for (drawing, pane) in targets {
            let shifted = pane.as_ref() == at_pane;
            let mut copy = drawing.clone().with_id(first_id + drawings.len() as u64);
            copy.set_pane(pane);
            for anchor in copy.anchors_mut() {
                anchor.time_ms = anchor.time_ms.saturating_add(shift_time);
                if shifted {
                    anchor.price = if log {
                        anchor.price * ratio
                    } else {
                        anchor.price + shift_price
                    };
                }
                if !anchor.price.is_finite() || (log && anchor.price <= 0.0) {
                    return Err(ClipError::OutOfRange);
                }
            }
            copy.set_locked(false);
            copy.set_hidden(false);
            drawings.push(copy);
        }
        Ok(Placed { drawings, skipped })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::drawings::style::Visibility;

    fn anchor(time_ms: i64, price: f64) -> Anchor {
        Anchor { time_ms, price }
    }

    fn line(id: u64, a: Anchor, b: Anchor) -> Drawing {
        let mut line = Drawing::build(
            crate::model::Tool::TrendLine,
            id,
            &[a, b],
            crate::model::Tool::TrendLine.default_style(),
        )
        .expect("a trend line");
        line.set_locked(true);
        line.set_hidden(true);
        line.set_visibility(Visibility::default());
        line
    }

    fn clip() -> DrawingClip {
        DrawingClip::copy(
            "BTCUSDT",
            &[
                line(7, anchor(1_000, 100.0), anchor(2_000, 110.0)),
                line(9, anchor(1_500, 90.0), anchor(2_500, 95.0)),
            ],
        )
        .unwrap()
    }

    #[test]
    fn a_copy_round_trips_through_text() {
        let original = clip();
        let text = original.encode();
        assert!(text.starts_with("degenview-clipboard/v1\n"));
        assert_eq!(DrawingClip::decode(&text), Ok(original));
    }

    #[test]
    fn rulers_and_nothing_are_not_copied() {
        let ruler = Drawing::Ruler {
            id: 1,
            a: anchor(0, 1.0),
            b: anchor(1, 2.0),
            pane: None,
        };
        assert!(DrawingClip::copy("X", &[ruler]).is_none());
        assert!(DrawingClip::copy("X", &[]).is_none());
    }

    #[test]
    fn foreign_text_is_refused_untouched() {
        assert_eq!(
            DrawingClip::decode("118150.99"),
            Err(ClipError::NotDrawings)
        );
        assert_eq!(DrawingClip::decode(""), Err(ClipError::NotDrawings));
        assert_eq!(
            DrawingClip::decode("{\"version\":1}"),
            Err(ClipError::NotDrawings)
        );
    }

    #[test]
    fn damaged_and_unsupported_payloads_are_refused() {
        let header = "degenview-clipboard/v1\n";
        assert_eq!(
            DrawingClip::decode(&format!("{header}not json")),
            Err(ClipError::Invalid)
        );
        assert_eq!(
            DrawingClip::decode(&format!(
                "{header}{{\"version\":3,\"kind\":\"drawings\",\"drawings\":[]}}"
            )),
            Err(ClipError::Unsupported)
        );
        assert_eq!(
            DrawingClip::decode(&format!(
                "{header}{{\"version\":1,\"kind\":\"alerts\",\"drawings\":[]}}"
            )),
            Err(ClipError::Unsupported)
        );
        // Empty, and a row this version cannot draw, are both invalid.
        assert_eq!(
            DrawingClip::decode(&format!(
                "{header}{{\"version\":1,\"kind\":\"drawings\",\"drawings\":[]}}"
            )),
            Err(ClipError::Invalid)
        );
        assert_eq!(
            DrawingClip::decode(&format!(
                "{header}{{\"version\":1,\"kind\":\"drawings\",\"drawings\":[{{\"Spiral\":{{\"id\":1}}}}]}}"
            )),
            Err(ClipError::Invalid)
        );
    }

    #[test]
    fn a_ruler_smuggled_into_a_payload_is_refused() {
        let text = format!(
            "{HEADER}{{\"version\":1,\"kind\":\"drawings\",\"drawings\":[{{\"Ruler\":{{\"id\":1,\"a\":{{\"time_ms\":0,\"price\":1.0}},\"b\":{{\"time_ms\":1,\"price\":2.0}}}}}}]}}"
        );
        assert_eq!(DrawingClip::decode(&text), Err(ClipError::Invalid));
    }

    #[test]
    fn oversized_text_is_refused_before_parsing() {
        let text = format!("{HEADER}{}", " ".repeat(MAX_BYTES));
        assert_eq!(DrawingClip::decode(&text), Err(ClipError::TooLarge));
    }

    #[test]
    fn too_many_drawings_are_refused() {
        // Small ones, so it is their number that is refused and not their size.
        let many: Vec<Drawing> = (0..=MAX_DRAWINGS as u64)
            .map(|id| {
                Drawing::build(
                    crate::model::Tool::Ruler,
                    id,
                    &[anchor(0, 1.0), anchor(1, 2.0)],
                    Default::default(),
                )
                .expect("a ruler")
            })
            .collect();
        let wire = Wire {
            version: VERSION_MAIN,
            kind: KIND.to_owned(),
            symbol: String::new(),
            drawings: many,
        };
        let text = format!("{HEADER}{}", serde_json::to_string(&wire).unwrap());
        assert_eq!(DrawingClip::decode(&text), Err(ClipError::Invalid));
    }

    fn rsi() -> PaneRef {
        PaneRef::new(4, "rsi")
    }

    fn pane_clip() -> DrawingClip {
        let main = line(1, anchor(1_000, 100.0), anchor(2_000, 110.0));
        let pane = line(2, anchor(1_000, 60.0), anchor(2_000, 70.0)).in_pane(Some(rsi()));
        DrawingClip::copy("BTCUSDT", [&main, &pane]).expect("a clip")
    }

    #[test]
    fn a_main_only_clip_is_version_one_and_a_pane_clip_version_two() {
        let main = line(1, anchor(0, 1.0), anchor(1, 2.0));
        let plain = DrawingClip::copy("X", [&main]).unwrap().encode();
        assert!(plain.contains("\"version\":1,"));
        assert!(!plain.contains("pane"));
        let text = pane_clip().encode();
        assert!(text.contains("\"version\":2,"));
        assert_eq!(DrawingClip::decode(&text), Ok(pane_clip()));
        let three = text.replacen("\"version\":2", "\"version\":3", 1);
        assert_eq!(DrawingClip::decode(&three), Err(ClipError::Unsupported));
    }

    #[test]
    fn a_pane_drawing_lands_in_its_pane_at_the_pointer_value() {
        let clip = DrawingClip::copy(
            "X",
            [&line(2, anchor(1_000, 60.0), anchor(2_000, 70.0)).in_pane(Some(rsi()))],
        )
        .unwrap();
        let target = PaneRef::new(9, "rsi");
        let placed = clip
            .placed(anchor(5_000, 30.0), Some(&target), false, 1, |_| {
                Some(target.clone())
            })
            .unwrap();
        assert_eq!(placed.skipped, 0);
        assert_eq!(placed.drawings[0].pane(), Some(&target));
        assert_eq!(placed.drawings[0].anchors()[0], anchor(5_000, 30.0));
        assert_eq!(placed.drawings[0].anchors()[1], anchor(6_000, 40.0));
    }

    #[test]
    fn a_pane_drawing_without_its_indicator_is_skipped() {
        let placed = pane_clip()
            .placed(anchor(1_000, 100.0), None, false, 7, |_| None)
            .unwrap();
        assert_eq!(placed.skipped, 1);
        assert_eq!(placed.drawings.len(), 1);
        assert_eq!(placed.drawings[0].id(), 7);
    }

    #[test]
    fn over_the_price_chart_only_price_chart_drawings_take_the_value_shift() {
        let target = PaneRef::new(9, "rsi");
        let placed = pane_clip()
            .placed(anchor(11_000, 200.0), None, false, 1, |_| {
                Some(target.clone())
            })
            .unwrap();
        // Shifted in time (10 000) for both; in value for the price drawing only.
        assert_eq!(placed.drawings[0].anchors()[0], anchor(11_000, 200.0));
        assert_eq!(placed.drawings[1].anchors()[0], anchor(11_000, 60.0));
        assert_eq!(placed.drawings[1].pane(), Some(&target));
    }

    #[test]
    fn paste_moves_every_anchor_together_and_assigns_new_ids() {
        let placed = clip()
            .placed(anchor(10_000, 200.0), None, false, 40, |_| None)
            .unwrap()
            .drawings;
        assert_eq!(placed.len(), 2);
        assert_eq!(placed[0].id(), 40);
        assert_eq!(placed[1].id(), 41);
        // The first anchor lands on the target; the second keeps its offset from it.
        assert_eq!(placed[0].anchors()[0], anchor(10_000, 200.0));
        assert_eq!(placed[0].anchors()[1], anchor(11_000, 210.0));
        assert_eq!(placed[1].anchors()[0], anchor(10_500, 190.0));
        assert_eq!(placed[1].anchors()[1], anchor(11_500, 195.0));
        assert!(placed.iter().all(|d| !d.locked() && !d.hidden()));
    }

    #[test]
    fn paste_keeps_ratios_on_a_log_scale() {
        let placed = clip()
            .placed(anchor(1_000, 200.0), None, true, 1, |_| None)
            .unwrap()
            .drawings;
        let [first, second] = [placed[0].anchors(), placed[1].anchors()];
        assert!((first[1].price - 220.0).abs() < 1e-9);
        assert!((second[0].price - 180.0).abs() < 1e-9);
    }

    #[test]
    fn paste_refuses_a_price_the_scale_cannot_hold() {
        assert_eq!(
            clip().placed(anchor(0, f64::NAN), None, false, 1, |_| None),
            Err(ClipError::OutOfRange)
        );
        assert_eq!(
            clip().placed(anchor(0, 0.0), None, true, 1, |_| None),
            Err(ClipError::OutOfRange)
        );
        // A linear shift that would push an anchor negative is fine on a linear scale.
        assert!(
            clip()
                .placed(anchor(0, 50.0), None, false, 1, |_| None)
                .is_ok()
        );
    }

    #[test]
    fn the_source_drawings_are_untouched() {
        let original = clip();
        let before = original.clone();
        let _ = original.placed(anchor(5, 5.0), None, false, 1, |_| None);
        assert_eq!(original, before);
    }
}
