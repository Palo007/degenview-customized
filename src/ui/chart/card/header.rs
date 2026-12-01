//! The header row drawn over the top of the plot: the market, its bar's change and its price,
//! the indicator legend and the header's buttons.

use super::*;
use crate::i18n::tr;

impl ChartCard {
    /// Header row. Reordering has its own handle so clicking the market title
    /// never moves its icon and text into egui's drag preview layer.
    #[allow(clippy::too_many_arguments)]
    pub fn header(
        &self,
        ui: &mut egui::Ui,
        symbol: &str,
        source: DataSource,
        indicators: &IndicatorConfig,
        candles: &[Kline],
        replaying: bool,
        is_favorite: bool,
        watchlists: &[WatchlistMembership],
        action: &mut ChartCardAction,
        drag_id: u64,
    ) {
        let header_rect = ui.max_rect();
        let header_width = ui.available_width();
        let currency = source.price_currency(symbol);
        // The right end holds the star and little else.
        let paper_price = if self.paper.trading_enabled && self.paper.prefs.buy_sell_buttons {
            candles
                .last()
                .map(|last| self.price_format().format(last.close))
        } else {
            None
        };
        let live_pills = self.live.pills_visible();
        let reserved = 108.0
            + paper_price.as_deref().map_or(0.0, |price_text| {
                chart_trading::quick_trade_width(ui, price_text, &self.paper.order_size) + 8.0
            })
            + if live_pills {
                crate::ui::broker::chart_trading::quick_trade_width(
                    ui,
                    self.live.bid.as_deref(),
                    self.live.ask.as_deref(),
                ) + 8.0
            } else {
                0.0
            }
            // The star and the gap after it.
            + STAR_END
            // And what the pills need beyond the star to stay clear of the price axis.
            + if paper_price.is_some() || live_pills {
                (self.axis_clearance() - STAR_END).max(0.0)
            } else {
                0.0
            };
        let title_block_width = (header_width - reserved).max(96.0);
        let title_content_width = title_block_width - 18.0;
        let show_replay_badge = replaying && header_width >= 430.0;
        let readout = crosshair::readout_for_header(ui.ctx(), drag_id);
        // Where the price row ends, so the legend hangs under it and lines up with its text.
        let mut price_row: Option<Rect> = None;
        let session_badge = self
            .shown_extended_quote()
            .map(|extended| extended.session)
            .filter(|_| header_width >= 360.0);
        // The bar's change, longest first: price and percent where a price difference means
        // something, and the percent alone where it does not or the room is too tight.
        let change = self.bar_change.get();
        let priced = !source.is_prediction_market() && source != DataSource::CoinMarketCap;
        let texts = |change: BarChange| {
            priced
                .then(|| change.text(Some(self.appearance.price_format())))
                .into_iter()
                .chain([change.text(None)])
                .collect::<Vec<_>>()
        };
        let mut inline_change = None;
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), HEADER_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.dnd_drag_source(egui::Id::new(("chart-drag", drag_id)), drag_id, |ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 20.0), Sense::hover());
                    let color = theme::text_secondary().gamma_multiply(0.7);
                    for x in [-2.0, 2.0] {
                        for y in [-4.0, 0.0, 4.0] {
                            ui.painter()
                                .circle_filled(rect.center() + Vec2::new(x, y), 1.0, color);
                        }
                    }
                })
                .response
                .on_hover_text(tr!("Drag to reorder charts"));
                ui.vertical(|ui| {
                    ui.set_width(title_content_width);
                    ui.spacing_mut().item_spacing.y = -3.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (icon_rect, icon_response) =
                            ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                        crate::ui::kit::chart_icon_with_label(
                            ui,
                            icon_rect,
                            symbol,
                            self.title.as_deref().unwrap_or(symbol),
                            source,
                            true,
                        );
                        if icon_response.settings_tip(source).clicked() {
                            action.settings_requested = source != DataSource::CoinMarketCap;
                        }
                        // The title takes what it needs, up to half the row while the bar's values
                        // follow it; they get the rest.
                        let title_max_width = ((title_content_width
                            - 26.0
                            - if show_replay_badge { 72.0 } else { 0.0 }
                            - if session_badge.is_some() { 104.0 } else { 0.0 })
                            * if readout.is_some() { 0.5 } else { 1.0 })
                        .max(20.0);
                        // The timeframe and exchange follow the name when both fit; the name
                        // alone otherwise, never a name cut short to make room for them.
                        let name = self.header_name(symbol, source);
                        let context = self.header_context(source).map(|context| {
                            egui::RichText::new(context)
                                .size(12.0)
                                .color(theme::text_secondary())
                        });
                        let name_width = ui
                            .painter()
                            .layout_no_wrap(
                                name.clone(),
                                egui::FontId::proportional(13.0),
                                theme::text_primary(),
                            )
                            .size()
                            .x;
                        let context_width = context.as_ref().map_or(0.0, |context| {
                            ui.painter()
                                .layout_no_wrap(
                                    format!("· {}", context.text()),
                                    egui::FontId::proportional(12.0),
                                    theme::text_secondary(),
                                )
                                .size()
                                .x
                                + ui.spacing().item_spacing.x
                        });
                        let context = context.filter(|_| {
                            name_width + ui.spacing().item_spacing.x + context_width
                                <= title_max_width
                        });
                        let name_max_width = match context {
                            Some(_) => name_width + 4.0,
                            None => title_max_width,
                        };
                        if ui
                            .scope(|ui| {
                                ui.set_max_width(name_max_width);
                                ui.add(
                                    egui::Label::new(egui::RichText::new(name).size(13.0).strong())
                                        .truncate()
                                        .sense(Sense::click()),
                                )
                            })
                            .inner
                            .settings_tip(source)
                            .clicked()
                        {
                            action.settings_requested = source != DataSource::CoinMarketCap;
                        }
                        if let Some(context) = context {
                            ui.label(
                                egui::RichText::new("·")
                                    .size(12.0)
                                    .color(theme::text_secondary()),
                            );
                            ui.label(context);
                        }
                        if show_replay_badge {
                            // The size and fill of an indicator pill (chart_indicator_strip).
                            let label = crate::ui::kit::galley(
                                ui,
                                tr!("Replay"),
                                10.0,
                                crate::ui::kit::MEDIUM,
                                crate::ui::kit::primary(0.7),
                                f32::INFINITY,
                            );
                            let (rect, response) = ui.allocate_exact_size(
                                Vec2::new(8.0 + 9.0 + 4.0 + label.size().x + 8.0, 20.0),
                                Sense::hover(),
                            );
                            ui.painter()
                                .rect_filled(rect, 10.0, crate::ui::kit::primary(0.06));
                            crate::ui::icons::paint(
                                ui.painter(),
                                Rect::from_center_size(
                                    Pos2::new(rect.left() + 8.0 + 4.5, rect.center().y),
                                    Vec2::splat(9.0),
                                ),
                                crate::ui::icons::Icon::ClockArrow,
                                theme::REPLAY,
                            );
                            ui.painter().galley(
                                Pos2::new(
                                    rect.left() + 21.0,
                                    rect.center().y - label.size().y / 2.0,
                                ),
                                label,
                                crate::ui::kit::primary(0.7),
                            );
                            response.on_hover_text(tr!("Historical replay"));
                        }
                        if let Some(session) = session_badge {
                            session_pill(ui, session);
                        }
                        if let Some((text, color)) = &inline_change {
                            ui.label(egui::RichText::new(text).size(12.0).color(*color));
                        }
                        // CoinMarketCap's indices aren't price series: nothing to overlay.
                        if source != DataSource::CoinMarketCap {
                            // Salted per chart: the strip keys its hover state by ui id, and
                            // identical ids across charts made one chart's chips light up another's.
                            action.indicator_action = ui
                                .push_id(("indicator-strip", drag_id), |ui| {
                                    indicator_strip::show(ui, self, indicators, drag_id)
                                })
                                .inner;
                        }
                    });
                    if let Some(last) = candles.last() {
                        let row = ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            // No inset before the price: it starts on the icon's left edge, and the
                            // legend's names start there too.
                            ui.spacing_mut().button_padding.x = 0.0;
                            let price = ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(
                                            if source == DataSource::CoinMarketCap {
                                                // An index on a 0–100 scale, not a price.
                                                format!("{:.0} / 100", last.close)
                                            } else if let Some((label, price)) =
                                                self.leading_choice()
                                            {
                                                tr!(
                                                    "{label} · {price}",
                                                    label = label,
                                                    price = format::chance(price)
                                                )
                                            } else if source.is_prediction_market() {
                                                format::chance(last.close)
                                            } else {
                                                format::headline(last.close, &currency, places)
                                            },
                                        )
                                        .size(11.0)
                                        .color(theme::text_secondary()),
                                    )
                                    .frame(false),
                                )
                                .settings_tip(source);
                            if price.clicked() {
                                action.settings_requested = source != DataSource::CoinMarketCap;
                            }
                            if inline_change.is_none()
                                && let Some(change) = change
                            {
                                let room = title_content_width - price.rect.width() - 6.0;
                                let fits = texts(change).into_iter().find(|text| {
                                    ui.painter()
                                        .layout_no_wrap(
                                            text.clone(),
                                            egui::FontId::proportional(11.0),
                                            change.color,
                                        )
                                        .size()
                                        .x
                                        <= room
                                });
                                if let Some(text) = fits {
                                    ui.label(
                                        egui::RichText::new(text).color(change.color).size(11.0),
                                    );
                                }
                            }
                        });
                        price_row = Some(row.response.rect);
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if source == DataSource::CoinMarketCap
                        && icons::button(
                            ui,
                            Icon::Xmark,
                            27.0,
                            theme::text_secondary(),
                            tr!("Remove Chart"),
                        )
                        .clicked()
                    {
                        action.remove_requested = true;
                    }
                    let favorite_icon = if is_favorite {
                        Icon::StarFill
                    } else {
                        Icon::Star
                    };
                    let favorite_color = if is_favorite {
                        theme::text_primary()
                    } else {
                        theme::text_secondary()
                    };
                    let favorite_tip = if is_favorite {
                        tr!("Remove from watchlist")
                    } else {
                        tr!("Add to watchlist")
                    };
                    ui.spacing_mut().item_spacing.x = 4.0;
                    // At the header's top, not centred in it: the star then sits the same distance
                    // from the card's top edge as from its right edge.
                    let favorite = ui
                        .allocate_ui_with_layout(
                            Vec2::new(27.0, HEADER_HEIGHT),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                // The star's points sit low in its square and its sides inset
                                // from it: lift it until the two margins read the same.
                                ui.add_space(-3.5);
                                icons::button(ui, favorite_icon, 27.0, favorite_color, favorite_tip)
                            },
                        )
                        .inner;
                    favorite.context_menu(|ui| {
                        ui.label(egui::RichText::new(tr!("Add to Watchlist")).small().weak());
                        for list in watchlists {
                            let mut included = list.contains_market;
                            if ui.checkbox(&mut included, &list.name).changed() {
                                action.watchlist_change = Some((list.id, included));
                                ui.close();
                            }
                        }
                    });
                    // The header is drawn over the plot, whose crosshair cursor would show here.
                    favorite
                        .clone()
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if favorite.clicked() {
                        action.toggle_favorite = true;
                    }
                    if paper_price.is_some() || self.live.pills_visible() {
                        // The header is drawn over the plot, so the pills would cover the price
                        // axis: move them left until they end a gap before it.
                        let used = ui.max_rect().right() - ui.cursor().max.x;
                        let missing = self.axis_clearance() - used;
                        if missing > 0.0 {
                            ui.add_space(missing);
                        }
                    }
                    if let Some(price_text) = &paper_price
                        && let Some(clicked) = pills_beside_star(
                            ui,
                            chart_trading::quick_trade_width(
                                ui,
                                price_text,
                                &self.paper.order_size,
                            ),
                            |ui| {
                                chart_trading::quick_trade_buttons(
                                    ui,
                                    price_text,
                                    &self.paper.order_size,
                                )
                            },
                        )
                    {
                        match clicked {
                            chart_trading::QuickTrade::Side(side) => {
                                action.quick_trade = Some(side)
                            }
                            chart_trading::QuickTrade::Size => action.quick_size = true,
                        }
                    }
                    if let Some(entry) = self.live.order_entry
                        // Live pills: the broker's own bid and ask, never the chart's last price.
                        && let Some(side) = pills_beside_star(
                            ui,
                            crate::ui::broker::chart_trading::quick_trade_width(
                                ui,
                                self.live.bid.as_deref(),
                                self.live.ask.as_deref(),
                            ),
                            |ui| {
                                crate::ui::broker::chart_trading::quick_trade_buttons(
                                    ui,
                                    &self.live.broker_name,
                                    self.live.bid.as_deref(),
                                    self.live.ask.as_deref(),
                                    entry,
                                )
                            },
                        )
                    {
                        action.live_trade = Some(side);
                    }
                });
            },
        );

        // The indicator legend hangs under the price row, over the plot, one indicator a row. Its
        // names start where the price starts, and a small gap keeps the two rows apart.
        let anchor = price_row.map_or(Vec2::new(READOUT_MARGIN, HEADER_HEIGHT), |row| {
            Vec2::new(
                (row.left() - header_rect.left() - indicator_strip::TEXT_INSET).max(0.0),
                (row.bottom() - header_rect.top() + LEGEND_GAP).max(HEADER_HEIGHT),
            )
        });
        ChartCard::set_legend_anchor(ui.ctx(), drag_id, anchor);
        let legend_height = self.legend_height(ui.ctx(), indicators, source, drag_id);
        if legend_height > 0.0 {
            let drop = anchor.y - HEADER_HEIGHT;
            let rect = Rect::from_min_size(
                header_rect.min + anchor,
                Vec2::new(
                    (header_width - self.axis_width - anchor.x - READOUT_MARGIN).max(0.0),
                    (legend_height - drop).max(0.0),
                ),
            );
            let mut legend = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("indicator-legend", drag_id))
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            legend.set_clip_rect(rect.expand(1.0));
            action.indicator_action = indicator_strip::show(
                &mut legend,
                self,
                indicators,
                drag_id,
                (self.legend_room() - drop).max(0.0),
            );
        }
    }
}

