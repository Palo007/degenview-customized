pub mod catalog;

use crate::i18n::{tr, tr_c};
use crate::model::chart::kind::{LineDash, Rgba};
use crate::model::drawings::style::Visibility;
use degenview_market_core::{Kline, Timeframe};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const RSI_PERIOD: usize = 14;
pub const RSI_OVERBOUGHT: f64 = 70.0;
pub const RSI_OVERSOLD: f64 = 30.0;
pub const BOLLINGER_PERIOD: usize = 20;
pub const BOLLINGER_MULTIPLIER: f64 = 2.0;
pub const SUPERTREND_PERIOD: usize = 10;
pub const SUPERTREND_MULTIPLIER: f64 = 3.0;
pub const EMA_DEFAULT_PERIOD: usize = 20;
pub const EMA_PERIODS: [usize; 5] = [9, 20, 50, 100, 200];

/// Default length of the Volume moving average.
pub const VOLUME_MA_DEFAULT_LENGTH: usize = 20;
/// The Volume moving average's default colour: a warm amber (a data colour, not the UI accent).
pub const VOLUME_MA_COLOR: Rgba = [255, 191, 0, 255];

/// The Volume indicator's settings, as TradingView offers them: bar colours, "colour based on
/// previous close", an optional moving average of volume, and the timeframes it shows on.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct VolumeSettings {
    /// Length of the moving average (a simple one).
    pub ma_length: usize,
    /// Up when the close is at or above the previous close, instead of close >= open.
    pub color_by_previous_close: bool,
    pub show_bars: bool,
    /// Bar colour of a growing (up) bar; `None` is the chart's bullish colour, drawn translucent.
    pub growing: Option<Rgba>,
    /// Bar colour of a falling (down) bar; `None` is the chart's bearish colour, drawn translucent.
    pub falling: Option<Rgba>,
    pub show_ma: bool,
    pub ma_color: Rgba,
    /// Line width in points.
    pub ma_width: u8,
    pub ma_dash: LineDash,
    /// Show the moving average's value in the status line, after the volume.
    pub values_in_status_line: bool,
    pub visibility: Visibility,
}

impl Default for VolumeSettings {
    fn default() -> Self {
        Self {
            ma_length: VOLUME_MA_DEFAULT_LENGTH,
            color_by_previous_close: false,
            show_bars: true,
            growing: None,
            falling: None,
            show_ma: false,
            ma_color: VOLUME_MA_COLOR,
            ma_width: 1,
            ma_dash: LineDash::Solid,
            values_in_status_line: true,
            visibility: Visibility::ALL,
        }
    }
}

impl VolumeSettings {
    /// Whether Volume draws on a chart of `timeframe` (any, when it is not known).
    pub fn shows_on(&self, timeframe: Option<Timeframe>) -> bool {
        timeframe.is_none_or(|timeframe| self.visibility.shows(timeframe))
    }

    /// Whether the bar at `index` counts as growing: its close is at or above the previous
    /// bar's close (when asked for that and a previous bar exists), else close >= open.
    pub fn is_growing(&self, candles: &[Kline], index: usize) -> bool {
        let candle = &candles[index];
        match index.checked_sub(1) {
            Some(before) if self.color_by_previous_close => candle.close >= candles[before].close,
            _ => candle.is_up(),
        }
    }
}

/// Simple moving average of volume, `None` until `length` bars are in.
pub fn volume_sma(candles: &[Kline], length: usize) -> Vec<Option<f64>> {
    let mut values = vec![None; candles.len()];
    if length == 0 {
        return values;
    }
    let mut sum = 0.0;
    for (index, candle) in candles.iter().enumerate() {
        sum += candle.volume;
        if index >= length {
            sum -= candles[index - length].volume;
        }
        if index + 1 >= length {
            values[index] = Some(sum / length as f64);
        }
    }
    values
}

