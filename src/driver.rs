//! Interception 驱动的安装 / 卸载，做法与官方 install-interception.exe 一致：
//!
//! 安装 = 写入 keyboard.sys / mouse.sys / interception.dll，
//!        创建 keyboard / mouse 两个内核服务，并把它们挂到键鼠设备类的 UpperFilters；
//! 卸载 = 摘掉 UpperFilters、停服务、删服务、删文件。
//!
//! 设备类筛选器的改动必须重启一次才生效。全部操作需要管理员权限，
//! 界面里通过 runas 重新拉起自身执行 `--driver install|uninstall`。

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE,
    KEY_QUERY_VALUE, KEY_SET_VALUE, REG_MULTI_SZ,
};
use windows_sys::Win32::System::Services::{
    ChangeServiceConfigW, CloseServiceHandle, ControlService, CreateServiceW, DeleteService,
    OpenSCManagerW, OpenServiceW, StartServiceW, SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE,
    SERVICE_CONTROL_STOP, SERVICE_DEMAND_START, SERVICE_ERROR_NORMAL, SERVICE_KERNEL_DRIVER,
    SERVICE_QUERY_STATUS, SERVICE_START, SERVICE_STATUS, SERVICE_STOP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, SW_HIDE,
};

/// 内置拦截驱动（官方 Interception 的 keyboard.sys / mouse.sys）
const KEYBOARD_SYS: &[u8] = include_bytes!("../res/keyboard.sys");
const MOUSE_SYS: &[u8] = include_bytes!("../res/mouse.sys");

const DRIVER_SERVICES: [&str; 2] = ["keyboard", "mouse"];
/// 设备类注册表项（键盘 / 鼠标），筛选器就挂在这里
const CLASS_KEYBOARD: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4D36E96B-E325-11CE-BFC1-08002BE10318}";
const CLASS_MOUSE: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4D36E96F-E325-11CE-BFC1-08002BE10318}";

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_SERVICE_DOES_NOT_EXIST: u32 = 1060;
const ERROR_SERVICE_ALREADY_RUNNING: u32 = 1056;
const ERROR_SERVICE_DISABLED: u32 = 1058;
const ERROR_SERVICE_MARKED_FOR_DELETE: u32 = 1072;
const ERROR_INVALID_IMAGE_HASH: u32 = 577;
const SERVICE_NO_CHANGE: u32 = 0xFFFF_FFFF;
const SERVICE_CHANGE_CONFIG: u32 = 0x0002;
const DELETE: u32 = 0x0001_0000;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn system_root() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned()))
}

/// 内容不同才写，避免每次安装都动系统文件。
fn write_if_changed(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let same = std::fs::read(path).map(|old| old == bytes).unwrap_or(false);
    if same {
        return Ok(());
    }
    std::fs::write(path, bytes).map_err(|e| {
        format!(
            "写入 {} 失败（错误码 {}），需要管理员权限",
            path.display(),
            e.raw_os_error().unwrap_or(0)
        )
    })
}

fn pending_delete(name: &str) -> String {
    format!(
        "驱动服务 {name} 正处于“待删除”状态（错误码 1072）\n\n\
         这是之前卸载驱动后没有重启造成的。\n\
         请重启一次系统，再点“安装”，会自动重新创建服务。"
    )
}

fn open_error(name: &str, err: u32) -> String {
    match err {
        ERROR_SERVICE_DOES_NOT_EXIST => format!("系统里没有驱动服务 {name}（错误码 1060）"),
        ERROR_ACCESS_DENIED => format!("打开驱动服务 {name} 被拒绝（错误码 5），需要管理员权限"),
        other => format!("打开驱动服务 {name} 失败（错误码 {other}）"),
    }
}

/// 创建或修正内核服务：路径指向内置驱动，启动类型为按需。
fn ensure_service(name: &str) -> Result<(), String> {
    let path = format!("System32\\drivers\\{name}.sys");
    unsafe {
        let scm = OpenSCManagerW(
            std::ptr::null(),
            std::ptr::null(),
            SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE,
        );
        if scm.is_null() {
            return Err("无法打开服务管理器（需要管理员权限）".to_owned());
        }
        let access = SERVICE_START | SERVICE_QUERY_STATUS | SERVICE_CHANGE_CONFIG;
        let mut svc = OpenServiceW(scm, wide(name).as_ptr(), access);
        if svc.is_null() {
            svc = CreateServiceW(
                scm,
                wide(name).as_ptr(),
                wide(name).as_ptr(),
                access,
                SERVICE_KERNEL_DRIVER,
                SERVICE_DEMAND_START,
                SERVICE_ERROR_NORMAL,
                wide(&path).as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
            );
            if svc.is_null() {
                let err = GetLastError();
                CloseServiceHandle(scm);
                if err == ERROR_SERVICE_MARKED_FOR_DELETE {
                    return Err(pending_delete(name));
                }
                return Err(format!("创建驱动服务 {name} 失败（错误码 {err}）"));
            }
            CloseServiceHandle(svc);
            CloseServiceHandle(scm);
            return Ok(());
        }

        // 已有服务：把路径、启动类型改成正确配置
        let ok = ChangeServiceConfigW(
            svc,
            SERVICE_NO_CHANGE,
            SERVICE_DEMAND_START,
            SERVICE_NO_CHANGE,
            wide(&path).as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
        );
        let err = GetLastError();
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
        if ok == 0 && err == ERROR_SERVICE_MARKED_FOR_DELETE {
            return Err(pending_delete(name));
        }
    }
    Ok(())
}

