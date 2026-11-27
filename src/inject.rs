//! 键鼠注入层（Interception 驱动优先，SendInput 兜底）。
//!
//! 首选 Interception 驱动（与 Python 原项目一致，内核级模拟，游戏无法区分），
//! 驱动 / dll 不可用时自动回退到 Windows SendInput，保证界面与流程仍可用。

use std::ffi::c_void;
use std::path::PathBuf;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_SCANCODE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEINPUT,
};

use crate::keys;
use crate::model::{MouseBtn, Step};

// ── 内置 interception.dll ─────────────────────────────────────────────────────

/// 编译进 exe 的 interception.dll，程序运行时释放到本地目录，单 exe 即可使用。
pub(crate) const DLL_BYTES: &[u8] = include_bytes!("../assets/interception.dll");

/// 释放内置 dll 并返回它的路径。
pub fn bundled_dll() -> Option<PathBuf> {
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("RocoPilot");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("interception.dll");
    let same = std::fs::read(&path)
        .map(|bytes| bytes == DLL_BYTES)
        .unwrap_or(false);
    if !same {
        std::fs::write(&path, DLL_BYTES).ok()?;
    }
    Some(path)
}

// ── Interception C API ────────────────────────────────────────────────────────

#[repr(C)]
struct KeyStroke {
    code: u16,
    state: u16,
    information: u32,
}

/// 与 interception.h 的 InterceptionMouseStroke 完全一致：
/// state / flags / rolling 三个 16 位字段（rolling 是 short，后面有 2 字节对齐填充），
/// 然后才是 x / y。之前少了 state 字段，x/y 落在错误偏移上，
/// 点击能用（只用到 state），移动却会乱飞。
#[repr(C)]
struct MouseStroke {
    state: u16,
    flags: u16,
    rolling: i16,
    x: i32,
    y: i32,
    information: u32,
}

const KEY_DOWN: u16 = 0x00;
const KEY_UP: u16 = 0x01;
const KEY_E0: u16 = 0x02;

const M_LEFT_DOWN: u16 = 0x001;
const M_LEFT_UP: u16 = 0x002;
const M_RIGHT_DOWN: u16 = 0x004;
const M_RIGHT_UP: u16 = 0x008;
const M_MIDDLE_DOWN: u16 = 0x010;
const M_MIDDLE_UP: u16 = 0x020;
/// INTERCEPTION_MOUSE_MOVE_RELATIVE：flags 为 0 时 x/y 就是相对位移
const M_MOVE: u16 = 0x000;

type Predicate = unsafe extern "C" fn(i32) -> i32;

unsafe extern "C" fn pred_none(_device: i32) -> i32 {
    0
}

#[derive(Clone)]
struct InterceptionApi {
    _lib: std::sync::Arc<libloading::Library>,
    create_context: unsafe extern "C" fn() -> *mut c_void,
    destroy_context: unsafe extern "C" fn(*mut c_void),
    set_filter: unsafe extern "C" fn(*mut c_void, Option<Predicate>, u16),
    send: unsafe extern "C" fn(*mut c_void, i32, *const c_void, u32) -> i32,
    is_keyboard: unsafe extern "C" fn(i32) -> i32,
    is_mouse: unsafe extern "C" fn(i32) -> i32,
}

impl InterceptionApi {
    fn load() -> Result<Self, String> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(bundled) = bundled_dll() {
            candidates.push(bundled);
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("interception.dll"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("interception.dll"));
        }
        candidates.push(PathBuf::from("interception.dll"));

