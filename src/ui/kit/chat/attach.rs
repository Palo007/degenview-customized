//! The attachment tray of a chat composer: paperclip button, drag-and-drop, paste, and the
//! thumbnail chips over the text box. Shared by the chart Copilot and the Pine Studio assistant.
//!
//! CONTRACT: the public items and their signatures are fixed (both composers call them). Private
//! fields and helpers may be added freely.

use crate::service::work_queue::{self, Pending};

use eframe::egui::{
    self, Align2, Context, CursorIcon, Id, Key, LayerId, Order, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, load::SizedTexture,
};

use crate::i18n::tr;
use crate::model::attachment::{Attachment, MAX_PER_MESSAGE, MAX_READ_BYTES};
use crate::service::annotation::ingest;
use crate::service::attachment::prepare;
use crate::ui::icons::{self, Icon};
use crate::ui::theme;

/// What a worker thread found.
enum Outcome {
    Added(Attachment),
    Failed(String),
    /// Nothing to add: the picker was cancelled, or the clipboard held no picture.
    Nothing,
}

/// The images waiting to be sent with the next message, and the work that is adding one.
#[derive(Default)]
pub struct Tray {
    pub items: Vec<Attachment>,
    /// The last refusal (too big, wrong type, too many), shown under the chips.
    pub error: Option<String>,
    /// Pictures being read or prepared on the workers; read once per frame in `intake`.
    jobs: Vec<Pending<Outcome>>,
    /// The paste keys were held last frame: one press pastes once, however long it is held.
    paste_held: bool,
}

impl Tray {
    /// The paperclip button. Opens the file picker on a worker thread.
    pub fn button(&mut self, ui: &mut Ui, enabled: bool) -> Response {
        let color = if enabled {
            theme::text_secondary()
        } else {
            theme::text_tertiary()
        };
        let response = ui
            .add_enabled_ui(enabled, |ui| {
                icons::button(ui, Icon::ImageTool, 24.0, color, tr!("Attach image"))
            })
            .inner;
        if enabled && response.clicked() && self.has_room(ui.ctx()) {
            let prompt = tr!("Attach image").to_string();
            self.start(
                ui.ctx(),
                move || match crate::service::system::file_dialog::choose_image(&prompt) {
                    Ok(Some(path)) => from_file(&path),
                    Ok(None) => Outcome::Nothing,
                    Err(error) => Outcome::Failed(error),
                },
            );
        }
        response
    }

