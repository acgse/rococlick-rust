//! 游戏窗口查找，行为与 Python 项目 core/window.py 一致：
//! 枚举可见、未最小化的窗口，标题包含关键字。
//!
//! 同时存在多个匹配窗口时的选择顺序：
//! 1. 当前前台窗口命中的话就用它（最符合直觉：你正在看的那个）；
//! 2. 否则取客户区面积最大的那个（真正的游戏主窗口，而不是启动器/公告）。

use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetAncestor, GetClientRect, GetForegroundWindow,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    PeekMessageW, SetForegroundWindow, ShowWindow, GA_ROOT, MSG, PM_NOREMOVE, SW_RESTORE,
};

// windows-sys 0.59 未导出，手动声明（user32 已链接）
#[link(name = "user32")]
extern "system" {
    fn AttachThreadInput(id_attach: u32, id_attach_to: u32, attach: i32) -> i32;
}

pub fn title(hwnd: isize) -> String {
    let h = hwnd as HWND;
    let len = unsafe { GetWindowTextLengthW(h) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

struct Search {
    needle: String,
    hits: Vec<(isize, String)>,
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let search = &mut *(lparam as *mut Search);
    if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
        return 1;
    }
    let text = title(hwnd as isize);
    if !text.is_empty() && text.to_lowercase().contains(&search.needle) {
        search.hits.push((hwnd as isize, text));
    }
    1
}

/// 所有标题包含关键字的可见窗口（按 Z 序）。
pub fn matches(keyword: &str) -> Vec<(isize, String)> {
    let needle = keyword.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut search = Search {
        needle,
        hits: Vec::new(),
    };
    unsafe { EnumWindows(Some(enum_proc), &mut search as *mut _ as LPARAM) };
    search.hits
}

fn client_area(hwnd: isize) -> i64 {
    let mut rect: RECT = unsafe { std::mem::zeroed() };
    if unsafe { GetClientRect(hwnd as HWND, &mut rect) } == 0 {
        return 0;
    }
    (rect.right - rect.left) as i64 * (rect.bottom - rect.top) as i64
}

/// 选出最可能的游戏主窗口。
pub fn find_best(keyword: &str) -> Option<(isize, String)> {
    let hits = matches(keyword);
    if hits.is_empty() {
        return None;
    }
    let foreground = unsafe { GetForegroundWindow() } as isize;
    if let Some(found) = hits.iter().find(|(hwnd, _)| *hwnd == foreground) {
        trace(&format!("find_best hits={} pick={} (前台)", hits.len(), found.0));
        return Some((found.0, found.1.clone()));
    }
    let best = hits.into_iter().max_by_key(|(hwnd, _)| client_area(*hwnd));
    if let Some((hwnd, _)) = &best {
        trace(&format!("find_best pick={} (客户区最大)", hwnd));
    }
    best
}

/// 当前前台窗口句柄。
pub fn foreground() -> isize {
    unsafe { GetForegroundWindow() as isize }
}

/// 焦点是否在指定窗口上（考虑子窗口）。
pub fn is_focused(hwnd: isize) -> bool {
    if hwnd == 0 {
        return true;
    }
    let foreground = foreground();
    if foreground == 0 {
        return false;
    }
    if foreground == hwnd {
        return true;
    }
    unsafe { GetAncestor(foreground as HWND, GA_ROOT) as isize == hwnd }
}

/// 最小化时先还原，再切到前台（用 AttachThreadInput 绕过前台锁定）。
pub fn activate(hwnd: isize) {
    let h = hwnd as HWND;
    unsafe {
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        let before = GetForegroundWindow() as isize;
        // 经典做法：把自己的线程附加到目标窗口的线程，再抢前台
        let mut pid = 0u32;
        let target_thread = GetWindowThreadProcessId(h, &mut pid);
        let current = GetCurrentThreadId();
        let attached = target_thread != 0 && target_thread != current;
        if attached {
            // AttachThreadInput 要求调用线程已有消息队列（热键线程是纯轮询线程，先建队列）
            let mut msg: MSG = std::mem::zeroed();
            PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            AttachThreadInput(current, target_thread, 1);
        }
        BringWindowToTop(h);
        SetForegroundWindow(h);
        if attached {
            AttachThreadInput(current, target_thread, 0);
        }

        // 兜底 1：置顶再取消置顶，绕过前台锁定把窗口抬到 Z 序最前
        if GetForegroundWindow() as isize != hwnd {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE,
                SWP_NOSIZE,
            };
            SetWindowPos(
                h,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            SetWindowPos(
                h,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            SetForegroundWindow(h);
        }

        // 兜底 2：模拟一次 Alt 键解除前台锁定再抢前台
        if GetForegroundWindow() as isize != hwnd {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                keybd_event, KEYEVENTF_KEYUP, VK_MENU,
            };
            keybd_event(VK_MENU as u8, 0, 0, 0);
            SetForegroundWindow(h);
            keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
        }
        trace(&format!(
            "activate target={hwnd} fg_before={before} fg_after={} attached={attached}",
            GetForegroundWindow() as isize
        ));
    }
}

pub(crate) fn trace(text: &str) {
    use std::io::Write;
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var_os("ROC0_LOG").is_some()) {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("win_debug.log"))
            {
                let ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let _ = writeln!(f, "{ms} {text}");
            }
        }
    }
}
