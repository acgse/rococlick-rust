use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{
    Align, Align2, Color32, FontId, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder,
    Vec2,
};

use crate::font;
use crate::hotkey::{self, Hotkeys};
use crate::inject::Injector;
use crate::keys;
use crate::model::{MouseBtn, Profile, Step, WINDOW_KEYWORD};
use crate::player::{self, PlayRequest, Shared};
use crate::theme as t;
use crate::widgets as w;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Capture {
    AddKey,
    ReassignKey(usize),
}

enum Act {
    Delete(usize),
    Duplicate(usize),
    Left(usize),
    Right(usize),
}

pub struct App {
    profile: Profile,
    selected: Option<usize>,
    capture: Option<Capture>,
    hotkeys: Arc<Hotkeys>,
    request: Arc<Mutex<PlayRequest>>,
    injector: Arc<Mutex<Injector>>,
    backend_detail: String,
    shared: Arc<Shared>,
    dirty: bool,
    note: Option<(String, Instant)>,
    driver: Arc<Mutex<DriverInfo>>,
    driver_ok: bool,
    driver_detail: String,
    /// 新增/移动事件后，把对应卡片滚到可见位置
    reveal: bool,
}

/// 后台线程维护的驱动状态（界面只读，避免在 UI 线程做驱动 IO）。
struct DriverInfo {
    ok: bool,
    detail: String,
    backend: String,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        font::install(&cc.egui_ctx);

        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.visuals = egui::Visuals::light();
        style.visuals.panel_fill = t::BG;
        style.visuals.window_fill = t::TITLE_BG;
        style.visuals.extreme_bg_color = t::INPUT_BG;
        style.visuals.override_text_color = Some(t::TEXT);
        style.visuals.widgets.noninteractive.bg_stroke = t::stroke(1.0, t::DIVIDER);
        style.visuals.selection.bg_fill = t::ACCENT_DIM;
        style.visuals.selection.stroke = t::stroke(1.0, t::ACCENT);
        cc.egui_ctx.set_style(style);

        let injector = Injector::new();
        let backend_detail = injector.label.to_owned();
        let injector = Arc::new(Mutex::new(injector));

        let profile = Profile::load();
        let shared = Arc::new(Shared::default());
        shared.attach(cc.egui_ctx.clone());

        let request = Arc::new(Mutex::new(PlayRequest {
            steps: profile.steps.clone(),
            window_keyword: profile.window_keyword.clone(),
            tuning: profile.tuning,
        }));
        let hotkeys = Arc::new(Hotkeys::default());
        hotkey::spawn(
            shared.clone(),
            injector.clone(),
            request.clone(),
            hotkeys.clone(),
        );

        // 驱动状态在后台线程里检测（probe 会做驱动 IO，放 UI 线程会周期卡顿）
        let (ready, detail, backend) = {
            let inj = injector.lock().unwrap();
            (inj.ready(), inj.detail.clone(), inj.label.to_owned())
        };
        let driver = Arc::new(Mutex::new(DriverInfo {
            ok: ready,
            detail: detail.clone(),
            backend,
        }));
        spawn_driver_monitor(injector.clone(), driver.clone(), shared.clone());

