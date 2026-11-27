//! 全局热键：后台线程安装低级键盘钩子（WH_KEYBOARD_LL），事件驱动。
//!
//! 不用 GetAsyncKeyState 轮询：游戏独占全屏 / 抓原始输入时，系统异步键状态常常
//! 卡在“按下”不还原，导致 F8 只有第一次有效、之后必须狂按才偶尔响应。
//! 低级键盘钩子由系统在输入分发前回调，不依赖焦点和异步状态，稳定得多。
//! 钩子安装失败时自动退回轮询。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, RegisterHotKey};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, PeekMessageW, SetWindowsHookExW, UnhookWindowsHookEx, KBDLLHOOKSTRUCT,
    PM_REMOVE, WH_KEYBOARD_LL, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::inject::Injector;
use crate::player::{self, PlayRequest, Shared};

/// MOD_NOREPEAT：按住 F8 只算一次
const MOD_NOREPEAT: u32 = 0x4000;
const HOTKEY_ID: i32 = 1;

const FIRST_VK: usize = 0x08;
const LAST_VK: usize = 0xFF;
const HC_ACTION: i32 = 0;

/// F8：开始 / 停止。
pub const TOGGLE_KEY: u32 = 0x77;

/// 界面与监听线程共享的状态。
#[derive(Default)]
pub struct Hotkeys {
    /// 按下的虚拟键码（只记录“按下”，界面只在指派按键时消费）。
    queue: Mutex<Vec<u32>>,
    capturing: AtomicBool,
    resync: AtomicBool,
}

impl Hotkeys {
    /// 指派按键期间不响应 F8，避免一边改键一边开关播放。
    pub fn set_capturing(&self, on: bool) {
        self.capturing.store(on, Ordering::SeqCst);
        if on {
            self.resync.store(true, Ordering::SeqCst);
        }
    }

    /// 取出待处理的按键（仅用于给卡片指派按键）。
    pub fn drain(&self) -> Vec<u32> {
        std::mem::take(&mut *self.queue.lock().unwrap())
    }
}

/// 钩子回调与监听线程共用的上下文。
struct Ctx {
    shared: Arc<Shared>,
    injector: Arc<Mutex<Injector>>,
    request: Arc<Mutex<PlayRequest>>,
    state: Arc<Hotkeys>,
    pending: AtomicBool,
    /// F8 当前是否处于按下状态（过滤键盘自动重复，否则按住一会儿会连续开关）
    f8_down: AtomicBool,
    last_stop: Mutex<Instant>,
    /// 热键与钩子可能同时触发同一次按键，用它去重
    last_toggle: Mutex<Instant>,
    /// 钩子最近一次收到按键的时间（毫秒，相对 EPOCH），用来判断钩子是否还活着
    last_evt: std::sync::atomic::AtomicU32,
}

/// 单调时钟起点
static EPOCH: OnceLock<Instant> = OnceLock::new();

fn now_ms() -> u32 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u32
}

static CTX: OnceLock<Arc<Ctx>> = OnceLock::new();

