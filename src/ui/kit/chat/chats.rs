//! The title of a chat in a header, with the pull-down under it: a new chat, the saved ones, and
//! what can be done to the open one. The co-pilot and the Pine Studio assistant share it.

use crate::model::copilot::{DEFAULT_TITLE, SessionSummary};
use crate::ui::icons::Icon;
use crate::ui::{icons, kit, theme};
use eframe::egui::{self, Id, Ui};

/// The longest title the header and the menu rows show before an ellipsis.
const SHOWN_TITLE: usize = 32;

/// What the title and its menu show.
pub struct ChatsMenu<'a> {
    /// Names the surface ("copilot" or "ai") in the ids.
    pub prefix: &'a str,
    /// The header word for a chat not saved yet ("Co-pilot").
    pub placeholder: &'a str,
    /// The saved chats, newest first.
    pub chats: &'a [SessionSummary],
    /// The saved chat that is open; none for a draft.
    pub current: Option<&'a SessionSummary>,
    /// Nothing runs, so another chat can be opened or deleted.
    pub idle: bool,
    /// The latest run of the open chat has a log file whose path can be copied.
    pub has_run_log: bool,
}

/// What the person chose in the menu.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChatsAction {
    New,
    /// Open a saved chat.
    Open(String),
    /// Give the open chat a name of the person's choosing.
    Rename(String),
    /// Delete the open chat.
    Delete,
    /// Copy the path of the log of the open chat's latest run.
    CopyRunLogPath,
}

/// The result of drawing the title.
pub struct ChatsTitle {
    pub action: Option<ChatsAction>,
    /// The inline rename field is showing instead of the title.
    pub renaming: bool,
}

fn shown(title: &str) -> String {
    if title.chars().count() <= SHOWN_TITLE {
        return title.to_owned();
    }
    let kept: String = title.chars().take(SHOWN_TITLE - 1).collect();
    format!("{}\u{2026}", kept.trim_end())
}

/// The left part of a chat header: the title (or the rename field) and the chevron with its menu.
/// Draw it in a left-to-right layout.
pub fn chats_title(ui: &mut Ui, menu: &ChatsMenu<'_>) -> ChatsTitle {
    let prefix = menu.prefix;
    let rename_id = menu
        .current
        .map(|current| egui::Id::unique((format!("{prefix}-rename"), &current.id)));
    let edit_id = menu
        .current
        .map(|current| egui::Id::unique((format!("{prefix}-rename-edit"), &current.id)));
    let renaming = rename_id.and_then(|id| ui.data(|data| data.get_temp::<String>(id)));
    let mut action = None;
    if let (Some(mut text), Some(rename_id), Some(edit_id)) = (renaming, rename_id, edit_id) {
        let edit = ui.add(
            egui::TextEdit::singleline(&mut text)
                .id(edit_id)
                .desired_width((ui.available_width() - 12.0).max(80.0))
                .char_limit(80)
                .hint_text("Name this chat"),
        );
        if edit.lost_focus() {
            if ui.input(|input| input.key_pressed(egui::Key::Enter)) && !text.trim().is_empty() {
                action = Some(ChatsAction::Rename(text));
            }
            ui.data_mut(|data| data.remove::<String>(rename_id));
        } else {
            ui.data_mut(|data| data.insert_temp(rename_id, text));
        }
        return ChatsTitle {
            action,
            renaming: true,
        };
    }
    let title = menu
        .current
        .map_or(menu.placeholder, |current| &current.title);
    ui.label(kit::text(
        shown(title),
        kit::size::HEADLINE,
        kit::SEMIBOLD,
        theme::text_primary(),
    ));
    let chevron = icons::button(
        ui,
        Icon::ChevronDown,
        20.0,
        theme::text_secondary(),
        "Chats",
    );
    // Where the chevron is, for the gallery to click it.
    ui.data_mut(|data| {
        data.insert_temp(Id::unique(format!("{prefix}-chats-chevron")), chevron.rect);
    });
    chats_menu(ui, &chevron, menu, rename_id.zip(edit_id), &mut action);
    ChatsTitle {
        action,
        renaming: false,
    }
}

/// The pull-down under the title: a new chat, the saved ones, and what can be done to the open
/// one. While a request runs the rows are there but cannot be used, since switching would drop it.
fn chats_menu(
    ui: &mut Ui,
    anchor: &egui::Response,
    menu: &ChatsMenu<'_>,
    rename: Option<(egui::Id, egui::Id)>,
    action: &mut Option<ChatsAction>,
) {
    let titles: Vec<String> = menu.chats.iter().map(|s| shown(&s.title)).collect();
    let mut labels: Vec<&str> = vec!["New chat", "Rename", "Delete chat", "Copy run log path"];
    labels.extend(titles.iter().map(String::as_str));
    kit::fitted_menu(ui, anchor, egui::RectAlign::BOTTOM_START, &labels, |ui| {
        let idle = menu.idle;
        if kit::menu_item(ui, Icon::Plus, "New chat", idle, false) {
            *action = Some(ChatsAction::New);
            ui.close();
        }
        if !menu.chats.is_empty() {
            kit::menu_separator(ui);
        }
        for (chat, title) in menu.chats.iter().zip(&titles) {
            let open = menu.current.is_some_and(|current| current.id == chat.id);
            let row = kit::menu_row(
                ui,
                kit::MenuRow {
                    checked: open,
                    enabled: idle,
                    ..kit::MenuRow::new(title)
                },
            );
            if row.clicked() {
                if !open {
                    *action = Some(ChatsAction::Open(chat.id.clone()));
                }
                ui.close();
            }
        }
        if let Some(current) = menu.current {
            kit::menu_separator(ui);
            if kit::menu_item(ui, Icon::Pencil, "Rename", true, false) {
                if let Some((rename_id, edit_id)) = rename {
                    let start = if current.title == DEFAULT_TITLE {
                        String::new()
                    } else {
                        current.title.clone()
                    };
                    ui.data_mut(|data| data.insert_temp(rename_id, start));
                    ui.memory_mut(|memory| memory.request_focus(edit_id));
                }
                ui.close();
            }
            if menu.has_run_log
                && kit::menu_item(ui, Icon::CopyDoc, "Copy run log path", true, false)
            {
                *action = Some(ChatsAction::CopyRunLogPath);
                ui.close();
            }
            if kit::menu_item(ui, Icon::Trash, "Delete chat", idle, true) {
                *action = Some(ChatsAction::Delete);
                ui.close();
            }
        }
    });
}
