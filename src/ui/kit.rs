//! Drawing helpers: palette, icons, small widgets and the image cache.
use crate::theme::{Pattern, Rgb, Theme};
use eframe::egui::{
    self, Align2, Color32, ColorImage, Context, CornerRadius, FontFamily, FontId, Galley, Mesh, Painter, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

pub fn c(v: Rgb) -> Color32 {
    Color32::from_rgb(v.0, v.1, v.2)
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Fixed meanings, so they stay the same in every theme.
pub fn good(t: &Theme) -> Color32 {
    if t.dark() { Color32::from_rgb(0x5f, 0xd0, 0x8a) } else { Color32::from_rgb(0x1a, 0x7f, 0x45) }
}

pub fn bad(t: &Theme) -> Color32 {
    if t.dark() { Color32::from_rgb(0xff, 0x7d, 0x7d) } else { Color32::from_rgb(0xb9, 0x24, 0x2e) }
}

/// The color of rating stars.
pub fn star(t: &Theme) -> Color32 {
    if t.dark() { Color32::from_rgb(0xff, 0xc2, 0x4a) } else { Color32::from_rgb(0xc9, 0x7a, 0x00) }
}

pub fn install_fonts(ctx: &Context, mono: bool) {
    let mut f = egui::FontDefinitions::default();
    let fallback = f.families[&FontFamily::Proportional].clone();
    for (name, bytes) in [
        ("inter", &include_bytes!("../../assets/Inter-Regular.ttf")[..]),
        ("inter-bold", &include_bytes!("../../assets/Inter-Bold.ttf")[..]),
    ] {
        f.font_data.insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
    }
    let code = f.families[&FontFamily::Monospace].clone();
    let family = |first: &str| {
        let mut v = if mono { code.clone() } else { vec![first.to_owned()] };
        v.extend(fallback.iter().cloned());
        v
    };
    f.families.insert(FontFamily::Proportional, family("inter"));
    f.families.insert(FontFamily::Name("bold".into()), family("inter-bold"));
    ctx.set_fonts(f);
}

pub fn round(t: &Theme) -> CornerRadius {
    CornerRadius::same(t.radius.round() as u8)
}

/// Makes egui's own widgets follow the theme.
pub fn apply(ctx: &Context, t: &Theme) {
    ctx.set_zoom_factor(t.scale);
    let kind = if t.dark() { egui::Theme::Dark } else { egui::Theme::Light };
    ctx.set_theme(kind);
    ctx.all_styles_mut(|s| {
        let (text, muted, raised, line, accent) = (c(t.text), c(t.muted), c(t.raised), c(t.line), c(t.accent));
        s.animation_time = if t.motion { 0.08 } else { 0.0 };
        let v = &mut s.visuals;
        v.dark_mode = t.dark();
        v.panel_fill = c(t.panel);
        v.window_fill = c(t.panel);
        v.window_stroke = Stroke::new(1.0, line);
        v.window_corner_radius = round(t);
        v.menu_corner_radius = round(t);
        v.popup_shadow = egui::Shadow { offset: [0, 3], blur: 8, spread: 0, color: Color32::from_black_alpha(70) };
        v.window_shadow = v.popup_shadow;
        v.extreme_bg_color = c(t.base);
        v.text_edit_bg_color = Some(c(t.base));
        v.faint_bg_color = raised;
        v.hyperlink_color = accent;
        v.selection.bg_fill = accent.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, text);
        v.text_cursor.stroke = Stroke::new(1.5, text);
        v.weak_text_color = Some(muted);
        v.slider_trailing_fill = true;
        for (w, fill, edge) in [
            (&mut v.widgets.noninteractive, c(t.panel), line),
            (&mut v.widgets.inactive, raised, line),
            (&mut v.widgets.hovered, c(t.raised.mix(t.text, 0.08)), muted),
            (&mut v.widgets.active, c(t.raised.mix(t.text, 0.14)), text),
            (&mut v.widgets.open, raised, muted),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, edge);
            w.fg_stroke = Stroke::new(1.0, text);
            w.corner_radius = round(t);
            w.expansion = 0.0;
        }
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 4.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.icon_width = 17.0;
        s.spacing.icon_spacing = 8.0;
        s.spacing.slider_width = 160.0;
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        for (style, font) in &mut s.text_styles {
            font.size = match style {
                egui::TextStyle::Small => 12.0,
                egui::TextStyle::Heading => 16.0,
                _ => 14.0,
            };
        }
    });
}

