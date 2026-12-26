//! Shows a chat picture large, inside the app: wheel to zoom, drag to move,
//! arrows for the other pictures of the conversation.
use super::chats::small_key;
use super::*;
use eframe::egui::{CursorIcon, Modal};

/// Longest side of a picture in memory; enough for any screen the app runs on.
const SIDE: u32 = 2048;
const DEEPEST: f32 = 8.0;

pub(super) struct Photo {
    /// The message whose picture is shown.
    msg: i64,
    /// `1.0` fits the window.
    zoom: f32,
    pan: Vec2,
}

impl Photo {
    pub(super) fn new(msg: i64) -> Self {
        Self { msg, zoom: 1.0, pan: Vec2::ZERO }
    }

    /// Zooms while the spot under the pointer stays where it is.
    /// `pointer` is measured from the middle of the window.
    fn zoom_to(&mut self, zoom: f32, pointer: Vec2) {
        let zoom = zoom.clamp(1.0, DEEPEST);
        self.pan = pointer - (pointer - self.pan) * (zoom / self.zoom);
        self.zoom = zoom;
    }

    /// Keeps the picture from being dragged out of sight.
    fn hold(&mut self, shown: Vec2, room: Vec2) {
        let max = ((shown - room) / 2.0).max(Vec2::ZERO);
        self.pan = self.pan.clamp(-max, max);
    }
}

impl App {
    pub(super) fn viewer(&mut self, ctx: &egui::Context, thread: &Thread) {
        let Some(mut photo) = self.photo.take() else { return };
        let all: Vec<&Msg> = thread.msgs.iter().filter(|m| m.image.is_some()).collect();
        let Some(at) = all.iter().position(|m| m.id == photo.msg) else {
            self.images.drop_full();
            return;
        };
        let m = all[at];
        let full = m.image.clone().unwrap_or_default();
        let small = small_key(m, &full);
        let large = if full.starts_with("http") { format!("{full}{}", kit::FULL) } else { format!("{small}{}", kit::FULL) };
        let sharp = self.images.get(ctx, &large, SIDE);
        let failed = self.images.failed(&large);
        let tex = sharp.clone().or_else(|| self.images.get(ctx, &small, 640));

        let (mut close, mut step) = (false, 0isize);
        Modal::new(egui::Id::unique("photo")).frame(egui::Frame::NONE).backdrop_color(Color32::from_black_alpha(232)).show(
            ctx,
            |ui| {
                let window = ctx.content_rect();
                let (rect, r) = ui.allocate_exact_size(window.size(), Sense::click_and_drag());
                let room = rect.size() - vec2(32.0, 32.0);
                let mut on_picture = false;
                if let Some(tex) = &tex {
                    let px = tex.resolution_vec2() / ctx.pixels_per_point();
                    // The small version stands in at the size the large one will have.
                    let limit = if sharp.is_some() { 1.0 } else { f32::MAX };
                    let fit = (room.x / px.x).min(room.y / px.y).min(limit);
                    let wheel = ui.input(|i| i.smooth_scroll_delta().y * 0.004 + i.zoom_delta().ln());
                    if let Some(p) = r.hover_pos().filter(|_| wheel != 0.0) {
                        photo.zoom_to(photo.zoom * wheel.exp(), p - rect.center());
                    }
                    if r.double_clicked()
                        && let Some(p) = r.interact_pointer_pos()
                    {
                        photo.zoom_to(if photo.zoom > 1.01 { 1.0 } else { 2.5 }, p - rect.center());
                    }
                    if r.dragged() {
                        photo.pan += r.drag_delta();
                    }
                    let shown = px * fit * photo.zoom;
                    photo.hold(shown, room);
                    let area = Rect::from_center_size(rect.center() + photo.pan, shown);
                    egui::Image::new((tex.id(), shown)).paint_at(ui, area);
                    on_picture = r.hover_pos().is_some_and(|p| area.contains(p));
                    if on_picture && photo.zoom > 1.01 {
                        ui.ctx().set_cursor_icon(if r.dragged() { CursorIcon::Grabbing } else { CursorIcon::Grab });
                    }
                }
                if sharp.is_none() {
                    let text = match (failed, &tex) {
                        (true, _) => t("Couldn't load the picture", "Не вдалося завантажити зображення"),
                        (_, None) => t("Loading…", "Завантаження…"),
                        _ => "",
                    };
                    let at = if tex.is_some() { rect.center_bottom() - vec2(0.0, 28.0) } else { rect.center() };
                    ui.painter().text(at, egui::Align2::CENTER_CENTER, text, regular(14.0), Color32::WHITE);
                }

                let button = |at: egui::Pos2, icon: Icon, tip: &str| {
                    let area = Rect::from_center_size(at, Vec2::splat(36.0));
                    let b = ui.interact(area, ui.scope_id().with(tip), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    // Dark enough to be seen on a white screenshot too.
                    ui.painter().circle_filled(at, 18.0, Color32::from_black_alpha(if b.hovered() { 230 } else { 150 }));
                    kit::icon(ui.painter(), Rect::from_center_size(at, Vec2::splat(20.0)), icon, Color32::WHITE);
                    b.on_hover_text(tip).clicked()
                };
                let top = rect.top() + 28.0;
                close |= button(pos2(rect.right() - 28.0, top), Icon::Close, t("Close", "Закрити"));
                if kit::trusted_host(&full)
                    && button(pos2(rect.right() - 72.0, top), Icon::Globe, t("Open in browser", "Відкрити в браузері"))
                {
                    platform::open_url(&full);
                }
                if at > 0
                    && button(
                        pos2(rect.left() + 28.0, rect.center().y),
                        Icon::Back,
                        t("Previous picture", "Попереднє зображення"),
                    )
                {
                    step = -1;
                }
                if at + 1 < all.len()
                    && button(pos2(rect.right() - 28.0, rect.center().y), Icon::Next, t("Next picture", "Наступне зображення"))
                {
                    step = 1;
                }
                close |= r.clicked() && !on_picture;
            },
        );
        ctx.input_mut(|i| {
            close |= i.consume_key(Modifiers::NONE, Key::Escape);
            step -= isize::from(i.consume_key(Modifiers::NONE, Key::ArrowLeft));
            step += isize::from(i.consume_key(Modifiers::NONE, Key::ArrowRight));
        });
        if close {
            self.images.drop_full();
            return;
        }
        let next = at.saturating_add_signed(step).min(all.len() - 1);
        self.photo = Some(if next == at { photo } else { Photo::new(all[next].id) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooming_keeps_the_spot_under_the_pointer() {
        let mut p = Photo::new(1);
        let pointer = vec2(100.0, -40.0);
        let spot = |p: &Photo| (pointer - p.pan) / p.zoom;
        let before = spot(&p);
        p.zoom_to(3.0, pointer);
        assert!((spot(&p) - before).length() < 0.001 && p.zoom == 3.0);
        p.zoom_to(100.0, pointer);
        assert_eq!(p.zoom, DEEPEST);
        p.zoom_to(0.2, pointer);
        assert_eq!(p.zoom, 1.0);
    }

    #[test]
    fn the_picture_stays_in_sight() {
        let mut p = Photo { msg: 1, zoom: 2.0, pan: vec2(900.0, 900.0) };
        p.hold(vec2(1000.0, 300.0), vec2(600.0, 400.0));
        assert_eq!(p.pan, vec2(200.0, 0.0));
    }
}