        let mut last_err = String::from("未找到 interception.dll");
        for path in candidates {
            let lib = match unsafe { libloading::Library::new(&path) } {
                Ok(lib) => lib,
                Err(e) => {
                    last_err = e.to_string();
                    continue;
                }
            };
            let lib = std::sync::Arc::new(lib);
            unsafe {
                let create_context = match lib.get(b"interception_create_context\0") {
                    Ok(f) => *f,
                    Err(e) => {
                        last_err = e.to_string();
                        continue;
                    }
                };
                let destroy_context = *lib
                    .get::<unsafe extern "C" fn(*mut c_void)>(b"interception_destroy_context\0")
                    .map_err(|e| e.to_string())?;
                let set_filter = *lib
                    .get::<unsafe extern "C" fn(*mut c_void, Option<Predicate>, u16)>(
                        b"interception_set_filter\0",
                    )
                    .map_err(|e| e.to_string())?;
                let send = *lib
                    .get::<unsafe extern "C" fn(*mut c_void, i32, *const c_void, u32) -> i32>(
                        b"interception_send\0",
                    )
                    .map_err(|e| e.to_string())?;
                let receive = *lib
                    .get::<unsafe extern "C" fn(*mut c_void, i32, *mut c_void, u32) -> i32>(
                        b"interception_receive\0",
                    )
                    .map_err(|e| e.to_string())?;
                let is_keyboard = *lib                    .get::<unsafe extern "C" fn(i32) -> i32>(b"interception_is_keyboard\0")
                    .map_err(|e| e.to_string())?;
                let is_mouse = *lib
                    .get::<unsafe extern "C" fn(i32) -> i32>(b"interception_is_mouse\0")
                    .map_err(|e| e.to_string())?;

                return Ok(Self {
                    _lib: lib,
                    create_context,
                    destroy_context,
                    set_filter,
                    send,
                    is_keyboard,
                    is_mouse,
                });
            }
        }
        Err(last_err)
    }
}

// ── 驱动状态检测 ──────────────────────────────────────────────────────────────

/// 驱动是否生效：能创建上下文，且能找到键盘 / 鼠标设备。
pub fn probe() -> Result<String, String> {
    let api = InterceptionApi::load()?;
    let ctx = unsafe { (api.create_context)() };
    if ctx.is_null() {
        return Err("驱动未安装或未启动".to_owned());
    }
    let mut keyboard = 0;
    let mut mouse = 0;
    for device in 1..=10 {
        if unsafe { (api.is_keyboard)(device) } != 0 {
            keyboard += 1;
        }
    }
    for device in 11..=20 {
        if unsafe { (api.is_mouse)(device) } != 0 {
            mouse += 1;
        }
    }
    unsafe { (api.destroy_context)(ctx) };
    if keyboard == 0 {
        return Err("未发现键盘设备（驱动未生效）".to_owned());
    }
    Ok(format!("键盘 {keyboard} · 鼠标 {mouse}"))
}

// ── 注入 ──────────────────────────────────────────────────────────────────────

struct Interception {
    api: InterceptionApi,
    ctx: *mut c_void,
    keyboard: i32,
    mouse: i32,
}

impl Interception {
    fn open() -> Result<Self, String> {
        let api = InterceptionApi::load()?;
        let ctx = unsafe { (api.create_context)() };
        if ctx.is_null() {
            return Err("驱动未安装或未以管理员身份运行".to_owned());
        }
        // 只发送、不拦截：filter = 0，避免影响正常键鼠输入
        unsafe { (api.set_filter)(ctx, Some(pred_none), 0) };

        let mut keyboard = -1;
        for device in 1..=10 {
            if unsafe { (api.is_keyboard)(device) } != 0 {
                keyboard = device;
                break;
            }
        }
        let mut mouse = -1;
        for device in 11..=20 {
            if unsafe { (api.is_mouse)(device) } != 0 {
                mouse = device;
                break;
            }
        }
        if keyboard < 0 || mouse < 0 {
            unsafe { (api.destroy_context)(ctx) };
            return Err("未发现可用的键盘/鼠标设备".to_owned());
        }

        Ok(Self {
            api,
            ctx,
            keyboard,
            mouse,
        })
    }

    fn key(&mut self, vk: u32, down: bool) -> bool {
        let mut state = if down { KEY_DOWN } else { KEY_UP };
        if keys::is_extended(vk) {
            state |= KEY_E0;
        }
        let stroke = KeyStroke {
            code: keys::scan(vk),
            state,
            information: 0,
        };
        let sent = unsafe {
            (self.api.send)(
                self.ctx,
                self.keyboard,
                &stroke as *const _ as *const c_void,
                1,
            )
        };
        sent == 1
    }