/// A one-pixel raised (or sunken) edge for themes that want it.
pub fn bevel(p: &Painter, rect: Rect, t: &Theme, raised: bool) {
    if !t.bevel {
        return;
    }
    let r = rect.shrink(0.5);
    let (light, dark) = (c(t.raised.mix(t.text, 0.28)), c(t.line));
    let (a, b) = if raised { (light, dark) } else { (dark, light) };
    p.line_segment([r.left_bottom(), r.left_top()], Stroke::new(1.0, a));
    p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, a));
    p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, b));
    p.line_segment([r.right_bottom(), r.left_bottom()], Stroke::new(1.0, b));
}

// ---- text ----

/// One line, cut with an ellipsis if it does not fit.
pub fn one_line(p: &Painter, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let text: String = text.chars().take(200).map(|c| if c == '\n' { ' ' } else { c }).collect();
    let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(8.0));
    p.layout_job(job)
}

/// A page title, big and bold like the site's.
pub fn heading(ui: &mut Ui, t: &Theme, text: &str) {
    ui.label(egui::RichText::new(text).font(bold(24.0)).color(c(t.text)));
}

pub fn muted(ui: &mut Ui, t: &Theme, text: &str) -> Response {
    ui.add(egui::Label::new(egui::RichText::new(text).size(13.0).color(c(t.muted))).wrap())
}

// ---- icons ----

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Clip,
    Bell,
    BellOff,
    Globe,
    Refresh,
    Close,
    Play,
    Check,
    Download,
    Pin,
    Note,
    Back,
    Next,
    Copy,
    Trash,
    Undo,
}

