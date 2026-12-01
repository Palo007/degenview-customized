//! The surfaces of the script panes: where the drawing layer's pane drawings lie and what a
//! magnet snaps to there.
//!
//! Two phases, so the layer holds no borrow of the card. [`ChartCard::pane_surface_data`] runs
//! first, with `&mut self` (it keeps the pane bars between frames), and returns owned data;
//! [`surfaces`] then borrows only that data and the frame's main projection.

use super::frame::FrameLayout;
use super::scripts::pane_plot;
use super::view::View;
use super::{ChartCard, PREVIEW_INSTANCE};
use crate::model::PriceFormat;
use crate::model::drawings::pane::PaneRef;
use crate::pine::compiler::program::VisualOutput;
use crate::ui::chart::card::price_scale::PriceScale;
use crate::ui::drawing::layer::{Projection, Surface, Surfaces};
use crate::ui::drawing::render::TimeIndex;
use crate::ui::pine::geometry::pane_primary_ohlc;
use degenview_market_core::Kline;
use eframe::egui::Rect;
use std::collections::HashMap;
use std::sync::Arc;

/// What decides a script's pane bars: the output's address, the bars' count and the newest one's
/// open time. The output is replaced (a new `Arc`) whenever the script runs again.
pub(super) type PaneBarsKey = (usize, usize, i64);

/// The pane bars of every script drawn in a pane, by instance id.
pub(super) type PaneBarsCache = HashMap<u64, (PaneBarsKey, Arc<[Kline]>)>;

/// One pane's surface as owned data.
pub(in crate::ui) struct PaneSurfaceData {
    pub pane: PaneRef,
    pub scale: PriceScale,
    /// One bar per chart bar, every price the pane's value there: what the drawings read.
    pub bars: Arc<[Kline]>,
    /// Where the pane's plots are drawn.
    pub plot: Rect,
    /// The pane's rectangle, whose right edge carries its axis.
    pub axis: Rect,
    pub output: Arc<VisualOutput>,
}

/// The chart's bars with the pane's values for prices. None when the pane has no finite value.
pub(super) fn pane_bars(output: &VisualOutput, bars: &[Kline]) -> Option<Arc<[Kline]>> {
    let series = pane_primary_ohlc(output, bars.len())?;
    Some(
        bars.iter()
            .zip(series)
            .map(|(bar, [open, high, low, close])| Kline {
                open_time: bar.open_time,
                close_time: bar.close_time,
                open,
                high,
                low,
                close,
                volume: bar.volume,
            })
            .collect(),
    )
}

impl ChartCard {
    /// The surfaces of the panes this frame draws, keeping their bars between frames.
    pub(super) fn pane_surface_data(
        &mut self,
        layout: &FrameLayout,
        bars: &[Kline],
        view: &View,
    ) -> Vec<PaneSurfaceData> {
        let mut cache = std::mem::take(&mut self.pane_bars);
        let data = self.pane_surface_data_with(layout, bars, view, &mut cache);
        self.pane_bars = cache;
        data
    }

    /// [`Self::pane_surface_data`] over a cache of the caller's: a snapshot, which only reads
    /// the card, keeps its own.
    pub(super) fn pane_surface_data_with(
        &self,
        layout: &FrameLayout,
        bars: &[Kline],
        view: &View,
        cache: &mut PaneBarsCache,
    ) -> Vec<PaneSurfaceData> {
        let mut drawn = Vec::new();
        let mut out = Vec::new();
        let slots = layout
            .pane_outputs
            .iter()
            .zip(&layout.pane_rects[layout.script_start..])
            .zip(&layout.pane_specs[layout.script_start..]);
        for (((id, output), rect), spec) in slots {
            let Some(instance) = self.instances.iter().find(|instance| instance.id == *id) else {
                continue;
            };
            let plot = pane_plot(layout.plot, *rect);
            if spec.collapsed || *id == PREVIEW_INSTANCE || plot.height() <= 1.0 {
                continue;
            }
            let key = (
                Arc::as_ptr(output) as usize,
                bars.len(),
                bars.last().map_or(0, |bar| bar.open_time),
            );
            let pane_bars = match cache.get(id) {
                Some((cached, pane_bars)) if *cached == key => Some(Arc::clone(pane_bars)),
                _ => {
                    let built = pane_bars(output, bars);
                    match &built {
                        Some(built) => {
                            cache.insert(*id, (key, Arc::clone(built)));
                        }
                        None => {
                            cache.remove(id);
                        }
                    }
                    built
                }
            };
            let Some(pane_bars) = pane_bars else {
                continue;
            };
            drawn.push(*id);
            let (low, high) = self
                .pane_view(*id, bars.len() - view.end)
                .range(output, view.end - view.start);
            out.push(PaneSurfaceData {
                pane: instance.pane_ref(),
                scale: PriceScale::linear(low, high, plot.top(), plot.height()),
                bars: pane_bars,
                plot,
                axis: *rect,
                output: Arc::clone(output),
            });
        }
        cache.retain(|id, _| drawn.contains(id));
        out
    }
}

/// The frame's surfaces: the main one when its plot is shown, then one per pane in `data`.
pub(in crate::ui) fn surfaces<'a>(
    main: Projection<'a>,
    main_visible: bool,
    main_axis: Rect,
    data: &'a [PaneSurfaceData],
) -> Surfaces<'a> {
    let mut list: Vec<Surface<'a>> = data
        .iter()
        .map(|pane| Surface {
            pane: Some(pane.pane.clone()),
            proj: Projection {
                plot: pane.plot,
                header_bottom: main.header_bottom,
                pixels_per_point: main.pixels_per_point,
                format: PriceFormat::AUTO,
                scale: pane.scale.clone(),
                values: Some(&*pane.output),
                times: TimeIndex::new(&pane.bars, None),
                // A script pane has no market candles: nothing in it is judged against the price.
                market: &[],
                start: main.start,
                slot_width: main.slot_width,
                lead: main.lead,
                widths: main.widths.clone(),
                measure: main.measure.clone(),
            },
            axis: pane.axis,
        })
        .collect();
    if main_visible {
        list.insert(
            0,
            Surface {
                pane: None,
                proj: main,
                axis: main_axis,
            },
        );
    }
    Surfaces::new(list)
}