/// Which built-in indicators a chart draws.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct IndicatorConfig {
    pub show_volume: bool,
    pub show_rsi: bool,
    pub show_ema: bool,
    pub ema_period: usize,
    pub show_bollinger: bool,
    pub show_trend_flips: bool,
    #[serde(default)]
    pub hide_volume: bool,
    #[serde(default)]
    pub hide_rsi: bool,
    #[serde(default)]
    pub hide_ema: bool,
    #[serde(default)]
    pub hide_bollinger: bool,
    #[serde(default)]
    pub hide_trend_flips: bool,
    #[serde(default)]
    pub volume: VolumeSettings,
}

impl Default for IndicatorConfig {
    fn default() -> Self {
        Self {
            show_volume: false,
            show_rsi: false,
            show_ema: false,
            ema_period: EMA_DEFAULT_PERIOD,
            show_bollinger: false,
            show_trend_flips: false,
            hide_volume: false,
            hide_rsi: false,
            hide_ema: false,
            hide_bollinger: false,
            hide_trend_flips: false,
            volume: VolumeSettings::default(),
        }
    }
}

impl IndicatorConfig {
    /// The flags shown in the settings sheet mean "applied". Rendering additionally
    /// respects the header eye controls, while the chips remain available to restore them.
    pub fn drawn(self) -> Self {
        Self {
            show_volume: self.show_volume && !self.hide_volume,
            show_rsi: self.show_rsi && !self.hide_rsi,
            show_ema: self.show_ema && !self.hide_ema,
            show_bollinger: self.show_bollinger && !self.hide_bollinger,
            show_trend_flips: self.show_trend_flips && !self.hide_trend_flips,
            ..self
        }
    }

    /// [`Self::drawn`] on a chart of `timeframe`: Volume also respects its own timeframe visibility.
    pub fn drawn_on(self, timeframe: Option<Timeframe>) -> Self {
        let mut drawn = self.drawn();
        drawn.show_volume &= drawn.volume.shows_on(timeframe);
        drawn
    }
}

/// One indicator on a chart: a built-in, or a script instance by its id on the chart.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum IndicatorKey {
    BuiltIn(BuiltIn),
    Script(u64),
}

/// One of the chart's built-in indicators. The single list the chart UI and the MCP server
/// both draw from: each can be applied once per chart, and only EMA takes a parameter.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BuiltIn {
    Volume,
    Rsi,
    Ema,
    Bollinger,
    TrendFlips,
}

impl BuiltIn {
    pub const ALL: [Self; 5] = [
        Self::Volume,
        Self::Rsi,
        Self::Ema,
        Self::Bollinger,
        Self::TrendFlips,
    ];