/// Icons are strokes on a 24-unit grid.
pub fn icon(p: &Painter, rect: Rect, which: Icon, color: Color32) {
    let k = rect.width() / 24.0;
    let at = |x: f32, y: f32| rect.min + vec2(x, y) * k;
    let s = Stroke::new((1.7 * k).max(1.2), color);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| at(x, y)).collect(), s));
    };
    let closed = |pts: &[(f32, f32)]| {
        p.add(Shape::closed_line(pts.iter().map(|&(x, y)| at(x, y)).collect(), s));
    };
    let ring = |x: f32, y: f32, r: f32| {
        p.circle_stroke(at(x, y), r * k, s);
    };
    let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| {
        let pts = (0..=20)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / 20.0).to_radians();
                at(x + r * a.cos(), y + r * a.sin())
            })
            .collect();
        p.add(Shape::line(pts, s));
    };
    let frame = |x: f32, y: f32, w: f32, h: f32, r: f32| {
        let rc = Rect::from_min_size(at(x, y), vec2(w, h) * k);
        p.rect_stroke(rc, CornerRadius::same((r * k) as u8), s, StrokeKind::Middle);
    };
    match which {
        Icon::Clip => {
            frame(3.5, 5.0, 17.0, 14.0, 2.5);
            ring(8.5, 9.8, 1.5);
            line(&[(4.0, 17.5), (10.0, 13.0), (13.0, 15.4), (16.2, 11.8), (20.2, 15.8)]);
        }
        Icon::Bell | Icon::BellOff => {
            arc(12.0, 10.0, 5.5, 180.0, 360.0);
            line(&[(6.5, 10.0), (6.5, 14.5), (4.8, 17.0), (19.2, 17.0), (17.5, 14.5), (17.5, 10.0)]);
            arc(12.0, 18.2, 2.2, 20.0, 160.0);
            if which == Icon::BellOff {
                line(&[(4.0, 4.0), (20.0, 20.5)]);
            }
        }
        Icon::Globe => {
            ring(12.0, 12.0, 8.3);
            line(&[(3.7, 12.0), (20.3, 12.0)]);
            arc(17.5, 12.0, 9.95, 123.5, 236.5);
            arc(6.5, 12.0, 9.95, -56.5, 56.5);
        }
        Icon::Refresh => {
            arc(12.0, 12.0, 7.5, -50.0, 235.0);
            line(&[(12.6, 5.9), (17.0, 6.1), (17.6, 1.9)]);
        }
        Icon::Close => {
            line(&[(6.0, 6.0), (18.0, 18.0)]);
            line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        Icon::Play => closed(&[(8.0, 5.0), (19.0, 12.0), (8.0, 19.0)]),
        Icon::Check => line(&[(5.0, 12.8), (10.0, 17.5), (19.0, 7.0)]),
        Icon::Back => line(&[(15.0, 5.0), (8.0, 12.0), (15.0, 19.0)]),
        Icon::Next => line(&[(9.0, 5.0), (16.0, 12.0), (9.0, 19.0)]),
        Icon::Copy => {
            frame(8.5, 8.5, 11.5, 11.5, 2.2);
            line(&[(15.5, 5.4), (15.5, 4.0), (4.0, 4.0), (4.0, 15.5), (5.4, 15.5)]);
        }
        Icon::Trash => {
            line(&[(4.5, 6.5), (19.5, 6.5)]);
            line(&[(9.0, 6.5), (9.0, 3.8), (15.0, 3.8), (15.0, 6.5)]);
            line(&[(6.3, 6.5), (7.2, 20.0), (16.8, 20.0), (17.7, 6.5)]);
            line(&[(10.2, 10.0), (10.2, 16.5)]);
            line(&[(13.8, 10.0), (13.8, 16.5)]);
        }
        Icon::Undo => {
            line(&[(8.5, 4.5), (4.5, 8.5), (8.5, 12.5)]);
            line(&[(4.5, 8.5), (14.0, 8.5)]);
            arc(14.0, 13.5, 5.0, -90.0, 90.0);
            line(&[(14.0, 18.5), (8.0, 18.5)]);
        }
        Icon::Pin => {
            closed(&[(9.0, 4.0), (15.0, 4.0), (14.4, 10.0), (17.5, 14.0), (6.5, 14.0), (9.6, 10.0)]);
            line(&[(12.0, 14.0), (12.0, 20.5)]);
        }
        Icon::Note => {
            line(&[(19.0, 11.0), (19.0, 20.0), (5.0, 20.0), (5.0, 5.0), (13.0, 5.0)]);
            line(&[(10.0, 14.6), (10.6, 11.6), (18.0, 4.2), (20.4, 6.6), (13.0, 14.0), (10.0, 14.6)]);
        }
        Icon::Download => {
            line(&[(12.0, 4.0), (12.0, 15.0)]);
            line(&[(7.2, 10.4), (12.0, 15.0), (16.8, 10.4)]);
            line(&[(5.0, 20.0), (19.0, 20.0)]);
        }
    }
}

// ---- widgets ----

pub fn icon_button(ui: &mut Ui, t: &Theme, which: Icon, tip: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let hot = r.hovered() || r.has_focus();
    if hot {
        ui.painter().rect_filled(rect, round(t), c(t.raised));
        bevel(ui.painter(), rect, t, !r.is_pointer_button_down_on());
    }
    let color = c(if hot { t.text } else { t.muted });
    icon(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(18.0)), which, color);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    r.on_hover_text(tip)
}

/// A text button. `main` is for the one action a page is about.
pub fn button(ui: &mut Ui, t: &Theme, text: &str, main: bool) -> Response {
    let enabled = ui.is_enabled();
    let ink = match (enabled, main) {
        (false, _) => t.muted,
        (_, true) => t.accent.ink(),
        _ => t.accent,
    };
    let g = ui.painter().layout_no_wrap(text.to_owned(), bold(13.0), c(ink));
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 28.0, 32.0), Sense::click());
    let base = match (enabled, main) {
        (false, _) => t.raised,
        (_, true) => t.accent,
        _ => t.panel,
    };
    let lift = if r.is_pointer_button_down_on() {
        0.02
    } else if r.hovered() {
        0.12
    } else {
        0.0
    };
    let fill = c(base.mix(t.text, lift));
    let edge = if r.has_focus() {
        c(t.text)
    } else if main {
        fill
    } else {
        c(t.line)
    };
    ui.painter().rect(rect, round(t), fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    bevel(ui.painter(), rect, t, !r.is_pointer_button_down_on());
    ui.painter().galley(rect.center() - g.size() / 2.0, g, c(ink));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    r
}

