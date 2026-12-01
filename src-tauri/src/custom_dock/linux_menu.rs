//! Menu de contexto nativo (GTK) da barra do Shell: menus de itens da bandeja
//! (`dbusmenu`) e o menu do botão Pulse. Roda no thread principal do GTK.

use super::linux_tray::MenuEntry;
use gtk::prelude::*;
use std::{rc::Rc, sync::Arc};
use tauri::{AppHandle, Manager};

type OnSelect = Arc<dyn Fn(i32) + Send + Sync>;

fn append_entries(menu: &gtk::Menu, entries: &[MenuEntry], on_select: &Rc<OnSelect>) {
    for entry in entries {
        if entry.separator {
            menu.append(&gtk::SeparatorMenuItem::new());
            continue;
        }
        let item: gtk::MenuItem = match entry.check {
            Some(checked) => {
                let check = gtk::CheckMenuItem::with_label(&entry.label);
                check.set_active(checked);
                check.upcast()
            }
            None => gtk::MenuItem::with_label(&entry.label),
        };
        item.set_sensitive(entry.enabled);
        if entry.children.is_empty() {
            let id = entry.id;
            let on_select = Rc::clone(on_select);
            item.connect_activate(move |_| on_select(id));
        } else {
            let submenu = gtk::Menu::new();
            append_entries(&submenu, &entry.children, on_select);
            item.set_submenu(Some(&submenu));
        }
        menu.append(&item);
    }
}

/// Abre o menu abaixo do ponto `anchor_x` (px CSS da barra, canto da janela).
pub fn popup(
    app: &AppHandle,
    entries: Vec<MenuEntry>,
    anchor_x: f64,
    on_select: impl Fn(i32) + Send + Sync + 'static,
) {
    let Some(window) = app.get_webview_window(super::linux_topbar::LABEL) else {
        return;
    };
    let on_select: OnSelect = Arc::new(on_select);
    let target = window.clone();
    let _ = window.run_on_main_thread(move || {
        let Ok(gtk_window) = target.gtk_window() else {
            return;
        };
        let Some(gdk_window) = gtk_window.window() else {
            return;
        };
        let on_select: Rc<OnSelect> = Rc::new(on_select);
        let menu = gtk::Menu::new();
        append_entries(&menu, &entries, &on_select);
        menu.show_all();
        let rect = gtk::gdk::Rectangle::new(
            anchor_x.max(0.0) as i32,
            0,
            1,
            super::linux_topbar::BAR_HEIGHT_LOGICAL as i32,
        );
        menu.popup_at_rect(
            &gdk_window,
            &rect,
            gtk::gdk::Gravity::SouthWest,
            gtk::gdk::Gravity::NorthWest,
            None,
        );
        // Solta o menu quando fechar (o GTK não o destrói sozinho).
        menu.connect_hide(|m| {
            let m = m.clone();
            gtk::glib::idle_add_local_once(move || unsafe { m.destroy() });
        });
    });
}
