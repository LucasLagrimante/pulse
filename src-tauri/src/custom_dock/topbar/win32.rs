//! Detalhe de `topbar` — ver `topbar/mod.rs`.

use super::*;

pub(super) fn create_tooltip_window(
    parent: HWND,
    hinst: windows::Win32::Foundation::HINSTANCE,
) -> Option<HWND> {
    unsafe {
        let tt = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            TOOLTIPS_CLASSW,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(hinst),
            None,
        )
        .ok()?;
        let mut ti = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: parent,
            uId: parent.0 as usize,
            rect: RECT {
                left: 0,
                top: 0,
                right: 10000,
                bottom: 200,
            },
            lpszText: PWSTR::null(),
            ..Default::default()
        };
        let _ = SendMessageW(
            tt,
            TTM_ADDTOOLW,
            Some(WPARAM(0)),
            Some(LPARAM((&mut ti as *mut TTTOOLINFOW) as isize)),
        );
        Some(tt)
    }
}

pub(super) fn create_text_formats(
    dwrite: &IDWriteFactory,
    scale: f32,
) -> Result<(IDWriteTextFormat, IDWriteTextFormat, IDWriteTextFormat), String> {
    let mut fonts: Option<IDWriteFontCollection> = None;
    let _ = unsafe { dwrite.GetSystemFontCollection(&mut fonts, false) };
    let has_font = |name: PCWSTR| {
        let mut idx = 0u32;
        let mut exists = windows::core::BOOL(0);
        fonts.as_ref().is_some_and(|f| {
            unsafe { f.FindFamilyName(name, &mut idx, &mut exists) }.is_ok() && exists.as_bool()
        })
    };
    let family = if has_font(w!("Segoe UI Variable Text")) {
        w!("Segoe UI Variable Text")
    } else {
        w!("Segoe UI")
    };
    let icons = if has_font(w!("Segoe Fluent Icons")) {
        w!("Segoe Fluent Icons")
    } else {
        w!("Segoe MDL2 Assets")
    };

    let make = |fam: PCWSTR,
                weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
                size: f32,
                center: bool|
     -> Result<IDWriteTextFormat, String> {
        unsafe {
            let fmt = dwrite
                .CreateTextFormat(
                    fam,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * scale,
                    w!("pt-BR"),
                )
                .map_err(|e| format!("CreateTextFormat falhou: {e}"))?;
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = fmt.SetTextAlignment(if center {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            Ok(fmt)
        }
    };

    Ok((
        make(family, DWRITE_FONT_WEIGHT_BOLD, 12.5, false)?,
        make(family, DWRITE_FONT_WEIGHT_SEMI_BOLD, 12.0, false)?,
        make(
            icons,
            windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_NORMAL,
            13.5,
            true,
        )?,
    ))
}

pub(super) fn format_clock_pt_br() -> (String, u32) {
    let now = Local::now();
    let weekday = match now.weekday() {
        chrono::Weekday::Sun => "dom",
        chrono::Weekday::Mon => "seg",
        chrono::Weekday::Tue => "ter",
        chrono::Weekday::Wed => "qua",
        chrono::Weekday::Thu => "qui",
        chrono::Weekday::Fri => "sex",
        chrono::Weekday::Sat => "sáb",
    };
    let month = match now.month() {
        1 => "jan",
        2 => "fev",
        3 => "mar",
        4 => "abr",
        5 => "mai",
        6 => "jun",
        7 => "jul",
        8 => "ago",
        9 => "set",
        10 => "out",
        11 => "nov",
        _ => "dez",
    };
    let text = format!(
        "{:02}:{:02} · {} {} {}",
        now.hour(),
        now.minute(),
        weekday,
        now.day(),
        month
    );
    let secs_left = 60u32.saturating_sub(now.second()).max(1);
    (text, secs_left * 1000)
}

pub(super) fn peripheral_glyph(kind: crate::peripheral_battery::PeripheralKind) -> u16 {
    match kind {
        crate::peripheral_battery::PeripheralKind::Mouse => 0xE962,
        crate::peripheral_battery::PeripheralKind::Keyboard => 0xE765,
        crate::peripheral_battery::PeripheralKind::Headset => 0xE7F6,
        crate::peripheral_battery::PeripheralKind::Controller => 0xE7FC,
        crate::peripheral_battery::PeripheralKind::Stylus => 0xED63,
        crate::peripheral_battery::PeripheralKind::Other => 0xE702,
    }
}

pub(super) fn volume_glyph(percent: u8, muted: bool) -> u16 {
    if muted {
        0xE74F
    } else if percent == 0 {
        0xE992
    } else if percent < 34 {
        0xE993
    } else if percent < 67 {
        0xE994
    } else {
        0xE995
    }
}

pub(super) fn battery_glyph(percent: u8, charging: bool) -> u16 {
    if charging {
        0xEBB5
    } else if percent <= 10 {
        0xEBA0
    } else if percent <= 30 {
        0xEBA2
    } else if percent <= 60 {
        0xEBA5
    } else if percent <= 85 {
        0xEBA8
    } else {
        0xEBAA
    }
}

pub(super) fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

pub(super) fn primary_monitor_info() -> (RECT, RECT) {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            (info.rcMonitor, info.rcWork)
        } else {
            let fallback = RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            };
            (fallback, fallback)
        }
    }
}