/// A checkbox with an optional explanation under its label.
pub fn check(ui: &mut Ui, t: &Theme, on: &mut bool, label: &str, note: &str) -> Response {
    let width = ui.available_width().min(620.0);
    let g = ui.painter().layout(label.to_owned(), regular(14.0), c(t.text), width - 28.0);
    let n = (!note.is_empty()).then(|| ui.painter().layout(note.to_owned(), regular(13.0), c(t.muted), width - 28.0));
    let h = g.size().y + n.as_ref().map_or(0.0, |n| n.size().y + 1.0);
    let (rect, mut r) = ui.allocate_exact_size(vec2(width, h.max(20.0) + 4.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let box_ = Rect::from_min_size(rect.min + vec2(0.0, 3.0), Vec2::splat(17.0));
    let p = ui.painter();
    let fill = if *on { t.accent } else { t.base };
    let edge = if r.hovered() || r.has_focus() {
        t.text
    } else if *on {
        t.accent
    } else {
        t.muted
    };
    p.rect(box_, CornerRadius::same(t.radius.min(4.0) as u8), c(fill), Stroke::new(1.0, c(edge)), StrokeKind::Inside);
    bevel(p, box_, t, false);
    if *on {
        icon(p, box_, Icon::Check, c(t.accent.ink()));
    }
    let x = rect.left() + 26.0;
    let y = rect.top() + 2.0;
    let gh = g.size().y;
    p.galley(pos2(x, y), g, c(t.text));
    if let Some(n) = n {
        p.galley(pos2(x, y + gh + 1.0), n, c(t.muted));
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, label));
    r
}

/// Joined switches: the chosen one is filled, as on funpay.com.
pub fn choices<T: PartialEq + Copy>(ui: &mut Ui, t: &Theme, value: &mut T, items: &[(T, &str)]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let r = t.radius.min(14.0).round() as u8;
        for (i, (v, label)) in items.iter().enumerate() {
            let on = *value == *v;
            let ink = if on { t.accent.ink() } else { t.accent };
            let g = ui.painter().layout_no_wrap((*label).to_owned(), bold(13.0), c(ink));
            let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 22.0, 30.0), Sense::click());
            let (first, last) = (i == 0, i + 1 == items.len());
            let shape = CornerRadius {
                nw: if first { r } else { 0 },
                sw: if first { r } else { 0 },
                ne: if last { r } else { 0 },
                se: if last { r } else { 0 },
            };
            let hot = resp.hovered() || resp.has_focus();
            let fill = if on {
                t.accent
            } else if hot {
                t.raised.mix(t.text, 0.08)
            } else {
                t.raised
            };
            ui.painter().rect_filled(rect, shape, c(fill));
            bevel(ui.painter(), rect, t, !on);
            ui.painter().galley(rect.center() - g.size() / 2.0, g, c(ink));
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, *label));
            if resp.clicked() && !on {
                *value = *v;
                changed = true;
            }
        }
    });
    changed
}

/// The look of a dialog in the middle of the window.
pub fn dialog(t: &Theme) -> egui::Frame {
    egui::Frame::NONE.fill(c(t.panel)).stroke(Stroke::new(1.0, c(t.line))).corner_radius(round(t)).inner_margin(18.0)
}

/// A titled part of a page, separated by a hairline and space only.
pub fn section(ui: &mut Ui, t: &Theme, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(14.0);
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(line, CornerRadius::ZERO, c(t.line));
    ui.add_space(10.0);
    if !title.is_empty() {
        ui.label(egui::RichText::new(title).font(bold(14.5)).color(c(t.text)));
        ui.add_space(2.0);
    }
    add(ui);
}

