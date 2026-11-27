use egui::{FontData, FontDefinitions, FontFamily};

/// 中文字体：egui 默认字体已从 exe 里去掉，改从系统加载（省 1.3MB）。
const CJK: [&str; 4] = [
    r"C:\Windows\Fonts\Deng.ttf",
    r"C:\Windows\Fonts\simhei.ttf",
    r"C:\Windows\Fonts\simkai.ttf",
    r"C:\Windows\Fonts\msyh.ttc",
];

/// 拉丁文兜底（中文缺失时用，也可补个别字形）。
const LATIN: [&str; 3] = [
    r"C:\Windows\Fonts\segoeui.ttf",
    r"C:\Windows\Fonts\arial.ttf",
    r"C:\Windows\Fonts\tahoma.ttf",
];

fn load(paths: &[&str]) -> Option<Vec<u8>> {
    for path in paths {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        // ttc 字体集合 egui 无法解析，跳过
        if bytes.len() > 4 && &bytes[0..4] == b"ttcf" {
            continue;
        }
        return Some(bytes);
    }
    None
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let mut families: Vec<&str> = Vec::new();
    if let Some(bytes) = load(&CJK) {
        fonts
            .font_data
            .insert("cjk".to_owned(), FontData::from_owned(bytes));
        families.push("cjk");
    }
    if let Some(bytes) = load(&LATIN) {
        fonts
            .font_data
            .insert("latin".to_owned(), FontData::from_owned(bytes));
        families.push("latin");
    }

    for name in families {
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push(name.to_owned());
        }
    }

    ctx.set_fonts(fonts);
}