    /// The stable identifier (`volume`, `rsi`, `ema`, `bollinger`, `trend_flips`).
    pub fn id(self) -> &'static str {
        match self {
            Self::Volume => "volume",
            Self::Rsi => "rsi",
            Self::Ema => "ema",
            Self::Bollinger => "bollinger",
            Self::TrendFlips => "trend_flips",
        }
    }

    /// The name in English, in every language: MCP clients are told it. A screen shows
    /// [`Self::display_title`].
    pub fn menu_title(self) -> &'static str {
        match self {
            Self::Volume => "Volume",
            Self::Rsi => "RSI",
            Self::Ema => "EMA",
            Self::Bollinger => "Bollinger Bands",
            Self::TrendFlips => "Trend Flips",
        }
    }

    /// [`Self::menu_title`] in the language in use, for a screen.
    pub fn display_title(self) -> &'static str {
        match self {
            Self::Volume => tr!("Volume"),
            Self::Rsi => "RSI",
            Self::Ema => "EMA",
            Self::Bollinger => tr!("Bollinger Bands"),
            Self::TrendFlips => tr!("Trend Flips"),
        }
    }

    /// Whether it draws on the price pane (`true`) or in a pane of its own.
    pub fn is_overlay(self) -> bool {
        match self {
            Self::Volume | Self::Rsi => false,
            Self::Ema | Self::Bollinger | Self::TrendFlips => true,
        }
    }

    /// Volume has nothing to draw on a line chart (prediction markets, CoinMarketCap).
    pub fn supports_line_charts(self) -> bool {
        self != Self::Volume
    }

    pub fn chip_title(self, config: &IndicatorConfig) -> String {
        match self {
            Self::Volume => tr_c!("indicator chip", "Vol").into(),
            Self::Rsi => format!("RSI {RSI_PERIOD}"),
            Self::Ema => format!("EMA {}", config.ema_period),
            Self::Bollinger => "BB".into(),
            Self::TrendFlips => tr!("Trend Flips").into(),
        }
    }

    /// What a legend row calls the indicator.
    pub fn legend_title(self) -> &'static str {
        match self {
            Self::Volume => tr_c!("indicator chip", "Vol"),
            Self::Rsi => "RSI",
            Self::Ema => "EMA",
            Self::Bollinger => tr!("Bollinger Bands"),
            Self::TrendFlips => tr!("Trend Flips"),
        }
    }

    /// What it is computed with, as a legend row writes it after the name.
    pub fn legend_inputs(self, config: &IndicatorConfig) -> String {
        match self {
            Self::Volume => String::new(),
            Self::Rsi => format!("{RSI_PERIOD} close"),
            Self::Ema => format!("{} close", config.ema_period),
            Self::Bollinger => format!("{BOLLINGER_PERIOD} {BOLLINGER_MULTIPLIER}"),
            Self::TrendFlips => format!("{SUPERTREND_PERIOD} {SUPERTREND_MULTIPLIER}"),
        }
    }

    pub fn applied(self, config: &IndicatorConfig) -> bool {
        match self {
            Self::Volume => config.show_volume,
            Self::Rsi => config.show_rsi,
            Self::Ema => config.show_ema,
            Self::Bollinger => config.show_bollinger,
            Self::TrendFlips => config.show_trend_flips,
        }
    }

    pub fn hidden(self, config: &IndicatorConfig) -> bool {
        match self {
            Self::Volume => config.hide_volume,
            Self::Rsi => config.hide_rsi,
            Self::Ema => config.hide_ema,
            Self::Bollinger => config.hide_bollinger,
            Self::TrendFlips => config.hide_trend_flips,
        }
    }

    pub fn set_applied(self, config: &mut IndicatorConfig, applied: bool) {
        match self {
            Self::Volume => config.show_volume = applied,
            Self::Rsi => config.show_rsi = applied,
            Self::Ema => config.show_ema = applied,
            Self::Bollinger => config.show_bollinger = applied,
            Self::TrendFlips => config.show_trend_flips = applied,
        }
        if applied {
            self.set_hidden(config, false);
        }
    }

    fn set_hidden(self, config: &mut IndicatorConfig, hidden: bool) {
        match self {
            Self::Volume => config.hide_volume = hidden,
            Self::Rsi => config.hide_rsi = hidden,
            Self::Ema => config.hide_ema = hidden,
            Self::Bollinger => config.hide_bollinger = hidden,
            Self::TrendFlips => config.hide_trend_flips = hidden,
        }
    }

    pub fn toggle_visible(self, config: &mut IndicatorConfig) {
        self.set_hidden(config, !self.hidden(config));
    }
}

#[derive(Clone, Debug, Default)]
pub struct BollingerSeries {
    pub upper: Vec<Option<f64>>,
    pub middle: Vec<Option<f64>>,
    pub lower: Vec<Option<f64>>,
}

/// Indicator readings aligned 1:1 with the visible candles. Empty means off.
#[derive(Clone, Debug, Default)]
pub struct IndicatorSeries {
    pub rsi: Vec<Option<f64>>,
    pub ema: Vec<Option<f64>>,
    pub bollinger: Option<BollingerSeries>,
    /// `Some(true)` bullish flip, `Some(false)` bearish.
    pub trend_flips: Vec<Option<bool>>,
    /// Per visible bar: growing (up) for Volume's colour. Empty when Volume is off.
    pub volume_growing: Vec<bool>,
    /// Volume's moving average; empty unless Volume and its average are on.
    pub volume_ma: Vec<Option<f64>>,
    /// Whether the status line reads the average out beside the volume.
    pub volume_ma_in_status: bool,
}