/// A label in a fixed column with its control right next to it.
pub fn row<R>(ui: &mut Ui, t: &Theme, label: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(222.0, 28.0), Sense::hover());
        let g = one_line(ui.painter(), label, regular(14.0), c(t.text), 214.0);
        ui.painter().galley(pos2(rect.left(), rect.center().y - g.size().y / 2.0), g, c(t.text));
        control(ui)
    })
    .inner
}

pub fn field(ui: &mut Ui, t: &Theme, text: &mut String, hint: &str, width: f32) -> Response {
    let edit = egui::TextEdit::singleline(text)
        .hint_text(egui::RichText::new(hint).color(c(t.muted)))
        .font(regular(14.0))
        .margin(vec2(10.0, 7.0))
        .desired_width(width);
    let r = ui.add(edit);
    bevel(ui.painter(), r.rect, t, false);
    edit_menu(&r);
    r
}

/// Pastes the clipboard into a text field, as if Ctrl+V was pressed in it.
pub fn paste_into(ctx: &Context, field: egui::Id) {
    ctx.memory_mut(|m| m.request_focus(field));
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    ctx.request_repaint();
}

/// The right-click menu every text field should have.
pub fn edit_menu(r: &Response) {
    use crate::i18n::t;
    use egui::ViewportCommand::{RequestCopy, RequestCut};
    r.context_menu(|ui| {
        for (label, cmd) in [(t("Cut", "Вирізати"), RequestCut), (t("Copy", "Копіювати"), RequestCopy)] {
            if ui.button(label).clicked() {
                r.request_focus();
                ui.ctx().send_viewport_cmd(cmd);
                ui.ctx().request_repaint();
                ui.close();
            }
        }
        if ui.button(t("Paste", "Вставити")).clicked() {
            paste_into(ui.ctx(), r.id);
            ui.close();
        }
    });
}

/// A status dot with a gap around it.
pub fn dot(p: &Painter, center: Pos2, r: f32, fill: Color32, gap: Color32) {
    p.circle_filled(center, r + 2.0, gap);
    p.circle_filled(center, r, fill);
}

pub fn spinner(ui: &mut Ui, t: &Theme) {
    ui.add(egui::Spinner::new().size(16.0).color(c(t.muted)));
}

// ---- wallpaper ----

pub fn gradient(p: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    for (pos, color) in
        [(rect.left_top(), top), (rect.right_top(), top), (rect.right_bottom(), bottom), (rect.left_bottom(), bottom)]
    {
        m.colored_vertex(pos, color);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}

const TILE: usize = 96;

/// Patterns are one small repeating texture, so a full wall costs two triangles.
pub fn pattern_tile(which: Pattern) -> ColorImage {
    let n = TILE as f32;
    let mut px = Vec::with_capacity(TILE * TILE);
    for y in 0..TILE {
        for x in 0..TILE {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let cover = |d: f32| (0.5 - d).clamp(0.0, 1.0);
            let a = match which {
                Pattern::None => 0.0,
                Pattern::Dots => {
                    let d = |cx: f32, cy: f32| (x - cx).hypot(y - cy) - 2.4;
                    cover(d(n * 0.25, n * 0.25).min(d(n * 0.75, n * 0.75)))
                }
                Pattern::Grid => cover((x - 1.0).min(y - 1.0).abs() - 0.8),
                Pattern::Waves => {
                    let w = |base: f32| (y - base - 9.0 * (x / n * std::f32::consts::TAU).sin()).abs() - 1.1;
                    cover(w(n * 0.25).min(w(n * 0.75)))
                }
                Pattern::Rain => {
                    let col = (x / 12.0).floor();
                    let shift = (col * 53.0) % n;
                    let len = 14.0 + (col * 29.0) % 30.0;
                    let dy = (y - shift).rem_euclid(n);
                    let dx = (x - col * 12.0 - 6.0).abs();
                    if dy < len { cover(dx - 0.8) * dy / len } else { 0.0 }
                }
            };
            px.push(Color32::from_white_alpha((a * 255.0) as u8));
        }
    }
    ColorImage::new([TILE, TILE], px)
}

pub fn tile_options() -> TextureOptions {
    TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..TextureOptions::LINEAR }
}