fn start_one(name: &str) -> Result<(), String> {
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return Err("无法打开服务管理器（需要管理员权限）".to_owned());
        }
        let svc = OpenServiceW(
            scm,
            wide(name).as_ptr(),
            SERVICE_START | SERVICE_QUERY_STATUS,
        );
        if svc.is_null() {
            let err = GetLastError();
            CloseServiceHandle(scm);
            return Err(open_error(name, err));
        }
        let ok = StartServiceW(svc, 0, std::ptr::null());
        let err = GetLastError();
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
        if ok == 0 && err != ERROR_SERVICE_ALREADY_RUNNING {
            let hint = match err {
                ERROR_INVALID_IMAGE_HASH => {
                    "：驱动签名不被系统接受，需要关闭驱动签名强制或换用已签名版本"
                }
                ERROR_SERVICE_DISABLED => "：服务处于禁用状态，重启一次系统后再试",
                _ => "",
            };
            return Err(format!("启动 {name} 失败（错误码 {err}）{hint}"));
        }
        Ok(())
    }
}

fn stop_one(name: &str) -> Result<(), String> {
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return Ok(());
        }
        let svc = OpenServiceW(
            scm,
            wide(name).as_ptr(),
            SERVICE_STOP | SERVICE_QUERY_STATUS,
        );
        if svc.is_null() {
            CloseServiceHandle(scm);
            return Ok(());
        }
        let mut status: SERVICE_STATUS = std::mem::zeroed();
        ControlService(svc, SERVICE_CONTROL_STOP, &mut status);
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
    }
    Ok(())
}

fn delete_one(name: &str) -> Result<(), String> {
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return Err("无法打开服务管理器（需要管理员权限）".to_owned());
        }
        let svc = OpenServiceW(scm, wide(name).as_ptr(), DELETE | SERVICE_QUERY_STATUS);
        if svc.is_null() {
            let err = GetLastError();
            CloseServiceHandle(scm);
            if err == ERROR_SERVICE_DOES_NOT_EXIST {
                return Ok(());
            }
            return Err(open_error(name, err));
        }
        let ok = DeleteService(svc);
        let err = GetLastError();
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
        if ok == 0 && err != ERROR_SERVICE_MARKED_FOR_DELETE {
            return Err(format!("删除驱动服务 {name} 失败（错误码 {err}）"));
        }
    }
    Ok(())
}

// ── 设备类 UpperFilters ───────────────────────────────────────────────────────

fn read_filters(hkey: HKEY) -> Result<Vec<String>, String> {
    let name = wide("UpperFilters");
    let mut kind = 0u32;
    let mut len = 0u32;
    unsafe {
        let rc = RegQueryValueExW(
            hkey,
            name.as_ptr(),
            std::ptr::null(),
            &mut kind,
            std::ptr::null_mut(),
            &mut len,
        );
        if rc == ERROR_FILE_NOT_FOUND {
            return Ok(Vec::new());
        }
        if rc != 0 {
            return Err(format!("读取 UpperFilters 失败（错误码 {rc}）"));
        }
        let mut buf = vec![0u16; (len as usize / 2) + 1];
        let mut got = len;
        let rc = RegQueryValueExW(
            hkey,
            name.as_ptr(),
            std::ptr::null(),
            &mut kind,
            buf.as_mut_ptr() as *mut u8,
            &mut got,
        );
        if rc != 0 {
            return Err(format!("读取 UpperFilters 失败（错误码 {rc}）"));
        }
        let mut items = Vec::new();
        let mut start = 0;
        for (i, ch) in buf.iter().enumerate() {
            if *ch == 0 {
                if i > start {
                    items.push(String::from_utf16_lossy(&buf[start..i]));
                }
                start = i + 1;
            }
        }
        Ok(items)
    }
}

fn write_filters(hkey: HKEY, items: &[String]) -> Result<(), String> {
    let mut data: Vec<u16> = Vec::new();
    for item in items {
        data.extend(item.encode_utf16());
        data.push(0);
    }
    data.push(0);
    let rc = unsafe {
        RegSetValueExW(
            hkey,
            wide("UpperFilters").as_ptr(),
            0,
            REG_MULTI_SZ,
            data.as_ptr() as *const u8,
            (data.len() * 2) as u32,
        )
    };
    if rc != 0 {
        return Err(format!("写入 UpperFilters 失败（错误码 {rc}），需要管理员权限"));
    }
    Ok(())
}