impl IndicatorSeries {
    /// The readings of the bars `[start, end)`, from a series over all of them.
    pub fn window(&self, start: usize, end: usize) -> Self {
        let cut = |values: &[Option<f64>]| -> Vec<Option<f64>> {
            values.get(start..end).unwrap_or_default().to_vec()
        };
        Self {
            rsi: cut(&self.rsi),
            volume_growing: self
                .volume_growing
                .get(start..end)
                .unwrap_or_default()
                .to_vec(),
            volume_ma: cut(&self.volume_ma),
            volume_ma_in_status: self.volume_ma_in_status,
            ema: cut(&self.ema),
            bollinger: self.bollinger.as_ref().map(|bands| BollingerSeries {
                upper: cut(&bands.upper),
                middle: cut(&bands.middle),
                lower: cut(&bands.lower),
            }),
            trend_flips: self
                .trend_flips
                .get(start..end)
                .unwrap_or_default()
                .to_vec(),
        }
    }

    /// Every enabled indicator over the whole `candles` buffer, so period indicators are warm
    /// wherever the chart is scrolled; the painters take their [`window`](Self::window).
    pub fn compute(candles: &[Kline], config: &IndicatorConfig) -> IndicatorSeries {
        let mut series = IndicatorSeries::default();
        if candles.is_empty() {
            return series;
        }
        if config.show_volume {
            series.volume_growing = (0..candles.len())
                .map(|index| config.volume.is_growing(candles, index))
                .collect();
            if config.volume.show_ma {
                series.volume_ma = volume_sma(candles, config.volume.ma_length);
                series.volume_ma_in_status = config.volume.values_in_status_line;
            }
        }
        if config.show_rsi {
            series.rsi = rsi(candles, RSI_PERIOD);
        }
        if config.show_ema {
            series.ema = ema(candles, config.ema_period);
        }
        if config.show_bollinger {
            let (upper, middle, lower) = bollinger(candles, BOLLINGER_PERIOD, BOLLINGER_MULTIPLIER);
            series.bollinger = Some(BollingerSeries {
                upper,
                middle,
                lower,
            });
        }
        if config.show_trend_flips {
            series.trend_flips =
                supertrend_flips(candles, SUPERTREND_PERIOD, SUPERTREND_MULTIPLIER);
        }
        series
    }
}

/// The newest reading of each built-in indicator that is drawn, for the value tags on the axis.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LatestReadings {
    pub ema: Option<f64>,
    /// Upper, basis and lower band.
    pub bollinger: Option<[f64; 3]>,
    pub rsi: Option<f64>,
}

impl IndicatorSeries {
    /// The last finite value of each indicator `config` draws, over the whole `candles` buffer
    /// (the readings of the newest bars, whatever part of the buffer is in view).
    pub fn latest(candles: &[Kline], config: &IndicatorConfig) -> LatestReadings {
        let last = |values: &[Option<f64>]| {
            values
                .iter()
                .rev()
                .find_map(|v| v.filter(|v| v.is_finite()))
        };
        let mut readings = LatestReadings::default();
        if candles.is_empty() {
            return readings;
        }
        if config.show_ema {
            readings.ema = last(&ema(candles, config.ema_period));
        }
        if config.show_rsi {
            readings.rsi = last(&rsi(candles, RSI_PERIOD));
        }
        if config.show_bollinger {
            let (upper, middle, lower) = bollinger(candles, BOLLINGER_PERIOD, BOLLINGER_MULTIPLIER);
            // The bands share one warm-up, so the newest bar with all three is the newest of each.
            readings.bollinger = (0..upper.len()).rev().find_map(|index| {
                let band = [upper[index]?, middle[index]?, lower[index]?];
                band.iter().all(|v| v.is_finite()).then_some(band)
            });
        }
        readings
    }
}