pub fn paint_pattern(p: &Painter, rect: Rect, tex: &TextureHandle, tint: Color32) {
    let uv = Rect::from_min_max(Pos2::ZERO, (rect.size() / (TILE as f32 / 2.0)).to_pos2());
    p.image(tex.id(), rect, uv, tint);
}

/// Paints `tex` over `rect` like CSS `background-size: cover`.
pub fn paint_cover(p: &Painter, rect: Rect, tex: &TextureHandle, tint: Color32) {
    let s = tex.resolution_vec2();
    let k = (rect.width() / s.x).max(rect.height() / s.y);
    let part = rect.size() / (s * k);
    p.image(tex.id(), rect, Rect::from_center_size(pos2(0.5, 0.5), part), tint);
}

// ---- images ----

enum Slot {
    Loading,
    Ready { tex: TextureHandle, used: u64 },
    Failed,
}

struct Job {
    url: String,
    side: u32,
}

/// Loads avatars, chat pictures and wallpapers off the UI thread, scaled down
/// before they reach memory for good.
pub struct Images {
    slots: HashMap<String, Slot>,
    jobs: Sender<Job>,
    done: Receiver<(String, Option<ColorImage>)>,
}

const MAX_IMAGES: usize = 90;
/// Pictures live in graphics memory, which on small PCs is ordinary memory.
const MAX_IMAGE_BYTES: usize = 24 * 1024 * 1024;

/// Which pictures to drop, longest unused first: `(last used, bytes, address)`.
/// What was on screen a moment ago always stays.
fn surplus(old: &mut Vec<(u64, usize, String)>, now: u64) -> Vec<String> {
    let mut bytes: usize = old.iter().map(|o| o.1).sum();
    let mut count = old.len();
    if bytes <= MAX_IMAGE_BYTES && count <= MAX_IMAGES {
        return vec![];
    }
    old.sort_unstable();
    let mut out = Vec::new();
    for (used, size, url) in old.drain(..) {
        if used + 3 >= now || (bytes <= MAX_IMAGE_BYTES * 2 / 3 && count <= MAX_IMAGES * 2 / 3) {
            break;
        }
        bytes -= size;
        count -= 1;
        out.push(url);
    }
    out
}

