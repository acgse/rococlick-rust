use windows_sys::Win32::UI::Input::KeyboardAndMouse::MapVirtualKeyW;

/// 键盘虚拟键码 → 显示名（与原项目的 Shift_L / F8 风格一致）。
pub fn name(vk: u32) -> String {
    match vk {
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0C => "Clear".into(),
        0x0D => "Enter".into(),
        0x13 => "Pause".into(),
        0x14 => "CapsLock".into(),
        0x1B => "Esc".into(),
        0x20 => "Space".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2C => "PrtSc".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x5B => "Win_L".into(),
        0x5C => "Win_R".into(),
        0x5D => "Menu".into(),
        0x90 => "NumLock".into(),
        0x91 => "ScrollLock".into(),
        0x10 => "Shift".into(),
        0x11 => "Ctrl".into(),
        0x12 => "Alt".into(),
        0xA0 => "Shift_L".into(),
        0xA1 => "Shift_R".into(),
        0xA2 => "Ctrl_L".into(),
        0xA3 => "Ctrl_R".into(),
        0xA4 => "Alt_L".into(),
        0xA5 => "Alt_R".into(),
        0x6A => "Num*".into(),
        0x6B => "Num+".into(),
        0x6D => "Num-".into(),
        0x6E => "Num.".into(),
        0x6F => "Num/".into(),
        0xBA => ";".into(),
        0xBB => "=".into(),
        0xBC => ",".into(),
        0xBD => "-".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xC0 => "`".into(),
        0xDB => "[".into(),
        0xDC => "\\".into(),
        0xDD => "]".into(),
        0xDE => "'".into(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x41..=0x5A => char::from(vk as u8).to_string(),
        0x30..=0x39 => char::from(vk as u8).to_string(),
        _ => format!("VK_{:02X}", vk),
    }
}

/// 该键是否需要 E0（扩展键）标志。
pub fn is_extended(vk: u32) -> bool {
    matches!(
        vk,
        0x21..=0x28 | 0x2C | 0x2D | 0x2E | 0x5B | 0x5C | 0x5D | 0x6F | 0x90 | 0xA3 | 0xA5
    )
}

/// 虚拟键码 → 扫描码（MapVirtualKeyW 的 VK_TO_VSC 模式）。
pub fn scan(vk: u32) -> u16 {
    let code = unsafe { MapVirtualKeyW(vk, 0) };
    code as u16
}