/// Exponential moving average of closes, seeded with the simple average of the
/// first `period` closes.
pub fn ema(candles: &[Kline], period: usize) -> Vec<Option<f64>> {
    let mut values = vec![None; candles.len()];
    if period == 0 || candles.len() < period {
        return values;
    }
    let mut seed = 0.0;
    for candle in &candles[..period] {
        seed += candle.close;
    }
    seed /= period as f64;
    values[period - 1] = Some(seed);

    let alpha = 2.0 / (period as f64 + 1.0);
    let mut previous = seed;
    for i in period..candles.len() {
        previous = candles[i].close * alpha + previous * (1.0 - alpha);
        values[i] = Some(previous);
    }
    values
}

/// Relative Strength Index with Wilder's smoothing (α = 1/period).
pub fn rsi(candles: &[Kline], period: usize) -> Vec<Option<f64>> {
    let mut values = vec![None; candles.len()];
    if period == 0 || candles.len() <= period {
        return values;
    }
    let mut average_gain = 0.0;
    let mut average_loss = 0.0;
    for i in 1..=period {
        let change = candles[i].close - candles[i - 1].close;
        if change >= 0.0 {
            average_gain += change;
        } else {
            average_loss -= change;
        }
    }
    average_gain /= period as f64;
    average_loss /= period as f64;
    values[period] = Some(rsi_from(average_gain, average_loss));

    if candles.len() <= period + 1 {
        return values;
    }
    let weight = (period - 1) as f64;
    for i in (period + 1)..candles.len() {
        let change = candles[i].close - candles[i - 1].close;
        average_gain = (average_gain * weight + change.max(0.0)) / period as f64;
        average_loss = (average_loss * weight + (-change).max(0.0)) / period as f64;
        values[i] = Some(rsi_from(average_gain, average_loss));
    }
    values
}

fn rsi_from(gain: f64, loss: f64) -> f64 {
    if loss > 0.0 {
        100.0 - 100.0 / (1.0 + gain / loss)
    } else if gain > 0.0 {
        100.0
    } else {
        50.0
    }
}

/// A series of optional readings, aligned with the candles.
type OptionSeries = Vec<Option<f64>>;

/// Bollinger bands: an SMA with `multiplier` population standard deviations either
/// side. Population rather than sample deviation (divide by N). The variance is a
/// two-pass sum of squared deviations, which stays accurate at BTC's magnitude
/// where `E[x²] − E[x]²` cancels to noise.
pub fn bollinger(
    candles: &[Kline],
    period: usize,
    multiplier: f64,
) -> (OptionSeries, OptionSeries, OptionSeries) {
    let blank = vec![None; candles.len()];
    let mut upper = blank.clone();
    let mut middle = blank.clone();
    let mut lower = blank;
    if period < 2 || candles.len() < period {
        return (upper, middle, lower);
    }
    let window = period as f64;
    for i in (period - 1)..candles.len() {
        let start = i + 1 - period;
        let mut sum = 0.0;
        for candle in &candles[start..=i] {
            sum += candle.close;
        }
        let mean = sum / window;
        let mut squared_deviation = 0.0;
        for candle in &candles[start..=i] {
            let d = candle.close - mean;
            squared_deviation += d * d;
        }
        let deviation = (squared_deviation / window).sqrt() * multiplier;
        middle[i] = Some(mean);
        upper[i] = Some(mean + deviation);
        lower[i] = Some(mean - deviation);
    }
    (upper, middle, lower)
}