        Self {
            profile,
            selected: None,
            capture: None,
            hotkeys,
            request,
            injector,
            backend_detail,
            shared,
            dirty: false,
            note: None,
            driver,
            driver_ok: ready,
            driver_detail: detail,
            reveal: false,
        }
    }

    // ── 驱动状态 ──────────────────────────────────────────────────────────────

    fn poll_driver(&mut self) {
        let (ok, detail) = {
            let info = self.driver.lock().unwrap();
            (info.ok, info.detail.clone())
        };
        self.driver_ok = ok;
        self.driver_detail = detail;
        if let Ok(info) = self.driver.lock() {
            if !info.backend.is_empty() {
                self.backend_detail = info.backend.clone();
            }
        }
    }

    // ── 播放控制 ──────────────────────────────────────────────────────────────

    fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    fn request(&self) -> PlayRequest {
        PlayRequest {
            steps: self.profile.steps.clone(),
            window_keyword: self.profile.window_keyword.clone(),
            tuning: self.profile.tuning,
        }
    }

    fn start(&mut self) {
        if self.profile.steps.is_empty() {
            self.note = Some((
                "序列为空：先添加事件再开始".to_owned(),
                Instant::now() + Duration::from_secs(3),
            ));
            return;
        }
        if !player::begin(&self.shared, &self.injector, self.request()) {
            self.note = Some((
                format!("未找到窗口「{WINDOW_KEYWORD}」，不执行点击"),
                Instant::now() + Duration::from_secs(3),
            ));
        }
    }

    fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
    }

    fn publish(&self) {
        *self.request.lock().unwrap() = self.request();
    }

    fn begin_capture(&mut self, capture: Capture) {
        self.hotkeys.set_capturing(true);
        self.capture = Some(capture);
    }

    fn end_capture(&mut self) {
        self.capture = None;
        self.hotkeys.set_capturing(false);
    }

    // ── 序列编辑 ──────────────────────────────────────────────────────────────

    fn add_click(&mut self) {
        self.profile.steps.push(Step::MouseDown(MouseBtn::Left));
        self.profile.steps.push(Step::Delay(200));
        self.profile.steps.push(Step::MouseUp(MouseBtn::Left));
        self.profile.steps.push(Step::Delay(150));
        self.selected = None;
        self.reveal = true;
        self.dirty = true;
    }

    fn add_key(&mut self, vk: u32) {
        self.profile.steps.push(Step::KeyDown(vk));
        self.profile.steps.push(Step::Delay(50));
        self.profile.steps.push(Step::KeyUp(vk));
        self.profile.steps.push(Step::Delay(50));
        self.selected = None;
        self.reveal = true;
        self.dirty = true;
    }

    fn apply(&mut self, act: Act) {
        match act {
            Act::Delete(index) => {
                if index < self.profile.steps.len() {
                    self.profile.steps.remove(index);
                    self.selected = None;
                    self.dirty = true;
                }
            }
            Act::Duplicate(index) => {
                if let Some(step) = self.profile.steps.get(index).copied() {
                    self.profile.steps.insert(index + 1, step);
                    self.selected = Some(index + 1);
                    self.reveal = true;
                    self.dirty = true;
                }
            }
            Act::Left(index) => {
                if index > 0 && index < self.profile.steps.len() {
                    self.profile.steps.swap(index, index - 1);
                    self.selected = Some(index - 1);
                    self.reveal = true;
                    self.dirty = true;
                }
            }
            Act::Right(index) => {
                if index + 1 < self.profile.steps.len() {
                    self.profile.steps.swap(index, index + 1);
                    self.selected = Some(index + 1);
                    self.reveal = true;
                    self.dirty = true;
                }
            }
        }
    }

    // ── 状态 ──────────────────────────────────────────────────────────────────

    fn tick_capture(&mut self) {
        let events = self.hotkeys.drain();
        let Some(capture) = self.capture else {
            return;
        };
        for vk in events {
            self.end_capture();
            if vk != 0x1B {
                match capture {
                    Capture::AddKey => self.add_key(vk),
                    Capture::ReassignKey(index) => {
                        if let Some(step) = self.profile.steps.get_mut(index) {
                            *step = match *step {
                                Step::KeyDown(_) => Step::KeyDown(vk),
                                Step::KeyUp(_) => Step::KeyUp(vk),
                                other => other,
                            };
                        }
                        self.dirty = true;
                    }
                }
            }
            break;
        }
    }

    /// 只在需要时（提示 / 等待按键）显示的一行文字，平时完全留空。
    fn hint_text(&self) -> Option<String> {
        if let Some((text, until)) = &self.note {
            if *until > Instant::now() {
                return Some(text.clone());
            }
        }
        if self.capture.is_some() {
            return Some("等待按键…（Esc 取消）".to_owned());
        }
        None
    }

    // ── 绘制 ──────────────────────────────────────────────────────────────────

    fn draw(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        // 尺寸与选定稿严格一致：标题 28 + 卡片 60 + 工具栏 34 + 底栏 50 = 172
        let title_h = 28.0;
        let toolbar_h = 34.0;
        let bottom_h = 50.0;
        let show_prop = self.selected.is_some();

        let title_rect = Rect::from_min_size(full.left_top(), Vec2::new(full.width(), title_h));
        let bottom_rect = Rect::from_min_size(
            Pos2::new(full.left(), full.bottom() - bottom_h),
            Vec2::new(full.width(), bottom_h),
        );
        let toolbar_rect = Rect::from_min_size(
            Pos2::new(full.left(), bottom_rect.top() - toolbar_h),
            Vec2::new(full.width(), toolbar_h),
        );
        let body_rect = Rect::from_min_max(
            Pos2::new(full.left(), title_rect.bottom()),
            Pos2::new(full.right(), toolbar_rect.top()),
        );

        {
            let painter = ui.painter();
            painter.rect(title_rect, 0.0, t::TITLE_BG, Stroke::NONE);
            painter.rect(body_rect, 0.0, t::BG, Stroke::NONE);
            painter.rect(toolbar_rect.union(bottom_rect), 0.0, t::PANEL_BG, Stroke::NONE);
            painter.line_segment(
                [
                    Pos2::new(full.left(), title_rect.bottom()),
                    Pos2::new(full.right(), title_rect.bottom()),
                ],
                t::stroke(1.0, t::DIVIDER),
            );
        }

        self.title_bar(ui, title_rect);
        self.cards(ui, body_rect);
        // 选中卡片时这一行变成属性行（窗口高度不变，避免整窗跳动）
        if show_prop {
            self.property_row(ui, toolbar_rect);
        } else {
            self.toolbar_row(ui, toolbar_rect);
        }
        self.params_row(ui, bottom_rect);
    }

    /// 添加事件的一行：左边三个「+」，右边「清空」。
    fn toolbar_row(&mut self, ui: &mut Ui, rect: Rect) {
        let playing = self.is_playing();
        let mut add_click = false;
        let mut add_key = false;
        let mut add_delay = false;
        let mut clear = false;
        let has_steps = !self.profile.steps.is_empty();

        ui.allocate_new_ui(
            UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(14.0, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                if w::ghost_button(ui, "+ 鼠标点击", !playing).clicked() {
                    add_click = true;
                }
                if w::ghost_button(ui, "+ 按键", !playing).clicked() {
                    add_key = true;
                }
                if w::ghost_button(ui, "+ 延时", !playing).clicked() {
                    add_delay = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if w::ghost_button(ui, "清空", !playing && has_steps).clicked() {
                        clear = true;
                    }
                });
            },
        );

        if add_click {
            self.add_click();
        }
        if add_key {
            self.begin_capture(Capture::AddKey);
        }
        if add_delay {
            self.profile.steps.push(Step::Delay(100));
            self.selected = None;
            self.reveal = true;
            self.dirty = true;
        }
        if clear {
            self.profile.steps.clear();
            self.selected = None;
            self.dirty = true;
        }
    }

    /// 最底部两组参数 + 右侧开始按钮（全部按选定稿的像素尺寸摆放）。
    fn params_row(&mut self, ui: &mut Ui, rect: Rect) {
        let playing = self.is_playing();
        let mut tuning = self.profile.tuning;
        let area = rect.shrink2(Vec2::new(14.0, 0.0));
        let sp = 4.0;
        let group_gap = 18.0;
        let label = 11.5;
        let start_w = w::start_width(ui, "开始", "F8");

        let l1 = w::text_width(ui, "抖动半径", label);
        let l2 = w::text_width(ui, "随机延时", label);
        let tilde = w::text_width(ui, "~", label);
        let u1 = w::text_width(ui, "px", label);
        let u2 = w::text_width(ui, "ms", label);

        // 三个输入框平分剩余宽度
        let avail = area.width() - start_w - group_gap - 12.0;
        let need = l1 + l2 + u1 + u2 + tilde + sp * 6.0;
        let field = ((avail - need) / 3.0).clamp(44.0, 60.0);
        let g1 = l1 + sp + field + sp + u1;

        let small = |text: &str| RichText::new(text).size(label).color(t::TEXT_DIM);
        let top = area.center().y - 11.0;
        let x2 = area.left() + g1 + group_gap;

        let group = |ui: &mut Ui, x: f32, width: f32, draw: &mut dyn FnMut(&mut Ui)| {
            let col = Rect::from_min_size(Pos2::new(x, top), Vec2::new(width, 22.0));
            ui.allocate_new_ui(
                UiBuilder::new()
                    .max_rect(col)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(sp, 0.0);
                    draw(ui);
                },
            );
        };

        group(ui, area.left(), g1, &mut |ui| {
            ui.label(small("抖动半径"));
            w::num_field(ui, Id::new("jrad"), &mut tuning.jitter_radius, field, 0, 600);
            ui.label(small("px"));
        });
        group(ui, x2, area.right() - x2, &mut |ui| {
            ui.label(small("随机延时"));
            w::num_field(ui, Id::new("dmin"), &mut tuning.delay_min, field, 0, 1000);
            ui.label(small("~"));
            w::num_field(ui, Id::new("dmax"), &mut tuning.delay_max, field, 0, 1000);
            ui.label(small("ms"));
        });

        // 右下角：开始 / 停止
        let mut clicked = false;
        let btn = Rect::from_min_size(
            Pos2::new(area.right() - start_w, area.center().y - 15.0),
            Vec2::new(start_w, 30.0),
        );
        ui.allocate_new_ui(
            UiBuilder::new()
                .max_rect(btn)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                let text = if playing { "停止" } else { "开始" };
                clicked = w::start_button(ui, text, "F8", playing).clicked();
            },
        );

        // 下限不能超过上限
        if tuning.delay_max < tuning.delay_min {
            tuning.delay_max = tuning.delay_min;
        }
        if tuning != self.profile.tuning {
            self.profile.tuning = tuning;
            self.dirty = true;
        }
        if clicked {
            if playing {
                self.stop();
            } else {
                self.start();
            }
        }
    }

    fn title_bar(&mut self, ui: &mut Ui, rect: Rect) {
        // 与选定稿一致：左内边距 14，右内边距 12，控件高 20，窗口按钮宽 22
        let close_rect = Rect::from_center_size(
            Pos2::new(rect.right() - 23.0, rect.center().y),
            Vec2::new(22.0, 20.0),
        );
        let min_rect = Rect::from_center_size(
            Pos2::new(rect.right() - 49.0, rect.center().y),
            Vec2::new(22.0, 20.0),
        );

        let close = ui.interact(close_rect, Id::new("win_close"), Sense::click());
        let min = ui.interact(min_rect, Id::new("win_min"), Sense::click());

        {
            let painter = ui.painter();
            painter.text(
                Pos2::new(rect.left() + 14.0, rect.center().y),
                Align2::LEFT_CENTER,
                "Interception",
                FontId::proportional(12.0),
                t::TEXT_DIM,
            );
            if close.hovered() {
                painter.rect(close_rect, 6.0, Color32::from_rgb(0xf6, 0xd8, 0xd4), Stroke::NONE);
            }
            if min.hovered() {
                painter.rect(min_rect, 6.0, t::BTN_HOVER, Stroke::NONE);
            }

            let c = close_rect.center();
            let col = if close.hovered() { t::DANGER_TEXT } else { t::TEXT_DIM };
            painter.line_segment(
                [Pos2::new(c.x - 4.2, c.y - 4.2), Pos2::new(c.x + 4.2, c.y + 4.2)],
                t::stroke(1.4, col),
            );
            painter.line_segment(
                [Pos2::new(c.x + 4.2, c.y - 4.2), Pos2::new(c.x - 4.2, c.y + 4.2)],
                t::stroke(1.4, col),
            );

            let m = min_rect.center();
            painter.line_segment(
                [Pos2::new(m.x - 4.6, m.y), Pos2::new(m.x + 4.6, m.y)],
                t::stroke(1.4, if min.hovered() { t::TEXT } else { t::TEXT_DIM }),
            );
        }

        if close.clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if min.clicked() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }

        // ── 右上角：驱动状态 + 安装 / 卸载（高 20，右内边距 12）────────────
        let mut install = false;
        let mut uninstall = false;
        let driver_ok = self.driver_ok;
        let driver_detail = format!("{}\n注入后端：{}", self.driver_detail, self.backend_detail);
        let mut used_left = rect.right() - 62.0;

        let area = Rect::from_min_max(
            Pos2::new(rect.left() + 120.0, rect.top()),
            Pos2::new(rect.right() - 62.0, rect.bottom()),
        );
        ui.allocate_new_ui(
            UiBuilder::new()
                .max_rect(area)
                .layout(Layout::right_to_left(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                if w::small_button(ui, "卸载", true)
                    .on_hover_text("停止 Interception 驱动服务（需要管理员权限）")
                    .clicked()
                {
                    uninstall = true;
                }
                if w::small_button(ui, "安装", true)
                    .on_hover_text("启动 Interception 驱动服务（需要管理员权限）")
                    .clicked()
                {
                    install = true;
                }
                let (label, color) = if driver_ok {
                    ("驱动 已生效", t::ACCENT)
                } else {
                    ("驱动 未生效", t::DANGER_TEXT)
                };
                w::status_chip(ui, label, color).on_hover_text(&driver_detail);
                used_left = ui.min_rect().left();
            },
        );

        if install {
            crate::driver::request_elevated("start");
            self.note = Some((
                "正在请求管理员权限启动驱动…".to_owned(),
                Instant::now() + Duration::from_secs(4),
            ));
        }
        if uninstall {
            crate::driver::request_elevated("stop");
            self.note = Some((
                "正在请求管理员权限停止驱动…".to_owned(),
                Instant::now() + Duration::from_secs(4),
            ));
        }

        let drag_rect = Rect::from_min_max(
            rect.left_top(),
            Pos2::new((used_left - 10.0).max(rect.left() + 180.0), rect.bottom()),
        );
        let drag = ui.interact(drag_rect, Id::new("title_drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }

    fn cards(&mut self, ui: &mut Ui, rect: Rect) {
        let hint = self.hint_text();
        if self.profile.steps.is_empty() {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "还没有事件 · 用下方「+ 鼠标点击 / + 按键」添加",
                FontId::proportional(12.0),
                t::TEXT_DIM,
            );
            if let Some(text) = hint {
                hint_toast(ui, rect, &text);
            }
            return;
        }

        let mut action: Option<Act> = None;
        let mut selected = self.selected;
        let mut reassign: Option<usize> = None;
        let playing = self.is_playing();
        let active = self.shared.step.load(Ordering::Relaxed);
        let steps = &self.profile.steps;
        let reveal = self.reveal;
        let top_pad = ((rect.height() - 44.0) * 0.5).max(2.0);

        let total: f32 = steps.iter().map(|s| card_width(*s)).sum();
        let count = steps.len() as f32;
        // 卡片少时拉开间距铺满整行（与参数行、底栏同宽），多到放不下就横向滚动
        let gap = if count > 1.0 {
            ((rect.width() - 28.0 - total) / (count - 1.0)).clamp(9.0, 18.0)
        } else {
            9.0
        };

        ui.allocate_new_ui(
            UiBuilder::new().max_rect(rect.shrink2(Vec2::new(14.0, 0.0))),
            |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("step_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_space(top_pad);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(gap, 5.0);
                            for (index, step) in steps.iter().copied().enumerate() {
                                let resp = card(
                                    ui,
                                    step,
                                    selected == Some(index),
                                    playing && active == index as i32,
                                );
                                if resp.clicked() {
                                    selected = if selected == Some(index) {
                                        None
                                    } else {
                                        Some(index)
                                    };
                                }
                                // 新增卡片后自动滚到它；选中变化时也滚到选中项
                                let target = selected == Some(index)
                                    || (selected.is_none() && index + 1 == steps.len());
                                if reveal && target {
                                    resp.scroll_to_me(Some(Align::Center));
                                }
                                if resp.double_clicked()
                                    && matches!(step, Step::KeyDown(_) | Step::KeyUp(_))
                                {
                                    reassign = Some(index);
                                }
                                resp.context_menu(|ui| {
                                    if ui.button("删除").clicked() {
                                        action = Some(Act::Delete(index));
                                        ui.close_menu();
                                    }
                                    if ui.button("复制").clicked() {
                                        action = Some(Act::Duplicate(index));
                                        ui.close_menu();
                                    }
                                    if ui.button("左移").clicked() {
                                        action = Some(Act::Left(index));
                                        ui.close_menu();
                                    }
                                    if ui.button("右移").clicked() {
                                        action = Some(Act::Right(index));
                                        ui.close_menu();
                                    }
                                });
                            }
                        });
                    });
            },
        );

        self.selected = selected;
        self.reveal = false;
        if let Some(index) = reassign {
            self.begin_capture(Capture::ReassignKey(index));
        }
        if let Some(act) = action {
            self.apply(act);
        }
        if let Some(text) = hint {
            hint_toast(ui, rect, &text);
        }
    }

    fn property_row(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(index) = self.selected else {
            return;
        };
        if index >= self.profile.steps.len() {
            self.selected = None;
            return;
        }

        let original = self.profile.steps[index];
        let mut step = original;
        let mut action: Option<Act> = None;
        let mut reassign = false;
        let label = |text: &str| RichText::new(text).size(11.5).color(t::TEXT_DIM);

        ui.allocate_new_ui(
            UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(14.0, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                match step {
                    Step::Delay(_) => {
                        let mut ms = match step {
                            Step::Delay(v) => v as i32,
                            _ => 0,
                        };
                        ui.label(label("延时"));
                        if w::num_field(ui, Id::new(("delay_edit", index)), &mut ms, 68.0, 0, 600_000)
                            .changed()
                        {
                            step = Step::Delay(ms as u32);
                        }
                        ui.label(label("毫秒"));
                    }
                    Step::KeyDown(_) | Step::KeyUp(_) => {
                        let vk = match step {
                            Step::KeyDown(v) | Step::KeyUp(v) => v,
                            _ => 0,
                        };
                        let mut down = matches!(step, Step::KeyDown(_));

                        ui.label(label("按键"));
                        if w::chip(ui, &keys::name(vk), false)
                            .on_hover_text("点击后按下新键（也可双击卡片）")
                            .clicked()
                        {
                            reassign = true;
                        }
                        ui.add_space(3.0);
                        ui.label(label("状态"));
                        if w::segment(ui, "按下", down).clicked() {
                            down = true;
                        }
                        if w::segment(ui, "松开", !down).clicked() {
                            down = false;
                        }
                        let next = if down {
                            Step::KeyDown(vk)
                        } else {
                            Step::KeyUp(vk)
                        };
                        if next != step {
                            step = next;
                        }
                    }
                    Step::MouseDown(_) | Step::MouseUp(_) => {
                        let button = match step {
                            Step::MouseDown(b) | Step::MouseUp(b) => b,
                            _ => MouseBtn::Left,
                        };
                        let mut down = matches!(step, Step::MouseDown(_));
                        let mut picked = button;

                        ui.label(label("鼠标"));
                        for candidate in MouseBtn::ALL {
                            if w::segment(ui, candidate.cn(), picked == candidate).clicked() {
                                picked = candidate;
                            }
                        }
                        ui.add_space(3.0);
                        ui.label(label("状态"));
                        if w::segment(ui, "按下", down).clicked() {
                            down = true;
                        }
                        if w::segment(ui, "松开", !down).clicked() {
                            down = false;
                        }
                        step = if down {
                            Step::MouseDown(picked)
                        } else {
                            Step::MouseUp(picked)
                        };
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if w::prop_button(ui, "删除", true).clicked() {
                        action = Some(Act::Delete(index));
                    }
                    if w::prop_button(ui, "右移", true).clicked() {
                        action = Some(Act::Right(index));
                    }
                    if w::prop_button(ui, "左移", true).clicked() {
                        action = Some(Act::Left(index));
                    }
                    if w::prop_button(ui, "复制", true).clicked() {
                        action = Some(Act::Duplicate(index));
                    }
                });
            },
        );

        if step != original {
            self.profile.steps[index] = step;
            self.dirty = true;
        }
        if reassign {
            self.begin_capture(Capture::ReassignKey(index));
        }
        if let Some(act) = action {
            self.apply(act);
        }
    }

}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) {
            self.stop();
        }

        self.tick_capture();
        self.poll_driver();

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(t::BG))
            .show(ctx, |ui| self.draw(ui));

        if self.dirty {
            self.publish();
            self.profile.save();
            self.dirty = false;
        }

        ctx.request_repaint_after(Duration::from_millis(40));
    }
}