/// The gap between the price row and the first legend row under it.
const LEGEND_GAP: f32 = 4.0;

/// How far from the header's right edge the star's own room reaches: its width and the gap after.
const STAR_END: f32 = 27.0 + 4.0;

/// The gap between the trade pills and the price axis they must stay left of.
const AXIS_GAP: f32 = 8.0;

impl ChartCard {
    /// How far from the header's right edge the trade pills must end: the price axis the header is
    /// drawn over, and a gap. Zero before a plot has been drawn, which leaves the pills at the star.
    fn axis_clearance(&self) -> f32 {
        if self.axis_width > 0.0 {
            self.axis_width + AXIS_GAP
        } else {
            0.0
        }
    }
}

/// Draws a group of quick-trade pills in the header's right-to-left end, level with the favourite
/// star: the star is pinned to the header's top, so the pills sit at the top too, lifted until
/// their centre meets the star's (star 27 tall at -3.5, pill 24 tall at -2.0: both centre at 10).
/// `width` is the pills' own, so the group takes exactly its room and nothing after it is pushed.
fn pills_beside_star<R>(
    ui: &mut egui::Ui,
    width: f32,
    pills: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.allocate_ui_with_layout(
        Vec2::new(width, HEADER_HEIGHT),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.add_space(-2.0);
            pills(ui)
        },
    )
    .inner
}

