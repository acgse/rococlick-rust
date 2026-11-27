use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::inject::Injector;
use crate::model::{Step, Tuning};
use crate::window;

/// 开始播放需要的参数（界面维护一份快照给后台热键线程用）。
#[derive(Clone, Default, Debug)]
pub struct PlayRequest {
    pub steps: Vec<Step>,
    pub window_keyword: String,
    pub tuning: Tuning,
}

/// 极简随机数（xorshift），用于延时随机化和鼠标抖动，不引第三方库。
struct Rng(u64);

impl Rng {
    fn new() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e37_79b9_7f4a_7c15);
        Self(seed ^ ((std::process::id() as u64) << 32) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// 闭区间 [lo, hi]
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        let span = (hi - lo + 1).max(1) as u64;
        lo + (self.next() % span) as i32
    }

    /// [0, 1) 的浮点随机数
    fn unit(&mut self) -> f32 {
        (self.next() >> 11) as f32 / (1u64 << 53) as f32
    }
}

#[derive(Default)]
pub struct Shared {
    pub playing: AtomicBool,
    pub stop: AtomicBool,
    pub step: AtomicI32,
    ctx: Mutex<Option<egui::Context>>,
}

impl Shared {
    pub fn attach(&self, ctx: egui::Context) {
        *self.ctx.lock().unwrap() = Some(ctx);
    }

    fn wake(&self) {
        if let Some(ctx) = self.ctx.lock().unwrap().as_ref() {
            ctx.request_repaint();
        }
    }
}

/// 找游戏窗口并切到前台，然后开始播放。返回是否成功开始。
pub fn begin(shared: &Arc<Shared>, injector: &Arc<Mutex<Injector>>, req: PlayRequest) -> bool {
    if req.steps.is_empty() {
        return false;
    }
    let keyword = req.window_keyword.trim().to_owned();
    let target = if keyword.is_empty() {
        0
    } else {
        match window::find_best(&keyword) {
            Some((hwnd, _)) => {
                window::activate(hwnd);
                hwnd
            }
            None => return false,
        }
    };
    start(shared.clone(), injector.clone(), req.steps, req.tuning, target);
    true
}

/// 播放事件序列：一直循环到手动停止；焦点不在目标窗口时跳过键鼠事件。
fn start(
    shared: Arc<Shared>,
    injector: Arc<Mutex<Injector>>,
    steps: Vec<Step>,
    tuning: Tuning,
    focus: isize,
) {
    if shared.playing.swap(true, Ordering::SeqCst) {
        return;
    }
    shared.stop.store(false, Ordering::SeqCst);
    shared.step.store(-1, Ordering::SeqCst);

    thread::spawn(move || {
        let mut held: Vec<Step> = Vec::new();
        let mut rng = Rng::new();
        // 一轮 = 随机 4~8 个圆内点，然后第 5~9 次回到圆心点一下，再开下一轮
        let mut round_left = rng.range(4, 8);
        // 当前累计偏移（相对圆心）。自己记账，不读系统光标——
        // 游戏锁光标/指针加速时读出来的位置不可靠，会导致净位移不为 0、镜头一直往一边转。
        let mut cur = (0i32, 0i32);
        // 光标已经在上一段延时里提前挪好了，按下时直接点
        let mut prepared = false;

        // 等目标窗口切换到前台后再开始
        thread::sleep(Duration::from_millis(100));

        'outer: loop {
            for (index, step) in steps.iter().copied().enumerate() {
                if shared.stop.load(Ordering::Relaxed) {
                    break 'outer;
                }
                shared.step.store(index as i32, Ordering::Relaxed);

                if let Step::Delay(ms) = step {
                    // 每个延时再叠加一段随机量，避免节奏完全死板
                    let extra = rng.range(tuning.delay_min, tuning.delay_max);
                    let total = (ms as i64 + extra as i64).clamp(0, 600_000) as u32;
                    // 下一个是左键按下：先趁这段延时把光标挪到随机点，
                    // 延时只睡剩下的时间，按下时刻就不会被挪鼠标拖后，按键节奏不变
                    // （序列结尾的下一个就是开头的第一步，要跨圈判断）
                    let next = steps.get(index + 1).or_else(|| steps.first());
                    let mut spent = 0u32;
                    if matches!(next, Some(Step::MouseDown(_))) && window::is_focused(focus) {
                        if let Ok(mut inj) = injector.lock() {
                            spent = prepare_click(
                                &mut inj,
                                &mut rng,
                                tuning,
                                &mut round_left,
                                &mut cur,
                                false,
                            );
                        }
                        prepared = true;
                    }
                    if !sleep_ms(total.saturating_sub(spent), &shared.stop) {
                        break 'outer;
                    }
                    continue;
                }

                // 焦点必须在游戏窗口上，否则这一次不点击也不按键
                if !window::is_focused(focus) {
                    prepared = false;
                    continue;
                }
                if shared.stop.load(Ordering::Relaxed) {
                    break 'outer;
                }

                if let Some(release) = step.hold_key() {
                    held.push(release);
                } else if let Some(pos) = held.iter().position(|h| *h == step) {
                    held.remove(pos);
                }

                if let Ok(mut inj) = injector.lock() {
                    // 前面没有延时可用时，只能在这一刻挪光标（稍慢一点）
                    if matches!(step, Step::MouseDown(_)) && !prepared {
                        prepare_click(
                            &mut inj,
                            &mut rng,
                            tuning,
                            &mut round_left,
                            &mut cur,
                            true,
                        );
                    }
                    prepared = false;
                    inj.execute(step);
                }

                // 相邻报文之间留一点间隙，避免驱动/系统合并
                thread::sleep(Duration::from_millis(2));
            }
            // 最小轮间隔：防止无延时序列把输入队列刷爆
            if !sleep_ms(30, &shared.stop) {
                break 'outer;
            }
        }

        // 停止时补发松开，避免按键或鼠标卡在按下状态
        if let Ok(mut inj) = injector.lock() {
            for release in held.iter().rev() {
                inj.execute(*release);
            }
        }
        shared.step.store(-1, Ordering::Relaxed);
        shared.playing.store(false, Ordering::SeqCst);
        window::trace("player_exit");
        shared.wake();
    });
}

