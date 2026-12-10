//! The shell of the drawing and indicator settings dialogs, TradingView's layout: a title row with
//! a rename pencil and a close button, an underline tab bar, a scrolling page and a footer with a
//! caller's menu on the left and OK / Cancel on the right.

use super::{neutral_button, scroll, sheet, tab_bar_underline, tab_bar_underline_width};
use crate::ui::icons::{self, Icon};
use crate::ui::kit::{self, SEMIBOLD, size};
use crate::ui::theme;
use eframe::egui::{
    self, Color32, Context, Id, Key, Modifiers, Rect, Sense, Stroke, TextEdit, Ui, pos2, vec2,
};

/// The tallest a page grows before it scrolls.
const PAGE_HEIGHT: f32 = 520.0;
const PAGE_MARGIN: i8 = 24;

/// What a frame of the dialog decided.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DialogAction {
    None,
    Ok,
    Cancel,
    /// The title was renamed (Enter in the title field).
    Renamed(String),
}

/// What the caller keeps between frames.
#[derive(Clone, Debug)]
pub struct DialogState<T> {
    pub tab: T,
    /// The tallest page so far, so a tab switch does not resize the dialog.
    pub page_height: f32,
    /// True until the first frame ran.
    pub fresh: bool,
}

impl<T> DialogState<T> {
    pub fn new(tab: T) -> Self {
        Self {
            tab,
            page_height: 0.0,
            fresh: true,
        }
    }
}

/// The title field while it is being edited.
#[derive(Clone, Debug, Default)]
pub struct RenameState {
    pub editing: bool,
    pub text: String,
}

pub struct SettingsDialog<'a, T> {
    pub id: Id,
    pub title: &'a str,
    pub rename: Option<&'a mut RenameState>,
    pub tabs: &'a [(T, &'a str)],
    pub width: f32,
    /// A calendar or popup owns Escape and Enter.
    pub blocked: bool,
    /// Edits apply as they are made: the footer has a single Close, and Enter does nothing.
    pub live: bool,
}