/// 后台轮询驱动状态；可用性变化时在后台重建注入器，界面不会卡。
fn spawn_driver_monitor(
    injector: Arc<Mutex<Injector>>,
    info: Arc<Mutex<DriverInfo>>,
    shared: Arc<Shared>,
) {
    std::thread::spawn(move || loop {
        // 播放中不探测：probe 会建/销驱动上下文，偶尔会让正在发的报文卡一下
        if shared.playing.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(3));
            continue;
        }

        let (ok, detail) = match crate::inject::probe() {
            Ok(detail) => (true, format!("驱动已生效：{detail}")),
            Err(err) => (false, format!("驱动未生效：{err}")),
        };

        let changed = {
            let guard = info.lock().unwrap();
            guard.ok != ok
        };
        // 只在“变可用”时重建注入器；偶发探测失败不代表现有连接坏了，
        // 每次都重建反而会打断正在进行的输入
        if changed && ok {
            *injector.lock().unwrap() = Injector::new();
        }
        let backend = injector.lock().unwrap().label.to_owned();

        {
            let mut guard = info.lock().unwrap();
            guard.ok = ok;
            guard.detail = detail;
            guard.backend = backend;
        }

        std::thread::sleep(Duration::from_secs(3));
    });
}

impl Drop for App {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(120));
    }
}