/// Supertrend regime changes using a Wilder-smoothed ATR. The final candle's signal
/// is suppressed (its values can still change).
pub fn supertrend_flips(candles: &[Kline], period: usize, multiplier: f64) -> Vec<Option<bool>> {
    let mut flips = vec![None; candles.len()];
    if period == 0 || multiplier <= 0.0 || candles.len() < period {
        return flips;
    }
    let mut true_ranges = vec![0.0; candles.len()];
    for i in 0..candles.len() {
        let candle = &candles[i];
        let high_low = candle.high - candle.low;
        true_ranges[i] = if i == 0 {
            high_low
        } else {
            let previous_close = candles[i - 1].close;
            high_low
                .max((candle.high - previous_close).abs())
                .max((candle.low - previous_close).abs())
        };
    }

    let seed_index = period - 1;
    let mut atr = true_ranges[0..=seed_index].iter().sum::<f64>() / period as f64;
    let seed_midpoint = (candles[seed_index].high + candles[seed_index].low) / 2.0;
    let mut upper_band = seed_midpoint + multiplier * atr;
    let mut lower_band = seed_midpoint - multiplier * atr;
    let mut is_bullish = false;
    let mut was_upper_band = true;

    if candles.len() <= period {
        return flips;
    }
    for i in period..candles.len() {
        atr = (atr * (period - 1) as f64 + true_ranges[i]) / period as f64;
        let candle = &candles[i];
        let midpoint = (candle.high + candle.low) / 2.0;
        let basic_upper = midpoint + multiplier * atr;
        let basic_lower = midpoint - multiplier * atr;
        let previous_close = candles[i - 1].close;
        if basic_upper < upper_band || previous_close > upper_band {
            upper_band = basic_upper;
        }
        if basic_lower > lower_band || previous_close < lower_band {
            lower_band = basic_lower;
        }
        let previous_direction = is_bullish;
        is_bullish = if was_upper_band {
            candle.close > upper_band
        } else {
            candle.close >= lower_band
        };
        was_upper_band = !is_bullish;
        if is_bullish != previous_direction {
            flips[i] = Some(is_bullish);
        }
    }
    let last = flips.len() - 1;
    flips[last] = None;
    flips
}

/// A chart's built-in series, kept from one frame to the next: computing them walks every bar,
/// several times over, and most frames draw bars that have not changed.
#[derive(Debug, Default)]
pub struct IndicatorCache {
    /// What `series` was computed from.
    bars: Vec<Kline>,
    config: IndicatorConfig,
    series: Option<Arc<IndicatorSeries>>,
}

impl IndicatorCache {
    /// [`IndicatorSeries::compute`] of `candles` under `config`, computed again only when either
    /// differs from last time. The bars are compared one by one, which costs far less than the
    /// indicators and cannot miss a change anywhere in them.
    pub fn series(&mut self, candles: &[Kline], config: &IndicatorConfig) -> Arc<IndicatorSeries> {
        // Nothing to compute, so nothing worth keeping a copy of the bars for.
        if !(config.show_volume
            || config.show_rsi
            || config.show_ema
            || config.show_bollinger
            || config.show_trend_flips)
        {
            *self = Self::default();
            return Arc::default();
        }
        if let Some(series) = &self.series
            && self.config == *config
            && self.bars == candles
        {
            return Arc::clone(series);
        }
        self.bars.clear();
        self.bars.extend_from_slice(candles);
        self.config = *config;
        let series = Arc::new(IndicatorSeries::compute(candles, config));
        self.series = Some(Arc::clone(&series));
        series
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn built_in_ids_are_stable_and_describe_placement() {
        let ids: Vec<_> = BuiltIn::ALL.iter().map(|kind| kind.id()).collect();
        assert_eq!(ids, ["volume", "rsi", "ema", "bollinger", "trend_flips"]);
        assert!(BuiltIn::Ema.is_overlay() && BuiltIn::Bollinger.is_overlay());
        assert!(!BuiltIn::Rsi.is_overlay() && !BuiltIn::Volume.is_overlay());
        assert!(!BuiltIn::Volume.supports_line_charts());
    }

    use super::*;

    fn vol_bar(open: f64, close: f64, volume: f64) -> Kline {
        Kline {
            open_time: 0,
            close_time: 0,
            open,
            high: open.max(close),
            low: open.min(close),
            close,
            volume,
        }
    }

    #[test]
    fn volume_settings_default_and_old_json_decode() {
        let defaults = VolumeSettings::default();
        assert!(defaults.show_bars && !defaults.show_ma && defaults.values_in_status_line);
        assert_eq!(defaults.ma_length, 20);
        let json = r#"{"show_volume":true,"show_rsi":false,"show_ema":false,"ema_period":20,"show_bollinger":false,"show_trend_flips":false}"#;
        let config: IndicatorConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.volume, defaults);
        assert!(config.show_volume);
    }