/// 低级键盘钩子回调：只记录事件 + 标记待处理，重活留给监听线程做。
unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        let is_down_evt =
            wparam == WM_KEYDOWN as WPARAM || wparam == WM_SYSKEYDOWN as WPARAM;
        let is_up_evt = wparam == WM_KEYUP as WPARAM || wparam == WM_SYSKEYUP as WPARAM;

        if is_down_evt || is_up_evt {
            if let Some(ctx) = CTX.get() {
                ctx.last_evt.store(now_ms(), Ordering::Relaxed);
                let vk = kb.vkCode;
                if is_down_evt {
                    if let Ok(mut q) = ctx.state.queue.lock() {
                        q.push(vk);
                    }
                }
                if vk == TOGGLE_KEY {
                    if is_down_evt {
                        // 只认第一次按下，忽略按住产生的重复事件
                        if !ctx.f8_down.swap(true, Ordering::SeqCst) {
                            ctx.pending.store(true, Ordering::SeqCst);
                        }
                    } else {
                        ctx.f8_down.store(false, Ordering::SeqCst);
                    }
                }
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// 响应一次 F8：播放中则停止，否则开始；指派按键时取消指派。
fn toggle(ctx: &Ctx) {
    // 热键消息和低级钩子可能都报同一次按键，200ms 内只认一次
    {
        let mut last = ctx.last_toggle.lock().unwrap();
        if last.elapsed() < Duration::from_millis(200) {
            return;
        }
        *last = Instant::now();
    }
    if ctx.state.capturing.load(Ordering::SeqCst) {
        // 指派中按 F8 = 取消指派（等效 Esc），绝不悄悄失灵
        if let Ok(mut q) = ctx.state.queue.lock() {
            q.push(0x1B);
        }
        return;
    }
    if ctx.shared.playing.load(Ordering::SeqCst) {
        ctx.shared.stop.store(true, Ordering::SeqCst);
        *ctx.last_stop.lock().unwrap() = Instant::now();
        crate::window::trace("f8_stop");
    } else {
        let recent = ctx.last_stop.lock().unwrap().elapsed() < Duration::from_millis(350);
        if recent {
            // 刚停下就连按，不重新开始（否则看起来像停不住）
            return;
        }
        crate::window::trace("f8_start");
        let req = ctx.request.lock().unwrap().clone();
        player::begin(&ctx.shared, &ctx.injector, req);
    }
}

/// 钩子不可用时的兜底：轮询异步键状态。
fn poll_async(ctx: &Ctx, prev: &mut [bool; 256]) {
    for vk in FIRST_VK..=LAST_VK {
        let raw = unsafe { GetAsyncKeyState(vk as i32) as u16 };
        let now_down = raw & 0x8000 != 0;
        let tapped = raw & 0x0001 != 0;
        let was = prev[vk];

        let mut pressed = false;
        if now_down != was {
            prev[vk] = now_down;
            pressed = now_down;
            if now_down {
                if let Ok(mut q) = ctx.state.queue.lock() {
                    q.push(vk as u32);
                }
            }
        } else if tapped {
            if !now_down && !was {
                if let Ok(mut q) = ctx.state.queue.lock() {
                    q.push(vk as u32);
                }
            }
            pressed = true;
        }

        if pressed && vk as u32 == TOGGLE_KEY {
            toggle(ctx);
        }
    }
}

pub fn spawn(
    shared: Arc<Shared>,
    injector: Arc<Mutex<Injector>>,
    request: Arc<Mutex<PlayRequest>>,
    state: Arc<Hotkeys>,
) {
    let ctx = Ctx {
        shared,
        injector,
        request,
        state,
        pending: AtomicBool::new(false),
        f8_down: AtomicBool::new(false),
        last_stop: Mutex::new(Instant::now() - Duration::from_secs(5)),
        last_toggle: Mutex::new(Instant::now() - Duration::from_secs(5)),
        last_evt: std::sync::atomic::AtomicU32::new(0),
    };
    if CTX.set(Arc::new(ctx)).is_err() {
        return;
    }

    std::thread::spawn(move || {
        let mut hhk = unsafe {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), std::ptr::null_mut(), 0)
        };
        crate::window::trace(if hhk.is_null() {
            "hook 安装失败，退回轮询"
        } else {
            "hook 已安装"
        });

        // 双保险：系统性热键（不依赖钩子）+ 低级钩子（热键注册不上时兜底）
        unsafe { RegisterHotKey(std::ptr::null_mut(), HOTKEY_ID, MOD_NOREPEAT, TOGGLE_KEY) };
        crate::window::trace("hotkey 注册完成");

        let mut prev = [false; 256];
        loop {
            let ctx = CTX.get().unwrap();

            let mut msg: windows_sys::Win32::UI::WindowsAndMessaging::MSG =
                unsafe { std::mem::zeroed() };
            let mut got_hot = false;
            // 泵消息：钩子回调和 WM_HOTKEY 都要靠它送进来
            while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
                if msg.message == WM_HOTKEY {
                    got_hot = true;
                }
            }
            if got_hot && !hhk.is_null() {
                // 热键收到了 F8、但钩子 2 秒内一条按键都没收到：钩子大概被摘掉了，
                // 顺手重挂一次（只在按 F8 这一下做，平时零开销）
                if now_ms().wrapping_sub(ctx.last_evt.load(Ordering::Relaxed)) > 2000 {
                    crate::window::trace("收到热键但钩子无声，重挂钩子");
                    unsafe { UnhookWindowsHookEx(hhk) };
                    hhk = unsafe {
                        SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), std::ptr::null_mut(), 0)
                    };
                    // 重挂前可能漏掉了按键抬起，清掉按下状态免得卡住
                    ctx.f8_down.store(false, Ordering::SeqCst);
                    ctx.last_evt.store(now_ms(), Ordering::Relaxed);
                }
            }
            if got_hot || ctx.pending.swap(false, Ordering::SeqCst) {
                // 开始播放要切前台等重活，绝不能卡住钩子线程（否则钩子会被系统摘掉）
                let worker = ctx.clone();
                std::thread::spawn(move || toggle(&worker));
            }
            if hhk.is_null() {
                poll_async(ctx, &mut prev);
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    });
}
