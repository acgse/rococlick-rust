use egui::{
    Align, Align2, Color32, FontId, Id, Pos2, Rect, Response, Sense, Shape, Stroke, TextEdit, Ui, Vec2,
};

use crate::theme as t;

fn text_size(ui: &Ui, text: &str, size: f32) -> Vec2 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(size), t::TEXT)
        .size()
}

/// 文字宽度（用于把一行控件铺满整行）。
pub fn text_width(ui: &Ui, text: &str, size: f32) -> f32 {
    text_size(ui, text, size).x
}

// ── 按钮 ────────────────────────────────────────────────────────────────────

fn flat_button(
    ui: &mut Ui,
    text: &str,
    enabled: bool,
    height: f32,
    pad: f32,
    radius: f32,
    font: f32,
) -> Response {
    let size = text_size(ui, text, font);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(size.x + pad * 2.0, height), Sense::click());
    let bg = if !enabled {
        t::BTN_BG
    } else if resp.is_pointer_button_down_on() {
        t::ACCENT_DIM
    } else if resp.hovered() {
        t::BTN_HOVER
    } else {
        t::BTN_BG
    };
    let stroke = if resp.hovered() && enabled {
        t::stroke(1.0, t::ACCENT_DIM)
    } else {
        t::stroke(1.0, t::INPUT_STROKE)
    };
    let color = if !enabled {
        t::TEXT_DIM.gamma_multiply(0.6)
    } else if resp.hovered() {
        t::TEXT
    } else {
        t::TEXT_DIM
    };

    let painter = ui.painter();
    painter.rect(rect, radius, bg, stroke);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(font),
        color,
    );
    resp
}

/// 工具栏按钮：高 30，圆角 8，左右各 11。
pub fn ghost_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    flat_button(ui, text, enabled, 30.0, 11.0, 8.0, 12.5)
}

/// 标题栏按钮：高 20，圆角 6，左右各 10。
pub fn small_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    flat_button(ui, text, enabled, 20.0, 10.0, 6.0, 11.5)
}

/// 属性行按钮：高 24，圆角 7，左右各 9。
pub fn prop_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    flat_button(ui, text, enabled, 24.0, 9.0, 7.0, 11.5)
}

/// 开始 / 停止按钮的宽度：左右各 14 + 图标 8 + 两处 7 的间距。
pub fn start_width(ui: &Ui, text: &str, hint: &str) -> f32 {
    let text_w = text_width(ui, text, 13.0);
    let hint_w = if hint.is_empty() {
        0.0
    } else {
        text_width(ui, hint, 10.0) + 7.0
    };
    14.0 + 8.0 + 7.0 + text_w + hint_w + 14.0
}

/// 开始 / 停止按钮：高 30，圆角 8。图标用画的多边形，避免系统字体缺字。
pub fn start_button(ui: &mut Ui, text: &str, hint: &str, playing: bool) -> Response {
    let width = start_width(ui, text, hint);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    let base = if playing { t::DANGER } else { t::ACCENT };
    let bg = if resp.is_pointer_button_down_on() {
        base.gamma_multiply(0.85)
    } else if resp.hovered() {
        base.gamma_multiply(1.08)
    } else {
        base
    };

    let painter = ui.painter();
    painter.rect(rect, 8.0, bg, Stroke::NONE);

    let cy = rect.center().y;
    let white = Color32::WHITE;
    let icon_left = rect.left() + 14.0;

    if playing {
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(icon_left + 0.4, cy - 4.4),
                Vec2::new(7.6, 8.8),
            ),
            1.2,
            white,
        );
    } else {
        painter.add(Shape::convex_polygon(
            vec![
                Pos2::new(icon_left + 0.6, cy - 4.6),
                Pos2::new(icon_left + 0.6, cy + 4.6),
                Pos2::new(icon_left + 8.0, cy),
            ],
            white,
            Stroke::NONE,
        ));
    }

    painter.text(
        Pos2::new(icon_left + 8.0 + 7.0, cy),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(13.0),
        white,
    );
    if !hint.is_empty() {
        let hint_x = icon_left + 8.0 + 7.0 + text_width(ui, text, 13.0) + 7.0;
        painter.text(
            Pos2::new(hint_x, cy + 0.5),
            Align2::LEFT_CENTER,
            hint,
            FontId::proportional(10.0),
            Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0xd0),
        );
    }
    resp
}

// ── 标签 / 分段 ─────────────────────────────────────────────────────────────