/// 把 name 加进（或移出）某个设备类的 UpperFilters。
fn set_filter(class: &str, name: &str, add: bool) -> Result<(), String> {
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            wide(class).as_ptr(),
            0,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            &mut hkey,
        );
        if rc != 0 {
            return Err(format!("打开设备类注册表失败（错误码 {rc}）"));
        }
        let result = (|| -> Result<(), String> {
            let mut items = read_filters(hkey)?;
            let has = items.iter().any(|item| item.eq_ignore_ascii_case(name));
            if add && !has {
                // 必须排在设备类驱动之前（官方安装后是 keyboard\0kbdclass），
                // 排在后面就截不到输入，服务也会因为挂不到设备而起不来
                items.insert(0, name.to_owned());
                write_filters(hkey, &items)?;
            } else if !add && has {
                items.retain(|item| !item.eq_ignore_ascii_case(name));
                write_filters(hkey, &items)?;
            }
            Ok(())
        })();
        RegCloseKey(hkey);
        result
    }
}

// ── 对外：安装 / 卸载 ─────────────────────────────────────────────────────────

/// 按官方安装器的方式装驱动，返回给用户看的说明。
pub fn install_driver() -> Result<String, String> {
    let root = system_root();
    let drivers = root.join("System32").join("drivers");

    // 1. 驱动与 dll 写进系统目录（内容相同就跳过）
    write_if_changed(&drivers.join("keyboard.sys"), KEYBOARD_SYS)?;
    write_if_changed(&drivers.join("mouse.sys"), MOUSE_SYS)?;
    write_if_changed(&root.join("System32").join("interception.dll"), crate::inject::DLL_BYTES)?;

    // 2. 注册两个内核服务
    for name in DRIVER_SERVICES {
        ensure_service(name)?;
    }

    // 3. 挂到键鼠设备类的 UpperFilters（官方安装器同样这么做，重启后生效）
    set_filter(CLASS_KEYBOARD, "keyboard", true)?;
    set_filter(CLASS_MOUSE, "mouse", true)?;

    // 4. 尝试立刻启动；已经挂着筛选器的情况下不启动也能用发送功能
    for name in DRIVER_SERVICES {
        let _ = start_one(name);
    }

    Ok("驱动安装完成。\n\n\
        文件：System32\\drivers\\keyboard.sys、mouse.sys、System32\\interception.dll\n\
        服务：keyboard、mouse\n\
        设备类筛选器：已写入\n\n\
        设备的筛选器需要重启一次系统才生效，重启后再打开本程序即可。"
        .to_owned())
}

/// 按官方卸载器的方式移除驱动。
pub fn uninstall_driver() -> Result<String, String> {
    // 先摘筛选器，避免重启后系统还挂着一个不存在的驱动
    set_filter(CLASS_KEYBOARD, "keyboard", false)?;
    set_filter(CLASS_MOUSE, "mouse", false)?;

    for name in DRIVER_SERVICES {
        let _ = stop_one(name);
    }
    for name in DRIVER_SERVICES {
        delete_one(name)?;
    }

    // 文件可能还在内存里被占用，删不掉就留着，重启后不会再加载
    let root = system_root();
    let _ = std::fs::remove_file(root.join("System32").join("drivers").join("keyboard.sys"));
    let _ = std::fs::remove_file(root.join("System32").join("drivers").join("mouse.sys"));
    let _ = std::fs::remove_file(root.join("System32").join("interception.dll"));

    Ok("驱动已卸载。\n\n\
        服务已删除，设备类筛选器已移除。\n\
        重启一次系统后完全生效。"
        .to_owned())
}

/// 以管理员身份重新启动自己，执行安装或卸载。
pub fn request_elevated(action: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;

    let exe = std::env::current_exe().unwrap_or_default();
    let params = format!("--driver {action}");
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("runas").as_ptr(),
            wide(&exe.to_string_lossy()).as_ptr(),
            wide(&params).as_ptr(),
            std::ptr::null(),
            SW_HIDE,
        );
    }
}

fn message(text: &str, error: bool) {
    let icon = if error { MB_ICONERROR } else { MB_ICONINFORMATION };
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(text).as_ptr(),
            wide("RocoPilot 驱动").as_ptr(),
            MB_OK | icon,
        );
    }
}

/// 处理 `--driver install|uninstall`（提权后的自身进程）。
pub fn run_cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    let index = args.iter().position(|a| a == "--driver")?;
    let action = args.get(index + 1).map(String::as_str).unwrap_or("");
    let result = match action {
        "install" | "start" => install_driver(),
        "uninstall" | "stop" => uninstall_driver(),
        _ => return Some(2),
    };
    match result {
        Ok(text) => {
            message(&text, false);
            Some(0)
        }
        Err(text) => {
            message(&text, true);
            Some(1)
        }
    }
}