    /// The chips row (thumbnail, name, x) and the error line. Draws nothing when empty.
    pub fn chips(&mut self, ui: &mut Ui) {
        if self.items.is_empty() && self.error.is_none() && self.jobs.is_empty() {
            return;
        }
        let mut remove = None;
        if !self.items.is_empty() || !self.jobs.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (index, item) in self.items.iter().enumerate() {
                    ui.horizontal(|ui| {
                        thumbnail(ui, item, CHIP_SIDE);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(short_name(&item.meta.name))
                                    .small()
                                    .color(theme::text_secondary()),
                            )
                            .on_hover_text(&item.meta.name);
                            let x = ui.add(
                                egui::Button::new(
                                    RichText::new("x").small().color(theme::text_secondary()),
                                )
                                .frame(false),
                            );
                            if x.on_hover_text(tr!("Remove image")).clicked() {
                                remove = Some(index);
                            }
                        });
                    });
                    ui.add_space(6.0);
                }
                if !self.jobs.is_empty() {
                    ui.spinner();
                }
            });
        }
        if let Some(index) = remove {
            self.items.remove(index);
            self.error = None;
        }
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).small().color(theme::DOWN));
        }
    }

    /// Call once per frame: takes files dropped on `area`, an image pasted with Ctrl/Cmd+V while
    /// `composer_focused`, and finished worker results. Draws the drop outline over `area`
    /// while files hover it.
    pub fn intake(&mut self, ctx: &Context, area: Rect, composer_focused: bool) {
        self.collect();
        remember_drop_area(ctx, area);
        let pointer = ctx.input(|input| input.pointer.hover_pos().or(input.pointer.latest_pos()));
        let over_area = pointer.is_some_and(|pos| area.contains(pos));

        if over_area && ctx.input(|input| !input.raw.hovered_files.is_empty()) {
            ctx.layer_painter(LayerId::new(
                Order::Foreground,
                Id::unique("attach_drop_outline"),
            ))
            .rect_stroke(
                area,
                6.0,
                Stroke::new(2.0, theme::ACCENT),
                StrokeKind::Inside,
            );
        }

        if over_area {
            let dropped = ctx.input(|input| input.raw.dropped_files.clone());
            for file in dropped {
                if !self.has_room(ctx) {
                    break;
                }
                let path = file.path().to_path_buf();
                self.start(ctx, move || from_file(&path));
            }
        }

        // An image-only clipboard (a screenshot) gives egui no paste event and no key event, so
        // the keys are also asked of the system. When the clipboard has text, the text box
        // pastes it and no picture is looked for.
        let window_focused = ctx.input(|input| input.focused);
        let held = composer_focused && window_focused && crate::native_bridge::paste_keys_down();
        let key = composer_focused
            && ctx.input(|input| input.key_pressed(Key::V) && input.modifiers.command);
        let text_pasted = ctx.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Paste(_)))
        });
        let paste = (key || (held && !self.paste_held)) && !text_pasted && self.has_room(ctx);
        self.paste_held = held;
        if paste {
            self.start(ctx, || match crate::native_bridge::clipboard_picture() {
                Some(bytes) => from_bytes(&bytes, "Pasted image"),
                None => Outcome::Nothing,
            });
        }

        if !self.jobs.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// The images to send; the tray is empty after.
    pub fn take(&mut self) -> Vec<Attachment> {
        self.error = None;
        std::mem::take(&mut self.items)
    }

    /// Puts images back (a rewound message).
    pub fn restore(&mut self, items: Vec<Attachment>) {
        self.items = items;
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// An image is still being read or prepared.
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// Whether one more image fits; says so under the chips when not.
    fn has_room(&mut self, ctx: &Context) -> bool {
        if self.items.len() + self.jobs.len() >= MAX_PER_MESSAGE {
            self.error = Some(tr!("Too many images for one message.").to_string());
            ctx.request_repaint();
            return false;
        }
        true
    }

    fn start(&mut self, ctx: &Context, job: impl FnOnce() -> Outcome + Send + 'static) {
        self.jobs.push(work_queue::start(Some(ctx.into()), job));
    }

    /// Takes in what the workers finished.
    fn collect(&mut self) {
        let mut done = Vec::new();
        self.jobs.retain_mut(|job| {
            if let Some(outcome) =
                job.poll_or(|| Outcome::Failed(tr!("That picture could not be read.").to_string()))
            {
                done.push(outcome);
            }
            job.is_pending()
        });
        for outcome in done {
            match outcome {
                Outcome::Added(item) => self.add(item),
                Outcome::Failed(error) => self.error = Some(error),
                Outcome::Nothing => {}
            }
        }
    }

    fn add(&mut self, item: Attachment) {
        if self.items.iter().any(|have| have.meta.id == item.meta.id) {
            return;
        }
        if self.items.len() >= MAX_PER_MESSAGE {
            self.error = Some(tr!("Too many images for one message.").to_string());
            return;
        }
        self.error = None;
        self.items.push(item);
    }
}

const CHIP_SIDE: f32 = 48.0;

