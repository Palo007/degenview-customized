//! Small building blocks shared by the Swift-styled windows, one file per widget family: the
//! macOS type scale with real SF weights (`text`), the system palette (`palette`), status pills
//! (`pill`), ticker icons (`ticker_icon`), segmented section bars (`tab_bar`), menus (`menu`),
//! buttons, fields and form controls, cards, confirmation alerts and empty states. Every widget is
//! re-exported here, so callers write `kit::push_button` whichever file draws it.

pub(in crate::ui) mod art;
mod autosave;
pub mod bar;
mod button;
mod card;
mod chat;
pub use chat::attach::{self, Tray, thumbnail};
pub mod click;
pub mod color_picker;
pub mod column_chart;
pub use color_picker::{StrokeEdit, StrokeLook, stroke_well};
mod confirm;
pub mod date_picker;
pub mod dialog;
pub mod emblem;
pub mod error_notice;
mod field;
pub mod fit;
pub mod focus;
mod form;
pub mod header_controls;
pub mod hints;
pub mod icon_tabs;
pub mod keycap;
pub mod loading;
pub mod markdown_view;
pub mod matching;
mod menu;
pub(in crate::ui) mod outline;
mod page;
mod palette;
mod pill;
pub mod popover;
mod props;
pub mod ruler;
pub mod scroll;
pub mod search_box;
pub mod series_chart;
pub mod settings_dialog;
pub mod sheet;
pub mod sheet_parts;
pub mod source_logo;
pub mod sparkline;
pub mod split;
mod star;
mod tab_bar;
pub mod table;
mod text;
mod ticker_icon;
pub mod time_text;
pub mod timeframe_picker;
pub mod window_text;

pub use autosave::Autosave;
pub use button::{
    FooterButton, child_button_id, cta_button, destructive_button, destructive_sheet_button,
    footer_button, hover_button, large_button, large_prominent_button, neutral_button, open_button,
    push_button, push_button_width, sheet_button, sheet_button_focusable, sheet_button_width,
    tinted_button,
};
pub use card::{CARD_RADIUS, card_frame, divider, paint_card_badge, paint_well, panel_divider};
#[cfg(test)]
pub use chat::{
    ASK_OTHER, ASK_SEND, ASK_SKIP, ask_rect_id, usage_banner_text, usage_table, working_label,
};
pub use chat::{
    CHAT_INDICATOR, CHAT_ROW_HEIGHT, CHAT_TRACE_INDENT, ChatsAction, ChatsMenu, ask_answered,
    ask_card, chat_note, chats_title, mono_block, queued_bubble, slash_complete, slash_keys,
    slash_lock, slash_popup, summary_divider, take_send_key, usage_strip, user_bubble,
    working_header,
};
pub use confirm::{Alert, Confirm, ConfirmOutcome, Notice, alert, confirm, notice, notice_with};
pub use field::{
    FIELD_HEIGHT, field, field_frame, field_hint, field_title, input_frame, plain_field,
    search_field,
};
pub use form::{
    Segment, StepDirection, color_well, paint_switch, segmented, segmented_filling, segments,
    segments_width, stepper, stepper_arrows, switch, switch_row,
};
pub use menu::{
    HEADING_INSET, MenuRow, context_popup, fitted_context_menu, fitted_context_menu_min,
    fitted_menu, fitted_menu_rows, fitted_menu_rows_closing, menu_fill, menu_fit, menu_fit_rows,
    menu_frame, menu_heading, menu_item, menu_item_marked, menu_item_with_shortcut, menu_picker,
    menu_picker_fitted, menu_picker_hinted, menu_popup, menu_row, menu_scope, menu_separator,
    menu_submenu, show_popup,
};
pub(crate) use menu::{MENU_FRAME_MARGIN, MENU_MAX_HEIGHT, menu_width_for, menu_width_for_rows};
pub use page::{empty_state, footer_bar, footer_bar_with, notice_card};
pub use palette::{ACCENT, GREEN, ORANGE, RED, Tone, hairline, primary, window};
pub use pill::{
    StarredChip, chip_size, delay_badge, delay_badge_size, paint_chip, paint_count,
    paint_delay_badge, paint_status_badge, status_badge, status_badge_size, tile_chip_starred,
    tile_chip_text_width, value_chip,
};
pub use props::{
    LABEL_WIDTH, Tick, check_row, checkbox, dimmed, info_tip, inline_line, paint_checkbox,
    prop_row, prop_row_in, prop_section,
};
pub use settings_dialog::{DialogAction, DialogState, RenameState, SettingsDialog};
pub use star::{paint_star, star_button};
pub use tab_bar::{
    TabItem, tab_bar, tab_bar_regular, tab_bar_slim, tab_bar_tight,
    tab_bar_underline, tab_bar_underline_width,
};
pub use text::{
    BOLD, MEDIUM, REGULAR, SEMIBOLD, centered_paragraph, digits, galley, galley_fitted, galley_on,
    galley_rows, galley_words, paragraph, size, text,
};
pub use ticker_icon::{
    cached_logo, chart_icon, chart_icon_with_label, fits_a_circle, monogram_on, monogram_with,
    round_image, source_badge, ticker_icon,
};