/// 把光标挪到本次点击的随机点（圆内均匀随机，一轮 4~8 次后回圆心）。
/// 返回挪动花掉的毫秒数，方便调用方从延时里扣掉，保持按键节奏不变。
fn prepare_click(
    inj: &mut Injector,
    rng: &mut Rng,
    tuning: Tuning,
    round_left: &mut i32,
    cur: &mut (i32, i32),
    settle: bool,
) -> u32 {
    let t0 = Instant::now();
    let target = if *round_left > 0 {
        *round_left -= 1;
        disc_offset(rng, tuning.jitter_radius)
    } else {
        *round_left = rng.range(4, 8);
        (0, 0)
    };
    // 只发「目标 - 当前」这一段相对位移：累计值自己记账，
    // 一轮结束时正好回到 0，净位移为 0，镜头不会越点越偏
    send_offset(inj, target.0 - cur.0, target.1 - cur.1);
    *cur = target;
    if settle {
        // 没有延时可用时，给目标程序一点时间把光标/准星跟过来
        thread::sleep(Duration::from_millis(35));
    }
    window::trace(&format!("click d=({},{})", target.0, target.1));
    t0.elapsed().as_millis().min(2_000) as u32
}

/// 半径 radius 的圆内均匀随机偏移：半径按 sqrt(u) 取样，
/// 直接按 u 取会让点挤在圆心。
fn disc_offset(rng: &mut Rng, radius: i32) -> (i32, i32) {
    let r = radius.max(0) as f32;
    if r <= 0.0 {
        return (0, 0);
    }
    let rad = r * rng.unit().sqrt();
    let ang = rng.unit() * std::f32::consts::TAU;
    let dx = (rad * ang.cos()).round() as i32;
    let dy = (rad * ang.sin()).round() as i32;
    let limit = radius.max(0);
    (dx.clamp(-limit, limit), dy.clamp(-limit, limit))
}

/// 发一段相对位移：拆成每段不超过 40 像素，总和精确等于 (dx, dy)。
/// 只用相对移动（驱动 / SendInput），不用 SetCursorPos——
/// 后者不产生鼠标移动消息，用 Raw Input 的游戏完全感知不到，
/// 而且游戏锁光标时它还会让「读回来的位置」与真实位移对不上。
fn send_offset(inj: &mut Injector, dx: i32, dy: i32) {
    if dx == 0 && dy == 0 {
        return;
    }
    let steps = ((dx.abs().max(dy.abs()) as f32) / 40.0).ceil().max(1.0) as i32;
    let (mut sx, mut sy) = (0, 0);
    for i in 1..=steps {
        let want_x = (dx as f32 * i as f32 / steps as f32).round() as i32;
        let want_y = (dy as f32 * i as f32 / steps as f32).round() as i32;
        if !inj.move_relative(want_x - sx, want_y - sy) {
            return;
        }
        sx = want_x;
        sy = want_y;
        thread::sleep(Duration::from_millis(4));
    }
}

/// 精确睡眠：按截止时间推进，睡眠为主、最后 3 毫秒自旋，
/// 既不会因为系统定时器精度（默认 15.6ms）把延时拖长，也不占 CPU。
fn sleep_ms(ms: u32, stop: &AtomicBool) -> bool {
    let deadline = Instant::now() + Duration::from_millis(ms.min(600_000) as u64);
    loop {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let left = deadline - now;
        if left > Duration::from_millis(3) {
            thread::sleep(left.min(Duration::from_millis(10)));
        } else {
            std::hint::spin_loop();
        }
    }
}