fn from_file(path: &std::path::Path) -> Outcome {
    use std::io::Read;
    let read = std::fs::File::open(path).and_then(|file| {
        let mut bytes = Vec::new();
        file.take(MAX_READ_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    });
    let Ok(bytes) = read else {
        return Outcome::Failed(tr!("That picture could not be read.").to_string());
    };
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    from_bytes(&bytes, name)
}

fn from_bytes(bytes: &[u8], name: &str) -> Outcome {
    match prepare(bytes, name) {
        Ok(item) => Outcome::Added(item),
        Err(error) => Outcome::Failed(error.to_string()),
    }
}

/// A file name short enough for a chip: long ones keep their start and end with a dot dot dot.
fn short_name(name: &str) -> String {
    const LIMIT: usize = 14;
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= LIMIT {
        return name.to_string();
    }
    let head: String = chars[..8].iter().collect();
    let tail: String = chars[chars.len() - 5..].iter().collect();
    format!("{head}…{tail}")
}

/// The size of a `width` by `height` picture fitted into a square of `side` points.
fn fitted(width: u32, height: u32, side: f32) -> Vec2 {
    let (width, height) = (width.max(1) as f32, height.max(1) as f32);
    let scale = side / width.max(height);
    Vec2::new(width * scale, height * scale)
}

/// The picture as a texture, uploaded once per attachment and kept in egui's memory.
fn texture(ctx: &Context, attachment: &Attachment) -> Option<TextureHandle> {
    let id = Id::unique(("attach_texture", &attachment.meta.id));
    if let Some(handle) = ctx.data(|data| data.get_temp::<TextureHandle>(id)) {
        return Some(handle);
    }
    let pixels = ingest::pixels(&attachment.bytes)?;
    let handle = ctx.load_texture(
        format!("attachment-{}", attachment.meta.id),
        pixels,
        TextureOptions::LINEAR,
    );
    ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
    Some(handle)
}

/// The drop areas the trays drew this pass and the one before, so the chart can leave a drop on
/// a composer alone whatever order the two run in.
fn remember_drop_area(ctx: &Context, area: Rect) {
    let pass = ctx.cumulative_pass_nr();
    let id = Id::unique("attach_drop_areas");
    ctx.data_mut(|data| {
        let areas: &mut Vec<(u64, Rect)> = data.get_temp_mut_or_default(id);
        areas.retain(|(seen, _)| seen + 1 >= pass);
        areas.push((pass, area));
    });
}

/// Whether the pointer is over a chat composer's drop area: a drop there is the composer's.
pub fn pointer_over_drop_area(ctx: &Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let Some(pos) = ctx.input(|input| input.pointer.hover_pos().or(input.pointer.latest_pos()))
    else {
        return false;
    };
    ctx.data(|data| {
        data.get_temp::<Vec<(u64, Rect)>>(Id::unique("attach_drop_areas"))
            .is_some_and(|areas| {
                areas
                    .iter()
                    .any(|(seen, area)| seen + 2 >= pass && area.contains(pos))
            })
    })
}

/// A thumbnail of `attachment`, at most `max_side` points on its long side. Click: a larger view.
/// Used by both transcripts for images in sent messages.
pub fn thumbnail(ui: &mut Ui, attachment: &Attachment, max_side: f32) -> Response {
    let ctx = ui.ctx().clone();
    let size = fitted(attachment.meta.width, attachment.meta.height, max_side);
    let response = match texture(&ctx, attachment) {
        Some(handle) => ui.add(
            egui::Image::new(SizedTexture::new(handle.id(), size))
                .corner_radius(4.0)
                .sense(Sense::click()),
        ),
        None => {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(max_side), Sense::click());
            ui.painter().rect_stroke(
                rect,
                4.0,
                Stroke::new(1.0, theme::border()),
                StrokeKind::Inside,
            );
            icons::paint(
                ui.painter(),
                rect.shrink(max_side * 0.25),
                Icon::ImageTool,
                theme::text_tertiary(),
            );
            response
        }
    };
    let response = response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(&attachment.meta.name);
    let open = Id::unique("attach_viewer_open");
    if response.clicked() {
        ctx.data_mut(|data| data.insert_temp(open, attachment.meta.id.clone()));
    }
    if ctx.data(|data| data.get_temp::<String>(open)).as_deref()
        == Some(attachment.meta.id.as_str())
    {
        viewer(&ctx, attachment);
    }
    response
}