/// The bar's values after the title, `label value` pairs as far as the row has room: the last
/// ones (volume, the market's own price) are the first to go on a narrow chart. The change needs
/// no label, as on TradingView; the values tooltip keeps its `Chg`.
fn readout_row(ui: &mut egui::Ui, readout: &crosshair::HeaderReadout, room: f32) {
    /// The gap between two pairs, and between a label and its value.
    const GAP: f32 = 12.0;
    const LABEL_GAP: f32 = 3.0;
    // The label is a touch larger and heavier than its figures, so `O` `H` `L` `C` read first.
    let label_format = egui::TextFormat {
        font_id: egui::FontId::proportional(12.0),
        color: theme::text_secondary(),
        coords: egui::epaint::text::VariationCoords::new([("wght", crate::ui::kit::SEMIBOLD)]),
        ..Default::default()
    };
    let value_format = egui::TextFormat::simple(egui::FontId::monospace(11.5), readout.color);
    let galleys: Vec<_> = readout
        .items
        .iter()
        .map(|(label, value)| {
            let mut job = egui::text::LayoutJob::default();
            let labelled = label != "Chg";
            if labelled {
                job.append(label, 0.0, label_format.clone());
            }
            job.append(
                value,
                if labelled { LABEL_GAP } else { 0.0 },
                value_format.clone(),
            );
            ui.painter().layout_job(job)
        })
        .collect();
    let mut width = 0.0;
    let mut shown = 0;
    for galley in &galleys {
        let next = width + if shown > 0 { GAP } else { 0.0 } + galley.size().x;
        if next > room {
            break;
        }
        width = next;
        shown += 1;
    }
    if shown == 0 {
        return;
    }
    let height = galleys
        .iter()
        .map(|galley| galley.size().y)
        .fold(0.0, f32::max);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let mut x = rect.left();
    for galley in galleys.into_iter().take(shown) {
        let advance = galley.size().x + GAP;
        ui.painter()
            .galley(Pos2::new(x, rect.top()), galley, readout.color);
        x += advance;
    }
}