// ── 事件卡片（纯文字，紧凑）──────────────────────────────────────────────────

/// 卡片区中央的临时提示（等待按键 / 未找到窗口等）。
fn hint_toast(ui: &Ui, rect: Rect, text: &str) {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(11.5),
        t::TEXT_DIM,
    );
    let size = Vec2::new(galley.size().x + 26.0, 24.0);
    let pill = Rect::from_center_size(rect.center(), size);
    ui.painter().rect(
        pill,
        12.0,
        Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0xf4),
        t::stroke(1.0, t::INPUT_STROKE),
    );
    ui.painter().galley(
        Pos2::new(
            pill.center().x - galley.size().x * 0.5,
            pill.center().y - galley.size().y * 0.5,
        ),
        galley,
        t::TEXT_DIM,
    );
}

/// 卡片宽度：延时卡片更窄。
fn card_width(step: Step) -> f32 {
    match step {
        Step::Delay(_) => 44.0,
        Step::MouseDown(_) | Step::MouseUp(_) => 54.0,
        _ => 64.0,
    }
}

fn card(ui: &mut Ui, step: Step, selected: bool, active: bool) -> egui::Response {
    let (line1, line2) = match step {
        Step::MouseDown(b) => (b.cn().to_owned(), "按下".to_owned()),
        Step::MouseUp(b) => (b.cn().to_owned(), "松开".to_owned()),
        Step::KeyDown(vk) => (keys::name(vk), "按下".to_owned()),
        Step::KeyUp(vk) => (keys::name(vk), "松开".to_owned()),
        Step::Delay(ms) => (ms.to_string(), "毫秒".to_owned()),
    };
    // 延时卡片比鼠标/按键卡片更窄、更浅
    let is_delay = matches!(step, Step::Delay(_));
    let width = card_width(step);
    let chars = line1.chars().count();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 44.0), Sense::click());

    let fill = if is_delay {
        if selected {
            t::ACCENT_DIM
        } else if resp.hovered() {
            t::CARD_SOFT_HOVER
        } else {
            t::CARD_SOFT
        }
    } else if selected {
        t::CARD_SEL
    } else if resp.hovered() {
        t::CARD_HOVER
    } else {
        t::CARD
    };
    let stroke = if is_delay {
        if selected || active {
            t::stroke(1.4, t::ACCENT)
        } else {
            t::stroke(1.0, t::INPUT_STROKE)
        }
    } else if selected {
        t::stroke(1.4, t::ACCENT_SOFT)
    } else if active {
        t::stroke(1.6, t::ACCENT)
    } else {
        Stroke::NONE
    };
    let main_color = if is_delay { t::CARD_SOFT_TEXT } else { t::CARD_TEXT };
    let sub_color = if is_delay {
        t::CARD_SOFT_TEXT.gamma_multiply(0.8)
    } else {
        t::CARD_SUB
    };

    {
        let painter = ui.painter();
        painter.rect(rect, 7.0, fill, stroke);
        let font = if is_delay {
            13.0
        } else if chars <= 5 {
            13.5
        } else if chars <= 8 {
            11.0
        } else {
            9.5
        };
        painter.text(
            rect.center() + Vec2::new(0.0, -8.4),
            Align2::CENTER_CENTER,
            &line1,
            FontId::proportional(font),
            main_color,
        );
        painter.text(
            rect.center() + Vec2::new(0.0, 10.4),
            Align2::CENTER_CENTER,
            &line2,
            FontId::proportional(10.5),
            sub_color,
        );
    }

    resp.on_hover_text(describe(step))
}

fn describe(step: Step) -> String {
    match step {
        Step::MouseDown(b) => format!("鼠标{} 按下", b.cn()),
        Step::MouseUp(b) => format!("鼠标{} 松开", b.cn()),
        Step::KeyDown(vk) => format!("{} 按下", keys::name(vk)),
        Step::KeyUp(vk) => format!("{} 松开", keys::name(vk)),
        Step::Delay(ms) => format!("延时 {ms} 毫秒"),
    }
}
