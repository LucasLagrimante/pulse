//! Detecção de chamadas ativas (Meet, Teams, Zoom, Webex, Discord, Slack, etc.).
//!
//! Replica a lógica validada do fork do Handy:
//! - Apps nativos de reunião disparam em captura de microfone ou (para apps de
//!   conferência dedicados) após reprodução contínua mesmo com microfone mudo.
//! - Navegadores só disparam quando estão capturando microfone E o título de
//!   alguma janela do processo contém um indicador de chamada.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Capture,
    Playback,
}

#[derive(Debug, Clone)]
pub struct AudioUser {
    pub binary: String,
    pub app_name: String,
    pub media_name: String,
    pub pid: u32,
    pub direction: Direction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    pub app: String,
    pub playback_only: bool,
}

struct NativeCallApp {
    label: &'static str,
    patterns: &'static [&'static str],
    playback_counts: bool,
}

const NATIVE_CALL_APPS: &[NativeCallApp] = &[
    NativeCallApp {
        label: "Webex",
        patterns: &["webex", "ciscocollabhost", "atmgr", "cisco-systems.spark"],
        playback_counts: true,
    },
    NativeCallApp {
        label: "Zoom",
        patterns: &["zoom"],
        playback_counts: true,
    },
    NativeCallApp {
        label: "Microsoft Teams",
        patterns: &["ms-teams", "teams"],
        playback_counts: true,
    },
    NativeCallApp {
        label: "Skype",
        patterns: &["skype"],
        playback_counts: true,
    },
    NativeCallApp {
        label: "BlueJeans",
        patterns: &["bluejeans"],
        playback_counts: true,
    },
    NativeCallApp {
        label: "RingCentral",
        patterns: &["ringcentral"],
        playback_counts: true,
    },
    NativeCallApp {
        label: "Jitsi Meet",
        patterns: &["jitsi"],
        playback_counts: true,
    },
    NativeCallApp {
        label: "Discord",
        patterns: &["discord"],
        playback_counts: false,
    },
    NativeCallApp {
        label: "Slack",
        patterns: &["slack"],
        playback_counts: false,
    },
];

const BROWSERS: &[&str] = &[
    "chrome", "chromium", "msedge", "edge", "brave", "firefox", "vivaldi", "opera", "arc", "zen",
    "waterfox",
];

const BROWSER_MEETING_TITLES: &[(&str, &str)] = &[
    ("meet -", "Google Meet"),
    ("google meet", "Google Meet"),
    ("microsoft teams", "Microsoft Teams"),
    ("teams.microsoft", "Microsoft Teams"),
    ("zoom meeting", "Zoom"),
    ("zoom workplace", "Zoom"),
    ("webex", "Webex"),
    ("jitsi meet", "Jitsi Meet"),
    ("whereby", "Whereby"),
    ("bluejeans", "BlueJeans"),
    ("goto meeting", "GoTo Meeting"),
    ("slack huddle", "Slack Huddle"),
    ("discord", "Discord"),
];

pub fn classify(
    users: &[AudioUser],
    windows: &HashMap<u32, Vec<String>>,
    own_pid: u32,
) -> Option<Detection> {
    let mut playback_fallback: Option<Detection> = None;

    for user in users {
        if user.pid == 0 || user.pid == own_pid {
            continue;
        }
        let bin = user.binary.to_lowercase();
        let name = user.app_name.to_lowercase();

        if let Some(app) = NATIVE_CALL_APPS.iter().find(|a| {
            a.patterns
                .iter()
                .any(|p| bin.contains(p) || name.contains(p))
        }) {
            if user.direction == Direction::Capture {
                return Some(Detection {
                    app: app.label.to_owned(),
                    playback_only: false,
                });
            }
            if app.playback_counts && playback_fallback.is_none() {
                playback_fallback = Some(Detection {
                    app: app.label.to_owned(),
                    playback_only: true,
                });
            }
            continue;
        }

        if user.direction == Direction::Capture
            && BROWSERS.iter().any(|b| bin.contains(b) || name.contains(b))
        {
            // No Linux/Wayland, `media.name` do PipeWire/PulseAudio pode trazer
            // o título da aba mesmo quando não há acesso à lista de janelas.
            if !user.media_name.is_empty() {
                let lower = user.media_name.to_lowercase();
                if let Some((_, label)) = BROWSER_MEETING_TITLES
                    .iter()
                    .find(|(needle, _)| lower.contains(needle))
                {
                    return Some(Detection {
                        app: (*label).to_owned(),
                        playback_only: false,
                    });
                }
            }
            if let Some(titles) = windows.get(&user.pid) {
                for title in titles {
                    let lower = title.to_lowercase();
                    if let Some((_, label)) = BROWSER_MEETING_TITLES
                        .iter()
                        .find(|(needle, _)| lower.contains(needle))
                    {
                        return Some(Detection {
                            app: (*label).to_owned(),
                            playback_only: false,
                        });
                    }
                }
            }
        }
    }

    playback_fallback
}

