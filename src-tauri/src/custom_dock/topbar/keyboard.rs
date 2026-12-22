//! Layout de teclado: a barra do Windows fica oculta na Pulse Shell, então o
//! indicador de idioma precisa existir aqui. Lista os layouts carregados na
//! sessão (inclusive os que não aparecem nas Configurações) e troca o da
//! janela em foco.

use super::*;
use windows::Win32::{
    System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE,
        KEY_READ, RRF_RT_REG_SZ,
    },
    UI::{
        Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL},
        WindowsAndMessaging::{GetGUIThreadInfo, GUITHREADINFO, WM_INPUTLANGCHANGEREQUEST},
    },
};

const LAYOUTS_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";
const MENU_LAYOUT_BASE: u32 = 2040;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct LoadedLayout {
    hkl: isize,
    /// Nome completo do registro, exibido no menu e na dica.
    name: String,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct KeyboardState {
    layouts: Vec<LoadedLayout>,
    current: isize,
}

impl KeyboardState {
    fn current_layout(&self) -> Option<&LoadedLayout> {
        self.layouts.iter().find(|l| l.hkl == self.current)
    }

    /// Rótulo da barra; como no Windows, só há indicador com 2+ layouts.
    pub(super) fn label(&self) -> Option<String> {
        (self.layouts.len() > 1).then(|| {
            self.current_layout()
                .map(|l| short_label(&l.name))
                .unwrap_or_else(|| "Teclado".to_owned())
        })
    }

    pub(super) fn tooltip(&self) -> String {
        match self.current_layout() {
            Some(l) => format!("Layout do teclado: {} (clique para trocar)", l.name),
            None => "Layout do teclado não informado pela janela em foco (clique para trocar)"
                .to_owned(),
        }
    }
}

fn short_label(name: &str) -> String {
    if name.contains("ABNT2") {
        "ABNT2".to_owned()
    } else if name.contains("ABNT") {
        "ABNT".to_owned()
    } else if name.ends_with("-International") {
        "US Intl".to_owned()
    } else {
        name.chars().take(12).collect()
    }
}

/// Separa o HKL em (KLID direto, Layout Id). A palavra alta `0xFnnn` aponta para
/// o valor "Layout Id" do registro; as demais já são o próprio KLID.
fn layout_key(hkl: u32) -> (Option<u32>, Option<u32>) {
    let high = hkl >> 16;
    if high & 0xF000 == 0xF000 {
        (None, Some(high & 0x0FFF))
    } else {
        (Some(high), None)
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_layout_value(klid: &str, value: &str) -> Option<String> {
    let subkey = wide(&format!("{LAYOUTS_KEY}\\{klid}"));
    let value = wide(value);
    let mut buf = [0u16; 128];
    let mut bytes = (buf.len() * 2) as u32;
    let res = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if res.0 != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

fn klid_by_layout_id(id: u32) -> Option<String> {
    let path = wide(LAYOUTS_KEY);
    let mut key = HKEY::default();
    let open = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(path.as_ptr()),
            None,
            KEY_READ,
            &mut key,
        )
    };
    if open.0 != 0 {
        return None;
    }
    let mut found = None;
    for index in 0.. {
        let mut name = [0u16; 16];
        let mut len = name.len() as u32;
        let res = unsafe {
            RegEnumKeyExW(
                key,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if res.0 != 0 {
            break;
        }
        let klid = String::from_utf16_lossy(&name[..len as usize]);
        let matches = read_layout_value(&klid, "Layout Id")
            .and_then(|v| u32::from_str_radix(&v, 16).ok())
            == Some(id);
        if matches {
            found = Some(klid);
            break;
        }
    }
    unsafe {
        let _ = RegCloseKey(key);
    }
    found
}

fn layout_name(hkl: isize) -> String {
    let raw = hkl as u32;
    let klid = match layout_key(raw) {
        (Some(direct), _) => Some(format!("{direct:08X}")),
        (None, Some(id)) => klid_by_layout_id(id),
        _ => None,
    };
    klid.and_then(|k| read_layout_value(&k, "Layout Text"))
        .unwrap_or_else(|| format!("Layout {raw:08X}"))
}

impl TopBarState {
    /// Relê os layouts e o da janela em foco; redesenha só quando mudar.
    pub(super) fn refresh_keyboard(&mut self) -> bool {
        let mut list = [HKL::default(); 16];
        let count = unsafe { GetKeyboardLayoutList(Some(&mut list)) }.max(0) as usize;
        let handles: Vec<isize> = list[..count.min(16)].iter().map(|h| h.0 as isize).collect();

        let mut next = self.keyboard.clone();
        // Nomes vêm do registro: só relê quando o conjunto de layouts muda.
        if !handles.iter().eq(next.layouts.iter().map(|l| &l.hkl)) {
            next.layouts = handles
                .iter()
                .map(|&hkl| LoadedLayout {
                    hkl,
                    name: layout_name(hkl),
                })
                .collect();
        }
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_invalid() && fg != self.hwnd {
            let thread = unsafe { GetWindowThreadProcessId(fg, None) };
            let current = unsafe { GetKeyboardLayout(thread) }.0 as isize;
            // Consoles não informam o layout (0): não inventar um.
            next.current = current;
        }

        let changed = next != self.keyboard;
        self.keyboard = next;
        changed
    }

    pub(super) fn open_keyboard_menu(&mut self, screen_x: i32) {
        // O menu exige foco na barra; guarda antes quem vai receber a troca.
        let target = unsafe { GetForegroundWindow() };
        self.refresh_keyboard();
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            for (i, layout) in self.keyboard.layouts.iter().enumerate() {
                let flags = if layout.hkl == self.keyboard.current {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING
                };
                let name = wide(&layout.name);
                let _ = AppendMenuW(
                    menu,
                    flags,
                    (MENU_LAYOUT_BASE as usize) + i,
                    PCWSTR(name.as_ptr()),
                );
            }
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD,
                screen_x,
                self.bar_rect.bottom,
                Some(0),
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            if target.is_invalid() {
                return;
            }
            let _ = SetForegroundWindow(target);

            let picked = (cmd.0 as u32)
                .checked_sub(MENU_LAYOUT_BASE)
                .and_then(|i| self.keyboard.layouts.get(i as usize))
                .map(|l| l.hkl);
            let Some(hkl) = picked else {
                return;
            };
            // Apps com controle em outra thread só trocam pela janela com o cursor.
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            let thread = GetWindowThreadProcessId(target, None);
            let receiver =
                if GetGUIThreadInfo(thread, &mut info).is_ok() && !info.hwndFocus.is_invalid() {
                    info.hwndFocus
                } else {
                    target
                };
            match PostMessageW(
                Some(receiver),
                WM_INPUTLANGCHANGEREQUEST,
                WPARAM(0),
                LPARAM(hkl),
            ) {
                Ok(()) => self.keyboard.current = hkl,
                Err(err) => shell_log::error(
                    "topbar_keyboard",
                    "A janela em foco recusou a troca de layout",
                    err.to_string(),
                ),
            }
        }
        self.build_layout_and_render();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hkl_separa_klid_direto_de_layout_id() {
        assert_eq!(layout_key(0x0416_0416), (Some(0x0416), None));
        assert_eq!(layout_key(0xF010_0416), (None, Some(0x10)));
        assert_eq!(layout_key(0xF001_0416), (None, Some(0x01)));
    }

    #[test]
    fn rotulo_curto_distingue_abnt_abnt2_e_internacional() {
        assert_eq!(short_label("Portuguese (Brazilian ABNT2)"), "ABNT2");
        assert_eq!(short_label("Portuguese (Brazilian ABNT)"), "ABNT");
        assert_eq!(short_label("United States-International"), "US Intl");
        assert_eq!(short_label("US"), "US");
    }

    #[test]
    fn indicador_so_aparece_com_dois_ou_mais_layouts() {
        let um = KeyboardState {
            layouts: vec![LoadedLayout {
                hkl: 1,
                name: "US".to_owned(),
            }],
            current: 1,
        };
        assert_eq!(um.label(), None);
    }
}
