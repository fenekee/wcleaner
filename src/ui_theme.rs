use eframe::egui;
use eframe::egui::epaint::{Mesh, Vertex};
use eframe::egui::{Color32, FontId, Margin, Pos2, Rect, Rounding, Sense, Stroke, Vec2};

// ── BiechyFinder Palette (Zinc-950 + Indigo/Violet + Glassmorphism) ──
pub const BG_CANVAS: Color32 = Color32::from_rgb(9, 9, 11);           // zinc-950 (#09090B)
pub const BG_NAVBAR: Color32 = Color32::from_rgba_premultiplied(9, 9, 11, 232);
pub const BG_GLASS: Color32 = Color32::from_rgba_premultiplied(22, 22, 26, 210);
pub const BG_GLASS_SOLID: Color32 = Color32::from_rgb(24, 24, 27);    // zinc-900 (#18181B)
pub const BG_INPUT: Color32 = Color32::from_rgb(18, 18, 22);
pub const BG_HOVER: Color32 = Color32::from_rgb(39, 39, 42);          // zinc-800 (#27272A)
pub const BG_ACTIVE: Color32 = Color32::from_rgb(52, 52, 60);

pub const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 20);
pub const BORDER_HOVER: Color32 = Color32::from_rgba_premultiplied(255, 255, 255, 42);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(244, 244, 245);   // zinc-100
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(161, 161, 170); // zinc-400
pub const TEXT_MUTED: Color32 = Color32::from_rgb(113, 113, 122);     // zinc-500

pub const INDIGO_600: Color32 = Color32::from_rgb(79, 70, 229);       // #4F46E5
pub const INDIGO_500: Color32 = Color32::from_rgb(99, 102, 241);      // #6366F1
pub const INDIGO_400: Color32 = Color32::from_rgb(129, 140, 248);     // #818CF8
pub const INDIGO_300: Color32 = Color32::from_rgb(165, 180, 252);     // #A5B4FC
pub const VIOLET_600: Color32 = Color32::from_rgb(124, 58, 237);      // #7C3AED
pub const VIOLET_500: Color32 = Color32::from_rgb(139, 92, 246);      // #8B5CF6

pub const SKY_400: Color32 = Color32::from_rgb(56, 189, 248);         // #38BDF8
pub const EMERALD_400: Color32 = Color32::from_rgb(52, 211, 153);     // #34D399
pub const AMBER_400: Color32 = Color32::from_rgb(251, 191, 36);       // #FBBF24
pub const ROSE_400: Color32 = Color32::from_rgb(248, 113, 113);       // #F87171
pub const ROSE_600: Color32 = Color32::from_rgb(220, 38, 38);         // #DC2626

pub fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.window_fill = BG_GLASS_SOLID;
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.faint_bg_color = BG_GLASS_SOLID;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(99, 102, 241, 80);
    visuals.selection.stroke = Stroke::new(1.0_f32, INDIGO_400);
    visuals.hyperlink_color = INDIGO_400;

    visuals.widgets.noninteractive.bg_fill = BG_GLASS_SOLID;
    visuals.widgets.noninteractive.weak_bg_fill = BG_GLASS_SOLID;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.rounding = Rounding::same(10.0);

    visuals.widgets.inactive.bg_fill = BG_INPUT;
    visuals.widgets.inactive.weak_bg_fill = BG_HOVER;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.rounding = Rounding::same(8.0);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_HOVER;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, INDIGO_500);
    visuals.widgets.hovered.rounding = Rounding::same(8.0);

    visuals.widgets.active.bg_fill = BG_ACTIVE;
    visuals.widgets.active.weak_bg_fill = BG_ACTIVE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, INDIGO_400);
    visuals.widgets.active.rounding = Rounding::same(8.0);

    visuals.widgets.open.bg_fill = BG_ACTIVE;
    visuals.widgets.open.weak_bg_fill = BG_ACTIVE;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, INDIGO_500);
    visuals.widgets.open.rounding = Rounding::same(8.0);

    visuals.window_rounding = Rounding::same(12.0);
    visuals.menu_rounding = Rounding::same(10.0);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_HOVER);
    visuals.window_shadow = egui::epaint::Shadow::NONE;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 7.0);
    style.spacing.window_margin = Margin::same(16.0);
    style.spacing.scroll.bar_width = 6.0;
    style.spacing.scroll.bar_inner_margin = 2.0;
    ctx.set_style(style);
}