pub(super) fn primary_monitor_rect() -> RECT {
    primary_monitor_info().0
}

pub(super) fn read_window_title(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..copied.max(0) as usize])
        .trim()
        .to_owned()
}

pub(super) fn resolve_active_app_name(hwnd: HWND, pid: u32) -> String {
    let title = read_window_title(hwnd);
    if title == "Program Manager" {
        return "Área de Trabalho".to_owned();
    }
    let exe = resolve_host_exe_path(pid);
    if let Some(ref path) = exe {
        let stem = Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .trim();
        if stem.eq_ignore_ascii_case("ApplicationFrameHost") {
            if let Some(aumid) = window_aumid(hwnd) {
                if let Some(friendly) = friendly_name_from_aumid(&aumid) {
                    return friendly;
                }
            }
            if !title.is_empty() {
                return title.chars().take(28).collect();
            }
        }
        if stem.eq_ignore_ascii_case("explorer") && title.is_empty() {
            return "Área de Trabalho".to_owned();
        }
        if !stem.is_empty() {
            let prettified = prettify_exe_name(stem);
            let friendly = (!prettified.eq_ignore_ascii_case(stem)).then_some(prettified.as_str());
            let official = crate::process_identity::official_name_for_path(path);
            let chosen =
                crate::process_identity::choose_display_name(stem, official.as_deref(), friendly);
            // Jogo com exe técnico: o título da janela costuma ser mais fiel
            // que o nome do arquivo quando o PE não traz um nome oficial.
            if chosen.eq_ignore_ascii_case(stem) && !title.is_empty() {
                return title.chars().take(28).collect();
            }
            return chosen.chars().take(28).collect();
        }
    }
    if !title.is_empty() {
        title.chars().take(28).collect()
    } else {
        "Área de Trabalho".to_owned()
    }
}

pub(super) fn prettify_exe_name(stem: &str) -> String {
    match stem.to_ascii_lowercase().as_str() {
        "explorer" => "Explorador".to_owned(),
        "msedge" => "Microsoft Edge".to_owned(),
        "chrome" => "Google Chrome".to_owned(),
        "firefox" => "Firefox".to_owned(),
        "code" => "VS Code".to_owned(),
        "windowsterminal" => "Terminal".to_owned(),
        "notepad" => "Bloco de Notas".to_owned(),
        "whatsapp.root" => "WhatsApp".to_owned(),
        "pulse-windows" => "Pulse".to_owned(),
        _ => stem.to_owned(),
    }
}

pub(super) fn window_aumid(hwnd: HWND) -> Option<String> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        let val = store.GetValue(&PKEY_AUMID).ok()?;
        let text = val.to_string();
        (!text.is_empty()).then_some(text)
    }
}

pub(super) fn friendly_name_from_aumid(aumid: &str) -> Option<String> {
    let base = aumid.split('!').next()?.split('_').next()?;
    let short = base.rsplit('.').next().unwrap_or(base).trim();
    (!short.is_empty()).then(|| short.to_owned())
}

pub(crate) fn resolve_host_exe_path(pid: u32) -> Option<String> {
    let path = process_image_path(pid)?;
    let is_webview2 = Path::new(&path)
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("msedgewebview2.exe"));
    if !is_webview2 {
        return Some(path);
    }
    let parents = snapshot_parent_pids();
    let mut cur = pid;
    for _ in 0..5 {
        let Some(&parent) = parents.get(&cur) else {
            break;
        };
        if let Some(parent_path) = process_image_path(parent) {
            let still_wv2 = Path::new(&parent_path)
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("msedgewebview2.exe"));
            if !still_wv2 {
                return Some(parent_path);
            }
        }
        cur = parent;
    }
    Some(path)
}

pub(super) fn process_image_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(handle);
        if !ok || len == 0 {
            return None;
        }
        let s = OsString::from_wide(&buf[..len as usize])
            .to_string_lossy()
            .into_owned();
        (!s.is_empty()).then_some(s)
    }
}

pub(super) fn snapshot_parent_pids() -> std::collections::HashMap<u32, u32> {
    let mut map = std::collections::HashMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return map;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut entry).is_ok();
        while ok {
            map.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            ok = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    map
}