/// "Pre-market" or "Post-market" beside a stock's name while its session is shut, with the icon in
/// the session's colour; the size and fill of the replay badge.
fn session_pill(ui: &mut egui::Ui, session: ExtendedSession) {
    let (words, icon) = match session {
        ExtendedSession::Pre => (tr!("Pre-market"), crate::ui::icons::Icon::SunMaxFill),
        ExtendedSession::Post => (tr!("Post-market"), crate::ui::icons::Icon::MoonFill),
    };
    let label = crate::ui::kit::galley(
        ui,
        words,
        10.0,
        crate::ui::kit::MEDIUM,
        crate::ui::kit::primary(0.7),
        f32::INFINITY,
    );
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(8.0 + 9.0 + 4.0 + label.size().x + 8.0, 20.0),
        Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, 10.0, crate::ui::kit::primary(0.06));
    crate::ui::icons::paint(
        ui.painter(),
        Rect::from_center_size(
            Pos2::new(rect.left() + 8.0 + 4.5, rect.center().y),
            Vec2::splat(9.0),
        ),
        icon,
        theme::extended_session(session),
    );
    ui.painter().galley(
        Pos2::new(rect.left() + 21.0, rect.center().y - label.size().y / 2.0),
        label,
        crate::ui::kit::primary(0.7),
    );
}

/// The "Chart settings" hover hint, except where a chart has no settings to open.
trait SettingsTip {
    fn settings_tip(self, source: DataSource) -> Self;
}

impl SettingsTip for egui::Response {
    fn settings_tip(self, source: DataSource) -> Self {
        if source == DataSource::CoinMarketCap {
            self
        } else {
            // The plot's crosshair cursor is set before the header is drawn over it.
            self.on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tr!("Chart settings"))
        }
    }
}
