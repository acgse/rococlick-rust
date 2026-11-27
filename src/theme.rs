use egui::{Color32, Stroke};

/// egui 0.29 的 Stroke::new 宽度是 impl Into<f32>，字面量会类型推断失败，
/// 统一走这个窄签名封装。
pub fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}

// ── 浅色亮色主题（白底 + 青绿强调）────────────────────────────────────────────

pub const BG: Color32 = Color32::from_rgb(0xf4, 0xf8, 0xf7);
pub const TITLE_BG: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
pub const PANEL_BG: Color32 = Color32::from_rgb(0xf7, 0xfb, 0xfa);

/// 鼠标 / 按键卡片。
pub const CARD: Color32 = Color32::from_rgb(0xdb, 0xef, 0xea);
pub const CARD_HOVER: Color32 = Color32::from_rgb(0xcd, 0xe9, 0xe3);
pub const CARD_SEL: Color32 = Color32::from_rgb(0xb8, 0xe2, 0xd9);
pub const CARD_TEXT: Color32 = Color32::from_rgb(0x0d, 0x45, 0x3f);
pub const CARD_SUB: Color32 = Color32::from_rgb(0x3f, 0x77, 0x70);

/// 延时卡片：比鼠标/按键卡片更浅一档，视觉上“退后一步”。
pub const CARD_SOFT: Color32 = Color32::from_rgb(0xf2, 0xfa, 0xf8);
pub const CARD_SOFT_HOVER: Color32 = Color32::from_rgb(0xe6, 0xf5, 0xf1);
pub const CARD_SOFT_TEXT: Color32 = Color32::from_rgb(0x4a, 0x72, 0x6d);

pub const ACCENT: Color32 = Color32::from_rgb(0x0e, 0xa5, 0x9a);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0x7c, 0xd6, 0xcd);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0xc9, 0xe9, 0xe4);
pub const DANGER: Color32 = Color32::from_rgb(0xe0, 0x5a, 0x48);
pub const DANGER_TEXT: Color32 = Color32::from_rgb(0xc0, 0x3a, 0x2b);
pub const TEXT: Color32 = Color32::from_rgb(0x1e, 0x2d, 0x2b);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x5d, 0x6f, 0x6c);
pub const INPUT_BG: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
pub const INPUT_STROKE: Color32 = Color32::from_rgb(0xcb, 0xd8, 0xd6);
pub const DIVIDER: Color32 = Color32::from_rgb(0xdf, 0xe8, 0xe6);
pub const BTN_BG: Color32 = Color32::from_rgb(0xef, 0xf4, 0xf3);
pub const BTN_HOVER: Color32 = Color32::from_rgb(0xe3, 0xec, 0xea);
/// 输入框 / 标签的浅底。
pub const SOFT_BG: Color32 = Color32::from_rgb(0xf3, 0xf7, 0xf6);