/// The larger view: the picture fitted to 80% of the window over a dimmed backdrop. A click or
/// Esc closes it.
fn viewer(ctx: &Context, attachment: &Attachment) {
    // The same picture can be on screen twice (tray and transcript): draw the view once a pass.
    let drawn = Id::unique("attach_viewer_pass");
    let pass = ctx.cumulative_pass_nr();
    if ctx.data(|data| data.get_temp::<u64>(drawn)) == Some(pass) {
        return;
    }
    ctx.data_mut(|data| data.insert_temp(drawn, pass));

    let screen = ctx.content_rect();
    let mut close = ctx.input(|input| input.key_pressed(Key::Escape));
    egui::Area::new(Id::unique("attach_viewer_area"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, theme::with_alpha(egui::Color32::BLACK, 0.7));
            let fit = Vec2::new(rect.width() * 0.8, rect.height() * 0.8);
            let natural = Vec2::new(
                attachment.meta.width.max(1) as f32,
                attachment.meta.height.max(1) as f32,
            );
            // Never blown up past twice its size: a small picture stays small.
            let scale = (fit.x / natural.x).min(fit.y / natural.y).min(2.0);
            let image = Rect::from_center_size(rect.center(), natural * scale);
            match texture(ctx, attachment) {
                Some(handle) => {
                    egui::Image::new(SizedTexture::new(handle.id(), image.size()))
                        .paint_at(ui, image);
                }
                None => {
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        &attachment.meta.name,
                        egui::FontId::proportional(14.0),
                        theme::text_primary(),
                    );
                }
            }
            close |= response.clicked();
        });
    if close {
        ctx.data_mut(|data| data.remove::<String>(Id::unique("attach_viewer_open")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::attachment::AttachmentRef;
    use std::sync::Arc;

    fn item(id: &str) -> Attachment {
        Attachment {
            meta: AttachmentRef {
                id: id.to_string(),
                media_type: "image/png".to_string(),
                name: "a.png".to_string(),
                width: 10,
                height: 10,
            },
            bytes: Arc::from(vec![1u8, 2, 3]),
        }
    }

    #[test]
    fn a_short_name_is_kept_and_a_long_one_is_shortened() {
        assert_eq!(short_name("chart.png"), "chart.png");
        let long = short_name("a-very-long-screenshot-name.png");
        assert!(long.chars().count() <= 14, "{long}");
        assert!(long.ends_with("e.png"), "{long}");
    }

    #[test]
    fn a_picture_is_fitted_by_its_long_side() {
        assert_eq!(fitted(200, 100, 48.0), Vec2::new(48.0, 24.0));
        assert_eq!(fitted(100, 200, 48.0), Vec2::new(24.0, 48.0));
        assert_eq!(
            fitted(0, 0, 48.0),
            Vec2::new(48.0, 48.0).min(Vec2::new(48.0, 48.0))
        );
    }

    #[test]
    fn the_tray_takes_at_most_the_limit_and_skips_a_repeat() {
        let mut tray = Tray::default();
        tray.add(item("a"));
        tray.add(item("a"));
        assert_eq!(tray.items.len(), 1);
        for id in ["b", "c", "d", "e"] {
            tray.add(item(id));
        }
        assert_eq!(tray.items.len(), MAX_PER_MESSAGE);
        assert!(tray.error.is_some());
    }

    #[test]
    fn taking_empties_the_tray_and_clears_the_error() {
        let mut tray = Tray::default();
        tray.add(item("a"));
        tray.error = Some("x".to_string());
        assert_eq!(tray.take().len(), 1);
        assert!(tray.is_empty() && tray.error.is_none());
    }

    #[test]
    fn a_finished_worker_puts_its_picture_in_the_tray() {
        let mut tray = Tray::default();
        tray.jobs
            .push(work_queue::start(None, || Outcome::Added(item("a"))));
        tray.jobs.push(work_queue::start(None, || {
            Outcome::Failed("no".to_string())
        }));
        assert!(tray.busy());
        let started = std::time::Instant::now();
        while tray.busy() && started.elapsed() < std::time::Duration::from_secs(10) {
            tray.collect();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!tray.busy());
        assert_eq!(tray.items.len(), 1);
        assert_eq!(tray.error.as_deref(), Some("no"));
    }

    #[test]
    fn a_file_that_is_not_a_picture_is_refused_with_a_message() {
        match from_bytes(b"plain text", "x.txt") {
            Outcome::Failed(text) => assert!(!text.is_empty()),
            _ => panic!("expected a refusal"),
        }
    }
}