    #[test]
    fn volume_settings_round_trip() {
        let mut config = IndicatorConfig::default();
        config.volume.show_ma = true;
        config.volume.ma_length = 9;
        config.volume.growing = Some([1, 2, 3, 200]);
        config.volume.ma_dash = LineDash::Dotted;
        config.volume.color_by_previous_close = true;
        let json = serde_json::to_string(&config).unwrap();
        assert_eq!(
            serde_json::from_str::<IndicatorConfig>(&json).unwrap(),
            config
        );
        // A partial object fills the rest from the defaults.
        let partial: VolumeSettings = serde_json::from_str(r#"{"ma_length":5}"#).unwrap();
        assert_eq!(partial.ma_length, 5);
        assert!(partial.show_bars);
    }

    #[test]
    fn volume_sma_needs_a_full_window_and_slides() {
        let bars: Vec<Kline> = [10.0, 20.0, 30.0, 40.0]
            .iter()
            .map(|volume| vol_bar(1.0, 1.0, *volume))
            .collect();
        assert_eq!(
            volume_sma(&bars, 2),
            [None, Some(15.0), Some(25.0), Some(35.0)]
        );
        assert_eq!(volume_sma(&bars, 5), [None; 4]);
        assert_eq!(volume_sma(&bars, 0), [None; 4]);
    }

    #[test]
    fn colour_by_previous_close_compares_closes() {
        // Opens above the close (down bar) but closes above the previous close.
        let bars = [vol_bar(10.0, 10.0, 1.0), vol_bar(12.0, 11.0, 1.0)];
        let mut settings = VolumeSettings::default();
        assert!(!settings.is_growing(&bars, 1));
        settings.color_by_previous_close = true;
        assert!(settings.is_growing(&bars, 1));
        // The first bar has no previous close: it falls back to close vs open.
        assert!(settings.is_growing(&bars, 0));
    }

    #[test]
    fn volume_series_follow_the_settings() {
        let bars: Vec<Kline> = (0..6)
            .map(|i| vol_bar(1.0, 1.0, 10.0 * (i + 1) as f64))
            .collect();
        let mut config = IndicatorConfig {
            show_volume: true,
            ..Default::default()
        };
        let off = IndicatorSeries::compute(&bars, &config).window(2, 6);
        assert_eq!(off.volume_growing.len(), 4);
        assert!(off.volume_ma.is_empty());
        config.volume.show_ma = true;
        config.volume.ma_length = 3;
        let on = IndicatorSeries::compute(&bars, &config).window(2, 6);
        // Warm at the left edge: the average of the three bars ending at index 2.
        assert_eq!(on.volume_ma[0], Some(20.0));
        assert_eq!(on.volume_ma.len(), 4);
    }

    #[test]
    fn volume_hides_on_excluded_timeframes() {
        use crate::model::drawings::style::VisibilityRow;
        let mut config = IndicatorConfig {
            show_volume: true,
            ..Default::default()
        };
        config.volume.visibility = config
            .volume
            .visibility
            .with_row(VisibilityRow::Days, false);
        assert!(!config.drawn_on(Some(Timeframe::DAY_1)).show_volume);
        assert!(config.drawn_on(Some(Timeframe::HOUR_1)).show_volume);
        assert!(config.drawn_on(None).show_volume);
    }

    fn candle(close: f64, high: f64, low: f64) -> Kline {
        Kline {
            open_time: 0,
            close_time: 0,
            open: close,
            high,
            low,
            close,
            volume: 0.0,
        }
    }

    #[test]
    fn ema_seeds_with_simple_average() {
        let candles: Vec<Kline> = (1..=5)
            .map(|i| candle(i as f64, i as f64, i as f64))
            .collect();
        let values = ema(&candles, 3);
        assert_eq!(values[0], None);
        assert_eq!(values[1], None);
        assert_eq!(values[2], Some(2.0)); // seed = (1+2+3)/3
        assert!(values[4].is_some());
    }

    #[test]
    fn rsi_pins_to_100_on_all_gains() {
        let candles: Vec<Kline> = (0..20)
            .map(|i| candle(i as f64 + 10.0, i as f64 + 10.0, i as f64 + 10.0))
            .collect();
        let values = rsi(&candles, 14);
        assert_eq!(values[14], Some(100.0));
    }

    #[test]
    fn bollinger_upper_above_middle_above_lower() {
        let candles: Vec<Kline> = (0..30)
            .map(|i| {
                let v = (i % 10) as f64;
                candle(v, v + 0.5, v - 0.5)
            })
            .collect();
        let (upper, middle, lower) = bollinger(&candles, 20, 2.0);
        let i = 29;
        let (u, m, l) = (upper[i].unwrap(), middle[i].unwrap(), lower[i].unwrap());
        assert!(u >= m && m >= l);
    }

    /// Prints what the indicators cost per frame (they are recomputed over every candle each frame).
    /// Run with `cargo test --release --lib indicator_frame_cost -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn indicator_frame_cost_report() {
        let config = IndicatorConfig {
            show_volume: true,
            show_rsi: true,
            show_ema: true,
            show_bollinger: true,
            show_trend_flips: true,
            ..IndicatorConfig::default()
        };
        for count in [500, 10_000, 100_000] {
            let candles: Vec<Kline> = (0..count)
                .map(|index| {
                    let close = 100.0 + (index as f64 * 0.01).sin() * 20.0;
                    Kline {
                        open_time: index as i64 * 3_600_000,
                        close_time: (index as i64 + 1) * 3_600_000 - 1,
                        open: close,
                        high: close + 1.0,
                        low: close - 1.0,
                        close,
                        volume: 1.0,
                    }
                })
                .collect();
            let started = std::time::Instant::now();
            let runs = 20;
            for _ in 0..runs {
                let series = IndicatorSeries::compute(&candles, &config);
                std::hint::black_box(series.window(count - 120, count));
            }
            println!(
                "{count:>7} candles: {:?} per frame",
                started.elapsed() / runs
            );
        }
    }