impl<T: Copy + PartialEq> SettingsDialog<'_, T> {
    /// The width of the tab bar plus the page margins, to size the dialog by.
    pub fn width_for(ui: &Ui, tabs: &[(T, &str)], least: f32) -> f32 {
        least.max(tab_bar_underline_width(ui, tabs) + 2.0 * f32::from(sheet::INSET))
    }

    fn close_id(&self) -> Id {
        self.id.with("close")
    }

    /// Shows the dialog. Call every frame while it is open.
    pub fn show(
        mut self,
        ctx: &Context,
        state: &mut DialogState<T>,
        page: impl FnOnce(&mut Ui, T),
        leading: impl FnOnce(&mut Ui),
    ) -> DialogAction {
        let content = ctx.content_rect();
        let typing = ctx.egui_wants_keyboard_input();
        let popup_open = egui::Popup::is_any_open(ctx);
        let renaming = self.rename.as_ref().is_some_and(|rename| rename.editing);
        if !self.tabs.iter().any(|(tab, _)| *tab == state.tab)
            && let Some((tab, _)) = self.tabs.first()
        {
            state.tab = *tab;
        }
        let mut action = DialogAction::None;
        let width = self.width;
        let mut window = egui::Window::new("Settings")
            .id(self.id)
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .movable(true)
            .constrain(true)
            .frame(
                egui::Frame::new()
                    .fill(theme::chrome())
                    .corner_radius(12.0)
                    .stroke(Stroke::new(1.0, theme::ink(22)))
                    .shadow(egui::Shadow {
                        offset: [0, 12],
                        blur: 40,
                        spread: 0,
                        color: Color32::from_black_alpha(130),
                    }),
            );
        // Centred across, a little above the middle down: the height is not known before the
        // first frame, and a moved dialog keeps its position.
        window = window.default_pos(pos2(
            (content.center().x - width / 2.0).max(content.left() + 8.0),
            content.top() + (content.height() * 0.12).max(24.0),
        ));
        window.show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            action = self.body(ui, state, page, leading);
        });
        state.fresh = false;
        if renaming {
            if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
                && let Some(rename) = self.rename.as_mut()
            {
                rename.editing = false;
            }
        } else if action == DialogAction::None && !self.blocked && !popup_open {
            if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
                action = DialogAction::Cancel;
            } else if !self.live
                && !typing
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
            {
                action = DialogAction::Ok;
            }
        }
        action
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        state: &mut DialogState<T>,
        page: impl FnOnce(&mut Ui, T),
        leading: impl FnOnce(&mut Ui),
    ) -> DialogAction {
        let mut action = DialogAction::None;
        let inset = f32::from(sheet::INSET);
        ui.add_space(inset * 0.75);
        sheet::inset(ui, |ui| {
            action = self.title_row(ui);
            if self.tabs.len() > 1 {
                ui.add_space(14.0);
                tab_bar_underline(ui, self.id.with("tabs"), self.tabs, &mut state.tab);
            }
        });
        ui.add_space(4.0);
        let mut used = 0.0;
        let tab = state.tab;
        let min_height = (state.page_height - 2.0 * f32::from(PAGE_MARGIN)).max(0.0);
        let area = egui::ScrollArea::vertical()
            .id_salt(self.id.with("page"))
            .max_height(PAGE_HEIGHT)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                scroll::keep_bars_visible(ui);
                let framed = egui::Frame::new()
                    .inner_margin(egui::Margin::same(PAGE_MARGIN))
                    .show(ui, |ui| {
                        ui.set_width(self.width - 2.0 * f32::from(PAGE_MARGIN));
                        ui.set_min_height(min_height);
                        page(ui, tab);
                    });
                used = framed.response.rect.height();
            });
        let viewport = area.inner_rect;
        let beyond =
            scroll::Beyond::of(area.state.clamped_offset().y, area.content_size.y, viewport.height());
        scroll::fade_edges(ui.painter(), viewport, theme::chrome(), beyond);
        state.page_height = state.page_height.max(used.min(PAGE_HEIGHT));
        let live = self.live;
        sheet::footer_split(ui, leading, |ui| {
            if live {
                if neutral_button(ui, crate::i18n::tr!("Close"), true, true, false, 72.0).clicked()
                {
                    action = DialogAction::Cancel;
                }
                return;
            }
            if neutral_button(ui, crate::i18n::tr!("OK"), true, true, false, 72.0).clicked() {
                action = DialogAction::Ok;
            }
            if neutral_button(ui, crate::i18n::tr!("Cancel"), false, true, false, 72.0).clicked() {
                action = DialogAction::Cancel;
            }
        });
        action
    }

    /// The title, its pencil and the close button.
    fn title_row(&mut self, ui: &mut Ui) -> DialogAction {
        let mut action = DialogAction::None;
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        let close =
            Rect::from_center_size(pos2(row.right() - 8.0, row.center().y), vec2(16.0, 16.0));
        let response = ui.interact(close, self.close_id(), Sense::click());
        let tint = if response.hovered() {
            theme::text_primary()
        } else {
            theme::text_secondary()
        };
        icons::paint(ui.painter(), close, Icon::Xmark, tint);
        if response.clicked() {
            action = DialogAction::Cancel;
        }
        let editing = self.rename.as_ref().is_some_and(|rename| rename.editing);
        if editing {
            let rename = self
                .rename
                .as_mut()
                .expect("editing implies a rename state");
            let field = Rect::from_min_size(row.min, vec2(row.width() - 40.0, row.height()));
            let id = self.id.with("rename");
            let first = !ui.memory(|m| m.has_focus(id));
            let edit = ui.put(
                field,
                TextEdit::singleline(&mut rename.text)
                    .id(id)
                    .font(egui::FontId::proportional(size::TITLE2))
                    .desired_width(field.width()),
            );
            if first && !edit.lost_focus() {
                edit.request_focus();
            }
            if edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                let text = rename.text.trim().to_string();
                rename.editing = false;
                action = DialogAction::Renamed(text);
            }
        } else {
            let title = kit::galley(
                ui,
                self.title,
                size::TITLE2,
                SEMIBOLD,
                theme::text_primary(),
                row.width() - 60.0,
            );
            let at = pos2(row.left(), row.center().y - title.size().y / 2.0);
            let after = at.x + title.size().x + 8.0;
            ui.painter().galley(at, title, theme::text_primary());
            if let Some(rename) = self.rename.as_mut() {
                let pencil =
                    Rect::from_center_size(pos2(after + 8.0, row.center().y), vec2(16.0, 16.0));
                let response = ui.interact(pencil, self.id.with("pencil"), Sense::click());
                let tint = if response.hovered() {
                    theme::text_primary()
                } else {
                    theme::text_secondary()
                };
                icons::paint(ui.painter(), pencil, Icon::Pencil, tint);
                if response.clicked() {
                    rename.editing = true;
                    rename.text = self.title.to_string();
                }
            }
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, PointerButton, RawInput};

    #[derive(Clone, Copy, PartialEq)]
    enum Tab {
        One,
        Two,
    }

    const TABS: [(Tab, &str); 2] = [(Tab::One, "One"), (Tab::Two, "Two")];

    struct Rig {
        ctx: Context,
        state: DialogState<Tab>,
        rename: RenameState,
        blocked: bool,
        tall: bool,
        clock: f64,
    }

    impl Rig {
        fn new() -> Self {
            Self {
                ctx: Context::default(),
                state: DialogState::new(Tab::One),
                rename: RenameState::default(),
                blocked: false,
                tall: true,
                clock: 0.0,
            }
        }

        fn frame(&mut self, events: Vec<Event>) -> DialogAction {
            self.clock += 0.1;
            let input = RawInput {
                events,
                time: Some(self.clock),
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 900.0))),
                ..Default::default()
            };
            let mut action = DialogAction::None;
            let tall = self.tall;
            let mut output = self.ctx.run_ui(input, |ui| {
                action = SettingsDialog {
                    id: Id::unique("test-dialog"),
                    title: "Title",
                    rename: Some(&mut self.rename),
                    tabs: &TABS,
                    width: 400.0,
                    blocked: self.blocked,
                    live: false,
                }
                .show(
                    ui.ctx(),
                    &mut self.state,
                    |ui, tab| {
                        let height = if tab == Tab::One && tall {
                            300.0
                        } else {
                            100.0
                        };
                        ui.allocate_space(vec2(50.0, height));
                    },
                    |_| {},
                );
            });
            output.textures_delta.clear();
            action
        }

        fn settle(&mut self) {
            for _ in 0..8 {
                self.frame(Vec::new());
            }
        }

        fn key(&mut self, key: Key) -> DialogAction {
            let event = |pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            let action = self.frame(vec![event(true), event(false)]);
            self.settle();
            action
        }

        fn click(&mut self, at: egui::Pos2) -> DialogAction {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![button(true), button(false)])
        }

        fn centre_of(&self, id: &str) -> egui::Pos2 {
            self.ctx
                .read_response(Id::unique("test-dialog").with(id))
                .unwrap_or_else(|| panic!("no widget {id}"))
                .rect
                .center()
        }
    }

    /// Pictures of a two-tab dialog in both themes. Run by hand with `DEGENVIEW_GALLERY_DIR` set.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn gallery_of_the_settings_dialog() {
        use crate::ui::render_tests::{Screen, gallery_dir};
        if gallery_dir().is_none() {
            return;
        }
        let _restore = theme::RestoreDefaultTheme;
        for light in [false, true] {
            let mut screen = Screen::new(vec2(520.0, 520.0));
            screen.ctx.set_theme(if light {
                egui::ThemePreference::Light
            } else {
                egui::ThemePreference::Dark
            });
            let mut state = DialogState::new(Tab::One);
            let mut rename = RenameState::default();
            let mut last = None;
            for _ in 0..5 {
                last = Some(screen.run(Vec::new(), |ui| {
                    theme::sync(ui.ctx());
                    SettingsDialog {
                        id: Id::unique("gallery-dialog"),
                        title: "Rectangle",
                        rename: Some(&mut rename),
                        tabs: &TABS,
                        width: 460.0,
                        blocked: false,
                        live: false,
                    }
                    .show(
                        ui.ctx(),
                        &mut state,
                        |ui, _| {
                            let (mut a, mut b) = (true, false);
                            kit::prop_section(ui, "Style");
                            kit::check_row(ui, "Border", &mut a, Some("Tip"));
                            kit::check_row(ui, "Background", &mut b, None);
                        },
                        |ui| {
                            ui.label("Template");
                        },
                    );
                }));
            }
            screen.save(
                if light {
                    "dialog-shell-light"
                } else {
                    "dialog-shell-dark"
                },
                last.expect("ran"),
            );
        }
    }

    #[test]
    fn the_close_button_cancels() {
        let mut rig = Rig::new();
        rig.settle();
        let at = rig.centre_of("close");
        assert_eq!(rig.click(at), DialogAction::Cancel);
    }

    #[test]
    fn escape_cancels_unless_blocked_and_enter_accepts() {
        let mut rig = Rig::new();
        rig.settle();
        rig.blocked = true;
        assert_eq!(rig.key(Key::Escape), DialogAction::None);
        assert_eq!(rig.key(Key::Enter), DialogAction::None);
        rig.blocked = false;
        assert_eq!(rig.key(Key::Enter), DialogAction::Ok);
        assert_eq!(rig.key(Key::Escape), DialogAction::Cancel);
    }

    #[test]
    fn switching_tabs_keeps_the_tallest_page() {
        let mut rig = Rig::new();
        rig.settle();
        let tall = rig.state.page_height;
        assert!(tall >= 300.0, "{tall}");
        rig.state.tab = Tab::Two;
        rig.settle();
        assert_eq!(rig.state.page_height, tall);
    }

    #[test]
    fn rename_commits_on_enter_and_drops_on_escape_without_closing() {
        let mut rig = Rig::new();
        rig.settle();
        let at = rig.centre_of("pencil");
        rig.click(at);
        rig.settle();
        assert!(rig.rename.editing);
        assert_eq!(rig.key(Key::Escape), DialogAction::None);
        assert!(!rig.rename.editing, "Escape leaves the field");
        let at = rig.centre_of("pencil");
        rig.click(at);
        rig.settle();
        rig.rename.text = "Renamed".into();
        assert_eq!(rig.key(Key::Enter), DialogAction::Renamed("Renamed".into()));
        assert!(!rig.rename.editing);
    }
}