/// 圆角小标签（按键名等）：高 22，圆角 11。
pub fn chip(ui: &mut Ui, text: &str, active: bool) -> Response {
    let size = text_size(ui, text, 11.5);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(size.x + 16.0, 22.0), Sense::click());
    let bg = if active {
        t::ACCENT_DIM
    } else if resp.hovered() {
        t::BTN_HOVER
    } else {
        t::SOFT_BG
    };
    let stroke = if active {
        t::stroke(1.0, t::ACCENT)
    } else {
        t::stroke(1.0, t::INPUT_STROKE)
    };

    let painter = ui.painter();
    painter.rect(rect, 11.0, bg, stroke);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(11.5),
        if active { t::CARD_TEXT } else { t::TEXT },
    );
    resp
}

/// 带状态点的标签（驱动已生效 / 未生效）：高 20，圆角 10。
pub fn status_chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let size = text_size(ui, text, 11.5);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(size.x + 30.0, 20.0), Sense::hover());
    let painter = ui.painter();
    painter.rect(rect, 10.0, t::SOFT_BG, t::stroke(1.0, t::INPUT_STROKE));
    let cx = rect.left() + 12.5;
    painter.circle_filled(Pos2::new(cx, rect.center().y), 3.4, color);
    painter.text(
        Pos2::new(cx + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(11.5),
        t::TEXT_DIM,
    );
    resp
}

/// 分段选择（按下 / 松开、左键 / 右键 / 中键）：高 24，圆角 7。
pub fn segment(ui: &mut Ui, label: &str, selected: bool) -> Response {
    let size = text_size(ui, label, 11.5);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(size.x + 18.0, 24.0), Sense::click());
    let bg = if selected {
        t::ACCENT_DIM
    } else if resp.hovered() {
        t::BTN_HOVER
    } else {
        t::BTN_BG
    };
    let stroke = if selected {
        t::stroke(1.0, t::ACCENT)
    } else {
        t::stroke(1.0, t::INPUT_STROKE)
    };

    let painter = ui.painter();
    painter.rect(rect, 7.0, bg, stroke);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.5),
        if selected { t::CARD_TEXT } else { t::TEXT_DIM },
    );
    resp
}

/// 数字输入框：22 高，点一下就能直接键入（也可以粘贴）。
/// 一直在位一个 TextEdit，焦点与光标交给 egui 自己管，
/// 避免“手动抢焦点”导致键入无效但粘贴有效。
pub fn num_field(
    ui: &mut Ui,
    id: Id,
    value: &mut i32,
    width: f32,
    min: i32,
    max: i32,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click());
    let text_id = id.with("text");
    let buf_id = id.with("buf");

    let focused = ui.memory(|m| m.has_focus(text_id));
    let mut buf: String = if focused {
        ui.data(|d| d.get_temp::<String>(buf_id))
            .unwrap_or_else(|| value.to_string())
    } else {
        value.to_string()
    };

    let hovered = ui.rect_contains_pointer(rect);
    let stroke = if focused {
        t::stroke(1.0, t::ACCENT)
    } else if hovered {
        t::stroke(1.0, t::ACCENT_DIM)
    } else {
        t::stroke(1.0, t::INPUT_STROKE)
    };
    ui.painter().rect(rect, 5.0, t::INPUT_BG, stroke);

    let edit_rect = Rect::from_center_size(
        rect.center(),
        Vec2::new((rect.width() - 6.0).max(10.0), 16.0),
    );
    let resp = ui.put(
        edit_rect,
        TextEdit::singleline(&mut buf)
            .id(text_id)
            .frame(false)
            .horizontal_align(Align::Center)
            .vertical_align(Align::Center)
            .font(FontId::proportional(11.5))
            .text_color(t::TEXT)
            .desired_width(edit_rect.width()),
    );

    if resp.changed() {
        let digits: String = buf.chars().filter(|c| c.is_ascii_digit()).collect();
        ui.data_mut(|d| d.insert_temp(buf_id, digits.clone()));
        if let Ok(parsed) = digits.parse::<i32>() {
            *value = parsed.clamp(min, max);
        }
    }
    // 点进来就全选，直接键入即可整段替换
    if resp.gained_focus() {
        let len = buf.chars().count();
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), text_id).unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(len),
        )));
        state.store(ui.ctx(), text_id);
    }
    if resp.lost_focus() {
        ui.data_mut(|d| d.remove_temp::<String>(buf_id));
    }
    resp
}