    #[test]
    fn the_cache_computes_again_only_for_other_bars_or_settings() {
        let mut candles: Vec<Kline> = (0..50)
            .map(|index| Kline {
                open_time: index * 60_000,
                close_time: (index + 1) * 60_000 - 1,
                open: 100.0,
                high: 101.0,
                low: 99.0,
                close: 100.0 + index as f64,
                volume: 1.0,
            })
            .collect();
        let mut config = IndicatorConfig {
            show_ema: true,
            ema_period: 9,
            ..IndicatorConfig::default()
        };
        let mut cache = IndicatorCache::default();
        let first = cache.series(&candles, &config);
        assert!(
            Arc::ptr_eq(&first, &cache.series(&candles, &config)),
            "an unchanged frame computes nothing"
        );

        // The forming candle moves in place: same count, same times.
        candles.last_mut().expect("bars").close += 5.0;
        let ticked = cache.series(&candles, &config);
        assert!(!Arc::ptr_eq(&first, &ticked));
        assert_ne!(ticked.ema.last(), first.ema.last());

        // A bar further back is corrected, then the newest ones are cut, as by a replay.
        candles[3].close += 1.0;
        let corrected = cache.series(&candles, &config);
        assert!(!Arc::ptr_eq(&ticked, &corrected));
        assert_eq!(cache.series(&candles[..40], &config).ema.len(), 40);

        config.ema_period = 20;
        let slower = cache.series(&candles, &config);
        assert_ne!(slower.ema.last(), corrected.ema.last());

        // With nothing drawn nothing is kept.
        config.show_ema = false;
        assert!(cache.series(&candles, &config).ema.is_empty());
        assert!(cache.bars.is_empty());
    }
}