impl Images {
    pub fn new(ctx: &Context) -> Self {
        let (jobs, rx) = channel::<Job>();
        let (tx, done) = channel();
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new().name("images".into()).stack_size(1024 * 1024).spawn(move || {
            let agent = crate::api::agent(3);
            while let Ok(j) = rx.recv() {
                let img = load(&agent, &j);
                if tx.send((j.url, img)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { slots: HashMap::new(), jobs, done }
    }

    pub fn update(&mut self, ctx: &Context) {
        while let Ok((url, img)) = self.done.try_recv() {
            let slot = match img {
                Some(i) => {
                    let used = ctx.cumulative_frame_nr();
                    Slot::Ready { tex: ctx.load_texture(url.as_str(), i, TextureOptions::LINEAR), used }
                }
                None => Slot::Failed,
            };
            self.slots.insert(url, slot);
        }
        let mut old: Vec<(u64, usize, String)> = self
            .slots
            .iter()
            .filter_map(
                |(url, s)| if let Slot::Ready { tex, used } = s { Some((*used, tex.byte_size(), url.clone())) } else { None },
            )
            .collect();
        for url in surplus(&mut old, ctx.cumulative_frame_nr()) {
            self.slots.remove(&url);
        }
    }

    /// The texture if it is ready; otherwise starts loading it.
    pub fn get(&mut self, ctx: &Context, url: &str, side: u32) -> Option<TextureHandle> {
        if url.is_empty() {
            return None;
        }
        match self.slots.get_mut(url) {
            Some(Slot::Ready { tex, used }) => {
                *used = ctx.cumulative_frame_nr();
                Some(tex.clone())
            }
            Some(_) => None,
            None => {
                self.slots.insert(url.to_owned(), Slot::Loading);
                let _ = self.jobs.send(Job { url: url.to_owned(), side });
                None
            }
        }
    }

    /// Lets go of the large versions once the viewer is closed.
    pub fn drop_full(&mut self) {
        self.slots.retain(|url, _| !url.ends_with(FULL));
    }

    pub fn failed(&self, url: &str) -> bool {
        matches!(self.slots.get(url), Some(Slot::Failed))
    }
}

/// Pictures come from FunPay's own hosts only, so a message cannot make the
/// app contact an address of the sender's choice.
pub fn trusted_host(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return cfg!(any(debug_assertions, feature = "mock")) && url.starts_with("http://127.0.0.1");
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    ["funpay.com", "sfunpay.com"].iter().any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

/// Marks the large version of a picture, for the viewer.
pub const FULL: &str = "#full";

fn load(agent: &ureq::Agent, j: &Job) -> Option<ColorImage> {
    let url = j.url.strip_suffix(FULL).unwrap_or(&j.url);
    let bytes = if let Some(path) = url.strip_prefix("file:") {
        std::fs::read(path).ok()?
    } else {
        if !trusted_host(url) {
            return None;
        }
        let mut res = agent.get(url).call().ok()?;
        if !res.status().is_success() {
            return None;
        }
        res.body_mut().with_config().limit(24 * 1024 * 1024).read_to_vec().ok()?
    };
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(160 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let img = if img.width().max(img.height()) > j.side { img.thumbnail(j.side, j.side) } else { img };
    let rgba = img.into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

/// A person's picture. Its frame tells how much they buy.
pub fn face(ui: &Ui, t: &Theme, images: &mut Images, url: &str, name: &str, rect: Rect, rank: Option<Rgb>) {
    let p = ui.painter();
    let half = rect.width() / 2.0;
    let r = CornerRadius::same(if t.round { half } else { t.radius.min(half / 2.0) } as u8);
    let real = !url.is_empty() && !url.contains("/img/layout/");
    if let Some(tex) = real.then(|| images.get(ui.ctx(), url, 96)).flatten() {
        egui::Image::new((tex.id(), rect.size())).corner_radius(r).paint_at(ui, rect);
    } else {
        p.rect_filled(rect, r, c(t.raised.mix(t.text, 0.06)));
        // Two letters tell people apart better than one.
        let mut letters: String = name.chars().filter(|ch| ch.is_alphanumeric()).take(2).collect();
        if letters.is_empty() {
            letters = "?".into();
        }
        p.text(rect.center(), Align2::CENTER_CENTER, letters, bold(rect.width() * 0.36), c(t.muted));
    }
    if let Some(color) = rank {
        let (kind, rect) = if t.round { (StrokeKind::Outside, rect.expand(1.0)) } else { (StrokeKind::Inside, rect) };
        p.rect_stroke(rect, if t.round { CornerRadius::same(half as u8 + 1) } else { r }, Stroke::new(2.0, c(color)), kind);
    } else if !t.round {
        p.rect_stroke(rect, r, Stroke::new(1.0, c(t.line)), StrokeKind::Inside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_pictures_make_room() {
        const MB: usize = 1024 * 1024;
        let pic = |used: u64, mb: usize| (used, mb * MB, used.to_string());
        assert!(surplus(&mut vec![pic(1, 10), pic(2, 10)], 100).is_empty());
        // 30 MB is too much: the oldest go until 16 MB are left.
        assert_eq!(surplus(&mut vec![pic(3, 10), pic(1, 10), pic(2, 10)], 100), ["1", "2"]);
        // Everything is on screen right now.
        assert!(surplus(&mut vec![pic(98, 20), pic(99, 20)], 100).is_empty());
        assert_eq!(surplus(&mut (1..=91).map(|i| pic(i, 0)).collect(), 200).len(), 31);
    }

    #[test]
    fn only_funpay_hosts_serve_images() {
        assert!(trusted_host("https://sfunpay.com/s/a.png"));
        assert!(trusted_host("https://s.funpay.com?x"));
        for bad in [
            "https://evil.com/funpay.com",
            "https://notfunpay.com/a",
            "https://funpay.com.evil.io/",
            "http://funpay.com/a",
            "ftp://x",
        ] {
            assert!(!trusted_host(bad), "{bad}");
        }
    }
}