/// Detecta se há alguma chamada ativa no sistema atual.
pub fn detect_active_call() -> Option<Detection> {
    let users = audio_users();
    if users.is_empty() {
        return None;
    }
    let windows = window_titles_by_pid();
    classify(&users, &windows, std::process::id())
}

#[cfg(windows)]
fn audio_users() -> Vec<AudioUser> {
    use windows::core::Interface;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Media::Audio::{
        eCapture, eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
        IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    fn process_binary_name(pid: u32) -> String {
        unsafe {
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return String::new();
            };
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(handle);
            if !ok || len == 0 {
                return String::new();
            }
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            std::path::Path::new(&full)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        }
    }

    let mut out = Vec::new();
    unsafe {
        let init_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let Ok(enumerator): Result<IMMDeviceEnumerator, _> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            if init_ok {
                CoUninitialize();
            }
            return out;
        };

        for (flow, direction) in [
            (eCapture, Direction::Capture),
            (eRender, Direction::Playback),
        ] {
            let Ok(collection) = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
                continue;
            };
            let count = collection.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(device) = collection.Item(i) else {
                    continue;
                };
                let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    continue;
                };
                let Ok(session_enum) = mgr.GetSessionEnumerator() else {
                    continue;
                };
                let scount = session_enum.GetCount().unwrap_or(0);
                for j in 0..scount {
                    let Ok(ctrl) = session_enum.GetSession(j) else {
                        continue;
                    };
                    if ctrl.GetState().ok() != Some(AudioSessionStateActive) {
                        continue;
                    }
                    let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    let pid = ctrl2.GetProcessId().unwrap_or(0);
                    if pid == 0 {
                        continue;
                    }
                    let display = ctrl
                        .GetDisplayName()
                        .ok()
                        .and_then(|p| p.to_string().ok())
                        .unwrap_or_default();
                    let binary = process_binary_name(pid);
                    out.push(AudioUser {
                        binary,
                        app_name: display,
                        media_name: String::new(),
                        pid,
                        direction,
                    });
                }
            }
        }
        if init_ok {
            CoUninitialize();
        }
    }
    out
}

#[cfg(windows)]
fn window_titles_by_pid() -> HashMap<u32, Vec<String>> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len <= 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        let map = &mut *(lparam.0 as *mut HashMap<u32, Vec<String>>);
        map.entry(pid).or_default().push(title);
        BOOL(1)
    }

    let mut map: HashMap<u32, Vec<String>> = HashMap::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut map as *mut _ as isize));
    }
    map
}