/// Renders the BiechyFinder-inspired interactive dot-grid background with mouse halo and busy wave.
pub fn paint_background_grid(ctx: &egui::Context, busy: bool, time: f64) {
    let screen_rect = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(screen_rect, 0.0, BG_CANVAS);

    let mouse_pos = ctx.input(|i| i.pointer.hover_pos());
    let spacing = 28.0_f32;
    let mouse_radius = 140.0_f32;

    if let Some(m) = mouse_pos {
        let halo_color = if busy {
            Color32::from_rgba_unmultiplied(14, 165, 233, 22)
        } else {
            Color32::from_rgba_unmultiplied(99, 102, 241, 18)
        };
        painter.circle_filled(m, mouse_radius * 1.15, halo_color);
        let halo_inner = if busy {
            Color32::from_rgba_unmultiplied(56, 189, 248, 18)
        } else {
            Color32::from_rgba_unmultiplied(129, 140, 248, 16)
        };
        painter.circle_filled(m, mouse_radius * 0.55, halo_inner);
    }

    let diag = (screen_rect.width().powi(2) + screen_rect.height().powi(2)).sqrt().max(1.0);
    let wave_pos = ((time * 0.45) % 1.0) as f32 * diag;
    let wave_band = 140.0_f32;

    let cols = (screen_rect.width() / spacing).ceil() as i32 + 1;
    let rows = (screen_rect.height() / spacing).ceil() as i32 + 1;

    for i in 0..cols {
        let px = screen_rect.left() + i as f32 * spacing;
        for j in 0..rows {
            let py = screen_rect.top() + j as f32 * spacing;
            let pos = Pos2::new(px, py);

            let mut radius = 1.15_f32;
            let mut alpha = 22.0_f32;
            let mut color = if busy { SKY_400 } else { Color32::WHITE };

            if let Some(m) = mouse_pos {
                let d = pos.distance(m);
                if d < mouse_radius {
                    let t = 1.0 - (d / mouse_radius);
                    let t_smooth = t * t;
                    radius += 1.4 * t_smooth;
                    alpha = alpha.max(22.0 + 165.0 * t_smooth);
                    color = if busy { SKY_400 } else { INDIGO_400 };
                }
            }

            if busy {
                let proj = (px + py) * 0.7071;
                let dist_wave = (proj - wave_pos).abs();
                if dist_wave < wave_band {
                    let wt = 1.0 - (dist_wave / wave_band);
                    let wt_smooth = wt * wt;
                    radius = radius.max(1.2 + 1.5 * wt_smooth);
                    alpha = alpha.max(28.0 + 140.0 * wt_smooth);
                    color = SKY_400;
                }
            }

            let final_col = Color32::from_rgba_unmultiplied(
                color.r(),
                color.g(),
                color.b(),
                alpha.clamp(0.0, 255.0) as u8,
            );
            painter.circle_filled(pos, radius, final_col);
        }
    }
}

/// Paints a smooth horizontal gradient rectangle (used for brand badge, sliding pill, primary CTAs).
pub fn paint_gradient_rect(
    painter: &egui::Painter,
    rect: Rect,
    rounding: Rounding,
    left: Color32,
    right: Color32,
) {
    // Paint base rounded shape with left color, then overlay horizontal gradient mesh clipped/approximated
    // For crisp rounded corners in egui without clipping artifacts, subdivide horizontally into small strips
    // or use Mesh when rounding is small. Using 16 vertical strips with rounded ends gives clean corners.
    let steps = 16;
    let w = rect.width();
    if w <= 0.0 || rect.height() <= 0.0 {
        return;
    }

    // Simple 2-triangle mesh for inner area if rounding == 0, otherwise draw rounded left/right caps + gradient mesh
    let r = rounding.nw.min(rect.height() * 0.5).min(w * 0.5);
    let mut mesh = Mesh::default();
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = rect.left() + t * w;
        let c = lerp_color(left, right, t);
        // Inset slightly at extreme ends if rounded so corners stay crisp
        let inset = if i == 0 || i == steps { r * 0.25 } else { 0.0 };
        mesh.vertices.push(Vertex {
            pos: Pos2::new(x, rect.top() + inset),
            uv: egui::epaint::WHITE_UV,
            color: c,
        });
        mesh.vertices.push(Vertex {
            pos: Pos2::new(x, rect.bottom() - inset),
            uv: egui::epaint::WHITE_UV,
            color: c,
        });
    }
    for i in 0..steps {
        let base = (i * 2) as u32;
        mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base + 1, base + 3, base + 2]);
    }

    // Paint outer rounded caps for smooth corners
    painter.rect_filled(
        Rect::from_min_max(rect.min, Pos2::new((rect.left() + r * 2.0).min(rect.right()), rect.bottom())),
        Rounding { nw: r, sw: r, ne: 0.0, se: 0.0 },
        left,
    );
    painter.rect_filled(
        Rect::from_min_max(Pos2::new((rect.right() - r * 2.0).max(rect.left()), rect.top()), rect.max),
        Rounding { nw: 0.0, sw: 0.0, ne: r, se: r },
        right,
    );
    painter.add(egui::Shape::mesh(mesh));
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t) as u8 };
    Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