    fn mouse(&mut self, button: MouseBtn, down: bool) -> bool {
        let flags = match (button, down) {
            (MouseBtn::Left, true) => M_LEFT_DOWN,
            (MouseBtn::Left, false) => M_LEFT_UP,
            (MouseBtn::Right, true) => M_RIGHT_DOWN,
            (MouseBtn::Right, false) => M_RIGHT_UP,
            (MouseBtn::Middle, true) => M_MIDDLE_DOWN,
            (MouseBtn::Middle, false) => M_MIDDLE_UP,
        };
        let stroke = MouseStroke {
            state: flags,
            flags: 0,
            rolling: 0,
            x: 0,
            y: 0,
            information: 0,
        };
        let sent = unsafe {
            (self.api.send)(
                self.ctx,
                self.mouse,
                &stroke as *const _ as *const c_void,
                1,
            )
        };
        sent == 1
    }

    /// 相对移动光标：走驱动，游戏能收到真正的鼠标移动事件（SetCursorPos 收不到）。
    fn move_rel(&mut self, dx: i32, dy: i32) -> bool {
        let stroke = MouseStroke {
            state: 0,
            flags: M_MOVE,
            rolling: 0,
            x: dx,
            y: dy,
            information: 0,
        };
        let sent = unsafe {
            (self.api.send)(
                self.ctx,
                self.mouse,
                &stroke as *const _ as *const c_void,
                1,
            )
        };
        sent == 1
    }
}

impl Drop for Interception {
    fn drop(&mut self) {
        unsafe { (self.api.destroy_context)(self.ctx) };
    }
}

// 上下文指针只在播放线程内通过 Mutex 串行访问
unsafe impl Send for Interception {}
unsafe impl Sync for Interception {}

// ── SendInput 兜底 ────────────────────────────────────────────────────────────

fn send_input_key(vk: u32, down: bool) -> bool {
    let mut flags = KEYEVENTF_SCANCODE;
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    if keys::is_extended(vk) {
        flags |= 0x0001; // KEYEVENTF_EXTENDEDKEY
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: keys::scan(vk),
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) == 1 }
}

fn send_input_mouse(button: MouseBtn, down: bool) -> bool {
    let flags = match (button, down) {
        (MouseBtn::Left, true) => MOUSEEVENTF_LEFTDOWN,
        (MouseBtn::Left, false) => MOUSEEVENTF_LEFTUP,
        (MouseBtn::Right, true) => MOUSEEVENTF_RIGHTDOWN,
        (MouseBtn::Right, false) => MOUSEEVENTF_RIGHTUP,
        (MouseBtn::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
        (MouseBtn::Middle, false) => MOUSEEVENTF_MIDDLEUP,
    };
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) == 1 }
}

/// 相对移动（SendInput 兜底）：同样会产生真实的鼠标移动消息。
fn send_input_move(dx: i32, dy: i32) -> bool {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: MOUSEEVENTF_MOVE,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) == 1 }
}

// ── 对外接口 ──────────────────────────────────────────────────────────────────

pub struct Injector {
    interception: Option<Interception>,
    pub label: &'static str,
    pub detail: String,
}

impl Injector {
    pub fn new() -> Self {
        match Interception::open() {
            Ok(interception) => Self {
                interception: Some(interception),
                label: "Interception 驱动",
                detail: "驱动级注入已就绪".to_owned(),
            },
            Err(err) => Self {
                interception: None,
                label: "SendInput 回退",
                detail: format!("Interception 不可用：{err}"),
            },
        }
    }

    /// 驱动是否可用（不可用时走 SendInput 兜底）。
    pub fn ready(&self) -> bool {
        self.interception.is_some()
    }

    /// 相对移动光标（驱动优先）。
    pub fn move_relative(&mut self, dx: i32, dy: i32) -> bool {
        match self.interception.as_mut() {
            Some(i) => i.move_rel(dx, dy),
            None => send_input_move(dx, dy),
        }
    }

    pub fn execute(&mut self, step: Step) -> bool {        match step {
            Step::KeyDown(vk) => match self.interception.as_mut() {
                Some(i) => i.key(vk, true),
                None => send_input_key(vk, true),
            },
            Step::KeyUp(vk) => match self.interception.as_mut() {
                Some(i) => i.key(vk, false),
                None => send_input_key(vk, false),
            },
            Step::MouseDown(b) => match self.interception.as_mut() {
                Some(i) => i.mouse(b, true),
                None => send_input_mouse(b, true),
            },
            Step::MouseUp(b) => match self.interception.as_mut() {
                Some(i) => i.mouse(b, false),
                None => send_input_mouse(b, false),
            },
            Step::Delay(_) => true,
        }
    }
}