#[cfg(target_os = "linux")]
fn audio_users() -> Vec<AudioUser> {
    use std::process::Command;

    fn parse_pactl(kind: &str, direction: Direction) -> Vec<AudioUser> {
        let Ok(out) = Command::new("pactl")
            .args(["-f", "json", "list", kind])
            .output()
        else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
            return Vec::new();
        };
        let Some(arr) = val.as_array() else {
            return Vec::new();
        };
        let mut res = Vec::new();
        for item in arr {
            if item.get("corked").and_then(|v| v.as_bool()) == Some(true) {
                continue;
            }
            let props = item.get("properties");
            let pid = props
                .and_then(|p| p.get("application.process.id"))
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            if pid == 0 {
                continue;
            }
            let binary = props
                .and_then(|p| p.get("application.process.binary"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let app_name = props
                .and_then(|p| p.get("application.name"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let media_name = props
                .and_then(|p| p.get("media.name"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            res.push(AudioUser {
                binary,
                app_name,
                media_name,
                pid,
                direction,
            });
        }
        res
    }

    let mut all = parse_pactl("source-outputs", Direction::Capture);
    all.extend(parse_pactl("sink-inputs", Direction::Playback));
    all
}

#[cfg(target_os = "linux")]
fn window_titles_by_pid() -> HashMap<u32, Vec<String>> {
    use std::process::Command;
    let mut map: HashMap<u32, Vec<String>> = HashMap::new();

    // 1. X11 / XWayland via wmctrl.
    if let Ok(out) = Command::new("wmctrl").args(["-lp"]).output() {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let mut parts = line.split_whitespace();
                let _win = parts.next();
                let _desk = parts.next();
                let Some(pid_str) = parts.next() else {
                    continue;
                };
                let Ok(pid) = pid_str.parse::<u32>() else {
                    continue;
                };
                let _host = parts.next();
                let title: String = parts.collect::<Vec<_>>().join(" ");
                if !title.is_empty() {
                    map.entry(pid).or_default().push(title);
                }
            }
        }
    }

    // 2. Wayland (Hyprland): lista clientes nativos com PID e título.
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        if let Ok(out) = Command::new("hyprctl").args(["clients", "-j"]).output() {
            if out.status.success() {
                if let Ok(serde_json::Value::Array(arr)) = serde_json::from_slice(&out.stdout) {
                    for item in arr {
                        let pid = item.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("");
                        if pid > 0 && !title.is_empty() {
                            map.entry(pid).or_default().push(title.to_owned());
                        }
                    }
                }
            }
        }
    }

    // 3. Wayland (Sway): percorre a árvore de janelas.
    if std::env::var_os("SWAYSOCK").is_some() {
        if let Ok(out) = Command::new("swaymsg").args(["-t", "get_tree"]).output() {
            if out.status.success() {
                if let Ok(root) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                    fn walk(node: &serde_json::Value, map: &mut HashMap<u32, Vec<String>>) {
                        if let (Some(pid), Some(name)) = (
                            node.get("pid").and_then(|v| v.as_u64()),
                            node.get("name").and_then(|v| v.as_str()),
                        ) {
                            if pid > 0 && !name.is_empty() {
                                map.entry(pid as u32).or_default().push(name.to_owned());
                            }
                        }
                        for key in ["nodes", "floating_nodes"] {
                            if let Some(children) = node.get(key).and_then(|v| v.as_array()) {
                                for child in children {
                                    walk(child, map);
                                }
                            }
                        }
                    }
                    walk(&root, &mut map);
                }
            }
        }
    }

    map
}

#[cfg(not(any(windows, target_os = "linux")))]
fn audio_users() -> Vec<AudioUser> {
    Vec::new()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn window_titles_by_pid() -> HashMap<u32, Vec<String>> {
    HashMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_native_call_app_and_browser_meet() {
        let mut windows = HashMap::new();
        windows.insert(200, vec!["Meet - abc-defg-hij - Google Chrome".into()]);

        let users = vec![AudioUser {
            binary: "chrome".into(),
            app_name: "Google Chrome".into(),
            media_name: String::new(),
            pid: 200,
            direction: Direction::Capture,
        }];
        let det = classify(&users, &windows, 999);
        assert_eq!(
            det,
            Some(Detection {
                app: "Google Meet".into(),
                playback_only: false,
            })
        );
    }

    #[test]
    fn detects_browser_call_via_media_name_without_window_titles() {
        let windows = HashMap::new();
        let users = vec![AudioUser {
            binary: "firefox".into(),
            app_name: "Firefox".into(),
            media_name: "Meet - xyz-abcd-efg".into(),
            pid: 300,
            direction: Direction::Capture,
        }];
        assert_eq!(
            classify(&users, &windows, 999),
            Some(Detection {
                app: "Google Meet".into(),
                playback_only: false,
            })
        );
    }

    #[test]
    fn ignores_own_pid_and_discord_playback_only() {
        let windows = HashMap::new();
        let users = vec![
            AudioUser {
                binary: "zoom".into(),
                app_name: "Zoom".into(),
                media_name: String::new(),
                pid: 42,
                direction: Direction::Capture,
            },
            AudioUser {
                binary: "discord".into(),
                app_name: "Discord".into(),
                media_name: String::new(),
                pid: 100,
                direction: Direction::Playback,
            },
        ];
        assert_eq!(classify(&users, &windows, 42), None);
    }

    #[test]
    fn detects_muted_teams_by_playback() {
        let windows = HashMap::new();
        let users = vec![AudioUser {
            binary: "ms-teams".into(),
            app_name: "Microsoft Teams".into(),
            media_name: String::new(),
            pid: 500,
            direction: Direction::Playback,
        }];
        assert_eq!(
            classify(&users, &windows, 42),
            Some(Detection {
                app: "Microsoft Teams".into(),
                playback_only: true,
            })
        );
    }
}