pub fn glass_card() -> egui::Frame {
    egui::Frame::default()
        .fill(BG_GLASS)
        .rounding(Rounding::same(12.0))
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .inner_margin(Margin::same(14.0))
        .outer_margin(Margin::symmetric(0.0, 4.0))
}

pub fn gradient_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    let font = FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, Color32::WHITE);
    let desired = Vec2::new(galley.size().x + 28.0, 34.0);
    let (rect, response) = ui.allocate_exact_size(
        desired,
        if enabled { Sense::click() } else { Sense::hover() },
    );

    if ui.is_rect_visible(rect) {
        let (c_left, c_right) = if !enabled {
            (Color32::from_rgb(48, 48, 58), Color32::from_rgb(58, 58, 70))
        } else if response.is_pointer_button_down_on() {
            (Color32::from_rgb(67, 56, 202), Color32::from_rgb(109, 40, 217))
        } else if response.hovered() {
            (INDIGO_500, VIOLET_500)
        } else {
            (INDIGO_600, VIOLET_600)
        };

        paint_gradient_rect(ui.painter(), rect, Rounding::same(9.0), c_left, c_right);
        ui.painter().rect_stroke(
            rect,
            Rounding::same(9.0),
            Stroke::new(
                1.0_f32,
                if enabled && response.hovered() {
                    Color32::from_rgba_unmultiplied(165, 180, 252, 130)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 35)
                },
            ),
        );

        let text_col = if enabled { Color32::WHITE } else { TEXT_MUTED };
        let text_pos = rect.center() - galley.size() * 0.5;
        ui.painter().galley(text_pos, galley, text_col);
    }

    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

pub fn ghost_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(text)
            .font(FontId::proportional(12.0))
            .color(TEXT_SECONDARY),
    )
    .fill(Color32::from_rgba_unmultiplied(24, 24, 27, 180))
    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
    .rounding(Rounding::same(8.0))
}

pub fn danger_button(text: &str) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(text)
            .font(FontId::proportional(12.5))
            .color(Color32::WHITE)
            .strong(),
    )
    .fill(ROSE_600)
    .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(252, 165, 165, 70)))
    .rounding(Rounding::same(8.0))
}

pub fn chip_button(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let (fill, border, fg) = if selected {
        (
            Color32::from_rgba_unmultiplied(99, 102, 241, 45),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(129, 140, 248, 150)),
            INDIGO_300,
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(24, 24, 27, 160),
            Stroke::new(1.0_f32, BORDER_SUBTLE),
            TEXT_SECONDARY,
        )
    };
    let btn = egui::Button::new(egui::RichText::new(label).font(FontId::proportional(12.0)).color(fg))
        .fill(fill)
        .stroke(border)
        .rounding(Rounding::same(9.0));
    let resp = ui.add(btn);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn badge_pill(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32, border: Color32) {
    egui::Frame::default()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(6.0))
        .inner_margin(Margin::symmetric(6.0, 2.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(FontId::proportional(10.5)).color(fg).strong());
        });
}

/// Sleek animated pill toggle switch.
pub fn toggle_switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let desired_size = Vec2::new(34.0, 18.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_with_time(response.id, *on, 0.14);
        let bg = lerp_color(Color32::from_rgb(52, 52, 62), INDIGO_500, how_on);
        let border = if response.hovered() {
            INDIGO_400
        } else {
            lerp_color(BORDER_SUBTLE, INDIGO_400, how_on)
        };
        let radius = rect.height() * 0.5;
        ui.painter().rect_filled(rect, Rounding::same(radius), bg);
        ui.painter().rect_stroke(rect, Rounding::same(radius), Stroke::new(1.0_f32, border));

        let circle_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let center = Pos2::new(circle_x, rect.center().y);
        ui.painter().circle_filled(center, radius - 3.0, Color32::WHITE);
    }

    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}
