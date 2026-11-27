use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum MouseBtn {
    Left,
    Right,
    Middle,
}

impl MouseBtn {
    pub fn cn(self) -> &'static str {
        match self {
            MouseBtn::Left => "左键",
            MouseBtn::Right => "右键",
            MouseBtn::Middle => "中键",
        }
    }

    pub const ALL: [MouseBtn; 3] = [MouseBtn::Left, MouseBtn::Right, MouseBtn::Middle];
}

/// 一个播放事件。延时是独立事件，和图片里“事件卡片 + 毫秒卡片”一一对应。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Step {
    MouseDown(MouseBtn),
    MouseUp(MouseBtn),
    KeyDown(u32),
    KeyUp(u32),
    Delay(u32),
}

impl Step {
    /// 事件是否“按下”（用于停止时补发松开）。
    pub fn hold_key(self) -> Option<Step> {
        match self {
            Step::MouseDown(b) => Some(Step::MouseUp(b)),
            Step::KeyDown(vk) => Some(Step::KeyUp(vk)),
            _ => None,
        }
    }
}

/// 游戏窗口标题关键字，与 Python 项目 CONFIG.window_title_keyword 一致。
pub const WINDOW_KEYWORD: &str = "洛克王国：世界";

/// 抖动与随机延时参数：界面上可直接改，跟序列一起存盘。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tuning {
    /// 抖动半径（像素）：以原光标为圆心、该半径的圆内随机取点击点
    pub jitter_radius: i32,
    /// 每个延时额外叠加的随机毫秒范围
    pub delay_min: i32,
    pub delay_max: i32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            jitter_radius: 30,
            delay_min: 0,
            delay_max: 5,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub steps: Vec<Step>,
    pub window_keyword: String,
    pub tuning: Tuning,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            steps: vec![
                Step::MouseDown(MouseBtn::Left),
                Step::Delay(200),
                Step::MouseUp(MouseBtn::Left),
                Step::Delay(150),
                Step::KeyDown(0xA0),
                Step::Delay(50),
                Step::KeyUp(0xA0),
                Step::Delay(50),
            ],
            window_keyword: WINDOW_KEYWORD.to_owned(),
            tuning: Tuning::default(),
        }
    }
}

impl Profile {
    fn path() -> PathBuf {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        dir.join("click_profile.json")
    }

    pub fn load() -> Self {
        let Ok(text) = std::fs::read_to_string(Self::path()) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), text);
        }
    }
}
