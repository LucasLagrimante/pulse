//! Máquina de estado da Dock: janela, itens, layout, pintura e animação.

mod geometry;
mod preview;

pub(super) use self::geometry::*;

use super::*;
use crate::custom_dock::{
    notify_config_changed, open_beta_settings_in_main, open_main_module,
    open_standalone_files_window, trigger_emergency_restore_from_shell,
};

#[derive(Clone)]
pub(super) struct RunningWindow {
    pub(super) hwnd: HWND,
    pub(super) title: String,
    pub(super) app_key: String,
    pub(super) source: Option<String>,
    pub(super) is_foreground: bool,
}

#[derive(Clone)]
pub(super) struct DockItem {
    pub(super) key: String,
    pub(super) label: String,
    pub(super) source: Option<String>,
    pub(super) windows: Vec<HWND>,
    pub(super) pinned: bool,
    pub(super) is_pulse_files: bool,
    /// Item sintético: representa uma janela só, criado pela opção "separar janelas".
    pub(super) split: bool,
    /// Caminho como está salvo em `dock_pinned_apps` (pode estar numa pasta de
    /// versão antiga); usado para desafixar sem duplicar a entrada.
    pub(super) pin_source: Option<String>,
    pub(super) active: bool,
    pub(super) rect: D2D_RECT_F,
    pub(super) hit_left: f32,
    pub(super) hit_right: f32,
}

/// Expande apps com várias janelas em um item por janela (opção "separar janelas").
/// Mantém a ordem das janelas e destaca a que está em foco.
fn expand_split_windows(items: Vec<DockItem>, foreground: HWND) -> Vec<DockItem> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if item.split || item.is_pulse_files || item.windows.len() <= 1 {
            out.push(item);
            continue;
        }
        let base_label = item.label.clone();
        for &hwnd in &item.windows {
            let title = short_window_title(hwnd, 28);
            out.push(DockItem {
                key: format!("{}#{:x}", item.key, hwnd.0 as isize),
                label: if title.is_empty() {
                    base_label.clone()
                } else {
                    title
                },
                source: item.source.clone(),
                windows: vec![hwnd],
                pinned: item.pinned,
                is_pulse_files: false,
                split: true,
                pin_source: item.pin_source.clone(),
                active: hwnd == foreground,
                rect: D2D_RECT_F::default(),
                hit_left: 0.0,
                hit_right: 0.0,
            });
        }
    }
    out
}

/// Bloco arrastável da Dock: um app, ou as N janelas separadas de um mesmo app
/// (itens `split` com chave `<app>#<hwnd>`), que andam sempre juntas.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct DockUnit {
    /// Chave do app (sem o sufixo `#hwnd`).
    pub(super) key: String,
    /// Índices do primeiro e do último item do bloco em `items`.
    pub(super) first: usize,
    pub(super) last: usize,
}

fn unit_key(key: &str) -> &str {
    key.split('#').next().unwrap_or(key)
}

/// Blocos do grupo (fixados ou abertos), na ordem da tela. O botão Arquivos fica fora.
pub(super) fn dock_units(items: &[DockItem], pinned: bool) -> Vec<DockUnit> {
    let mut units: Vec<DockUnit> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if item.is_pulse_files || item.pinned != pinned {
            continue;
        }
        let key = unit_key(&item.key);
        match units.last_mut() {
            Some(unit) if unit.key == key && unit.last + 1 == index => unit.last = index,
            _ => units.push(DockUnit {
                key: key.to_owned(),
                first: index,
                last: index,
            }),
        }
    }
    units
}

/// Move o item `key` para a posição `slot` entre os OUTROS blocos do mesmo
/// grupo (0 = antes do primeiro). Nunca cruza para o outro grupo. Devolve
/// `false` quando o item não está no grupo ou o grupo não tem outros blocos.
pub(super) fn move_dock_unit(
    items: &mut Vec<DockItem>,
    key: &str,
    pinned: bool,
    slot: usize,
) -> bool {
    let Some(from) = items
        .iter()
        .position(|it| it.key == key && it.pinned == pinned && !it.is_pulse_files)
    else {
        return false;
    };
    let moved = items.remove(from);
    let others = dock_units(items, pinned);
    let insert_at = match (others.get(slot), others.last()) {
        (Some(unit), _) => unit.first,
        (None, Some(last)) => last.last + 1,
        (None, None) => {
            items.insert(from, moved);
            return false;
        }
    };
    items.insert(insert_at, moved);
    true
}

/// Reposiciona `src_key` na lista salva, logo antes de `before` (o vizinho da
/// direita na tela) ou, sem ele, logo depois de `after`. Entradas que não
/// aparecem na Dock mantêm o lugar. `None` quando `src_key` não está na lista.
pub(super) fn place_in_saved_order(
    mut saved: Vec<String>,
    key_of: &dyn Fn(&str) -> String,
    src_key: &str,
    before: Option<&str>,
    after: Option<&str>,
) -> Option<Vec<String>> {
    let from = saved.iter().position(|entry| key_of(entry) == src_key)?;
    let moved = saved.remove(from);
    let find = |anchor: &str| saved.iter().position(|entry| key_of(entry) == anchor);
    let to = before
        .and_then(find)
        .or_else(|| after.and_then(find).map(|pos| pos + 1))
        .unwrap_or(saved.len());
    saved.insert(to, moved);
    Some(saved)
}

pub(super) struct DibSurface {
    pub(super) memdc: HDC,
    pub(super) dib: HBITMAP,
    pub(super) bits: *mut u8,
    pub(super) width: i32,
    pub(super) height: i32,
}

impl DibSurface {
    pub(super) fn new(width: i32, height: i32) -> Result<Self, String> {
        let w = width.max(1);
        let h = height.max(1);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        unsafe {
            let dib = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| format!("CreateDIBSection (Dock) falhou: {e}"))?;
            let memdc = CreateCompatibleDC(None);
            SelectObject(memdc, HGDIOBJ(dib.0));
            Ok(Self {
                memdc,
                dib,
                bits: bits.cast(),
                width: w,
                height: h,
            })
        }
    }

    pub(super) fn clear_bits(&mut self) {
        let len = (self.width * self.height * 4) as usize;
        unsafe {
            std::slice::from_raw_parts_mut(self.bits, len).fill(0);
        }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.memdc);
            let _ = DeleteObject(HGDIOBJ(self.dib.0));
        }
    }
}

pub(super) struct DockMetrics {
    pub(super) base_icon: f32,
    pub(super) max_icon: f32,
    pub(super) gap: f32,
    pub(super) pad_x: f32,
    pub(super) pad_top: f32,
    pub(super) pad_bottom: f32,
    pub(super) sep_width: f32,
    pub(super) bottom_margin: f32,
    pub(super) shadow_pad: f32,
    pub(super) tooltip_space: f32,
    pub(super) pill_radius: f32,
}

impl DockMetrics {
    pub(super) fn from_config(config: &BetaFeaturesConfig, scale: f32) -> Self {
        let base_icon = config.dock_icon_size as f32 * scale;
        let zoom = if config.dock_magnification { 1.35 } else { 1.0 };
        Self {
            base_icon,
            max_icon: base_icon * zoom,
            gap: 9.0 * scale,
            pad_x: 12.0 * scale,
            pad_top: 8.0 * scale,
            pad_bottom: 10.0 * scale,
            sep_width: 14.0 * scale,
            bottom_margin: 6.0 * scale,
            shadow_pad: 10.0 * scale,
            tooltip_space: 36.0 * scale,
            pill_radius: 18.0 * scale,
        }
    }

    pub(super) fn pill_height(&self) -> f32 {
        self.pad_top + self.base_icon + self.pad_bottom
    }

    /// Espaço que a AppBar inferior deve reservar quando `dock_auto_hide == false`.
    pub(super) fn reserved_workarea_thickness(&self, scale: f32) -> i32 {
        (self.pill_height() + self.bottom_margin + 2.0 * scale).round() as i32
    }
}

pub(super) struct DockState {
    pub(super) hwnd: HWND,
    pub(super) config: BetaFeaturesConfig,
    pub(super) scale: f32,
    pub(super) monitor: RECT,
    pub(super) appbar_space: Option<AppBarSpace>,
    pub(super) dc_target: ID2D1DCRenderTarget,
    pub(super) dwrite: IDWriteFactory,
    pub(super) tooltip_format: IDWriteTextFormat,
    pub(super) badge_format: IDWriteTextFormat,
    pub(super) initial_format: IDWriteTextFormat,
    pub(super) preview_format: IDWriteTextFormat,
    pub(super) surface: DibSurface,
    pub(super) icon_cache: HashMap<String, Option<ID2D1Bitmap>>,
    pub(super) cached_icon_px: u32,
    pub(super) items: Vec<DockItem>,
    pub(super) hovered_index: Option<usize>,
    /// Item cujo painel de janelas está aberto (chave estável, sobrevive ao reconcile).
    pub(super) preview_key: Option<String>,
    /// Chave aguardando o tempo de espera para abrir o painel.
    pub(super) preview_pending: Option<String>,
    /// Coordenada (cliente) do hover que agendou a prévia. Evita depender do
    /// cálculo de origem da janela no disparo do timer — se `win_x/win_y`
    /// estiverem defasados o painel nunca abria (Dock "travada").
    pub(super) preview_at: Option<(f32, f32)>,
    /// Captura do mouse enquanto o painel está aberto: a área pintada acima da
    /// pílula não entra no hit-test da janela layered, então sem captura o clique
    /// vai para a janela de baixo e a Dock parece travada.
    pub(super) preview_captured: bool,
    /// Linha do painel sob o cursor.
    pub(super) preview_hover: Option<usize>,
    /// Caixa do painel e retângulos das linhas (hit-test), calculados no layout.
    pub(super) preview_rect: D2D_RECT_F,
    pub(super) preview_rows: Vec<(D2D_RECT_F, HWND)>,
    /// Instante do "reaparecer": a prévia espera mais quando a Dock acabou de sair
    /// do auto-hide e o cursor já está sobre o ícone (senão ela abre só de passar).
    pub(super) reveal_instant: Instant,
    pub(super) revealed_at: Option<Instant>,
    /// Intervalo atual do timer do auto-hide (entrada e saída têm ritmos diferentes).
    pub(super) visibility_timer_ms: u32,
    /// Pedido de reconstrução que chegou dentro do cooldown dos eventos de janela.
    pub(super) refresh_pending: bool,
    /// Última reconstrução disparada por evento de janela (base do cooldown).
    pub(super) last_refresh_at: Option<Instant>,
    pub(super) mouse_x_target: Option<f32>,
    pub(super) mouse_x_smooth: f32,
    pub(super) hover_intensity: f32,
    pub(super) hover_target: f32,
    pub(super) animating: bool,
    pub(super) last_anim_tick: Instant,
    pub(super) tracking_mouse: bool,
    pub(super) hidden_by_autohide: bool,
    /// Um jogo em tela cheia não esconde mais a Dock: ela passa a operar em
    /// overlay (só aparece no hot corner / quando revelada pelo atalho).
    pub(super) fullscreen_active: bool,
    /// Protege a Dock do auto-hide enquanto o popup nativo está aberto.
    pub(super) menu_open: bool,
    /// Reveal temporário disparado pela tecla Windows.
    pub(super) reveal_until: Option<Instant>,
    /// Mantém a Dock visível enquanto o Pulse Runner estiver aberto.
    pub(super) hold_from_launcher: bool,
    /// Menu Iniciar nativo em primeiro plano (runner pausado por jogo
    /// protegido ou desligado): a Dock aparece junto, sem hook de teclado.
    pub(super) start_menu_open: bool,
    /// Cache da última janela em foco verificada: (hwnd, é o Iniciar?).
    pub(super) start_probe: (isize, bool),
    /// Arraste de ícones com botão esquerdo: (chave do app, fixado?, x inicial).
    /// Guarda a chave em vez do índice para sobreviver ao reconcile de 1,1s.
    pub(super) drag_source: Option<(String, bool, f32)>,
    pub(super) dragging: bool,
    /// Posição atual da prévia do arraste entre os outros blocos do grupo.
    pub(super) drag_slot: Option<usize>,
    /// Widget pressionado (e o x inicial): vira arrasto depois do limiar.
    pub(super) widget_drag: Option<(WidgetKind, f32)>,
    /// Ordem dos widgets na prévia; `None` usa a salva.
    pub(super) widget_order_preview: Option<Vec<String>>,
    pub(super) win_x: i32,
    pub(super) win_y: i32,
    pub(super) pill_rect: D2D_RECT_F,
    pub(super) first_render_logged: bool,
    /// Widgets visíveis com a geometria do último layout.
    pub(super) widgets: Vec<WidgetSlot>,
    pub(super) widget_feed: WidgetFeed,
    pub(super) widget_fonts: Option<WidgetFonts>,
    /// Ícones do shell dos widgets (`downloads`, `trash`).
    pub(super) widget_icons: HashMap<&'static str, Option<ID2D1Bitmap>>,
    /// Capa do álbum decodificada: (chave da capa, bitmap).
    pub(super) media_art: Option<(String, Option<ID2D1Bitmap>)>,
    /// Estado da Lixeira com que o ícone foi carregado (cheia/vazia/sem leitura).
    pub(super) trash_full_drawn: Option<bool>,
    /// Apps abrindo (pulo do ícone), por chave do item.
    pub(super) launching: HashMap<String, LaunchBounce>,
}

impl DockState {
    pub(super) fn sync_appbar(&mut self) {
        let m = DockMetrics::from_config(&self.config, self.scale);
        if self.config.dock_auto_hide {
            if let Some(space) = self.appbar_space.take() {
                space.close();
            }
        } else {
            let thickness = m.reserved_workarea_thickness(self.scale);
            if let Some(ref space) = self.appbar_space {
                space.set_thickness(thickness);
            } else {
                match AppBarSpace::start(AppBarEdge::Bottom, thickness) {
                    Ok(space) => self.appbar_space = Some(space),
                    Err(err) => shell_log::error(
                        "dock_appbar",
                        "Falha ao iniciar AppBarSpace(bottom)",
                        &err,
                    ),
                }
            }
        }
    }

    pub(super) fn update_fonts(&mut self) {
        if let Ok((tf, bf, inf, pf)) = create_dock_fonts(&self.dwrite, self.scale) {
            self.tooltip_format = tf;
            self.badge_format = bf;
            self.initial_format = inf;
            self.preview_format = pf;
        }
        // Os widgets recriam fontes e bitmaps no próximo quadro, já no DPI novo.
        self.widget_fonts = None;
        self.widget_icons.clear();
        self.media_art = None;
    }

    pub(super) fn rebuild_items(&mut self) {
        self.refresh_widget_feed();
        let running = enumerate_top_windows(self.hwnd);
        let mut grouped: HashMap<String, (Option<String>, Vec<RunningWindow>)> = HashMap::new();
        let mut seen_order: Vec<String> = Vec::new();

        for win in running {
            let entry = grouped.entry(win.app_key.clone()).or_insert_with(|| {
                seen_order.push(win.app_key.clone());
                (win.source.clone(), Vec::new())
            });
            if entry.0.is_none() && win.source.is_some() {
                entry.0 = win.source.clone();
            }
            entry.1.push(win);
        }

        // Preserva ordem estável de HWNDs já conhecidos para cada app (clique cicla previsivelmente)
        let mut prev_order_by_key: HashMap<String, Vec<HWND>> = HashMap::new();
        for item in &self.items {
            prev_order_by_key.insert(item.key.clone(), item.windows.clone());
        }

        let stabilize_windows =
            |key: &str, wins: Vec<RunningWindow>| -> (Vec<HWND>, bool, String) {
                let active = wins.iter().any(|w| w.is_foreground);
                let fg_title = wins
                    .iter()
                    .find(|w| w.is_foreground)
                    .or_else(|| wins.first())
                    .map(|w| w.title.clone())
                    .unwrap_or_default();
                let current_hwnds: Vec<HWND> = wins.iter().map(|w| w.hwnd).collect();
                let mut stable: Vec<HWND> = prev_order_by_key
                    .get(key)
                    .map(|old| {
                        old.iter()
                            .copied()
                            .filter(|h| current_hwnds.contains(h))
                            .collect()
                    })
                    .unwrap_or_default();
                for h in current_hwnds {
                    if !stable.contains(&h) {
                        stable.push(h);
                    }
                }
                (stable, active, fg_title)
            };

        let mut items = Vec::new();
        let mut consumed = HashSet::new();

        // 0. Botão integrado do Explorador de Arquivos do Pulse (slot Finder estilo macOS)
        items.push(DockItem {
            key: PULSE_FILES_KEY.to_owned(),
            label: "Arquivos (Pulse)".to_owned(),
            source: None,
            windows: Vec::new(),
            pinned: true,
            is_pulse_files: true,
            split: false,
            pin_source: None,
            active: false,
            rect: D2D_RECT_F::default(),
            hit_left: 0.0,
            hit_right: 0.0,
        });

        // 1. Apps fixados pelo usuário na ordem salva
        for pinned_src in &self.config.dock_pinned_apps {
            let key = source_key(pinned_src);
            consumed.insert(key.clone());
            let (windows, active, fg_title, live_source) =
                if let Some((src, wins)) = grouped.remove(&key) {
                    let (windows, active, fg_title) = stabilize_windows(&key, wins);
                    (windows, active, fg_title, src)
                } else {
                    (Vec::new(), false, String::new(), None)
                };
            let base_name = display_name_from_source(pinned_src);
            let label = if base_name.is_empty() && !fg_title.is_empty() {
                fg_title
            } else {
                base_name
            };
            items.push(DockItem {
                key,
                label,
                // A pasta versionada do executável muda a cada atualização (Discord
                // `app-1.0.9271` → `9273`): com janela aberta, o caminho vivo é o que
                // abre a nova janela e extrai o ícone.
                source: live_source.or_else(|| Some(pinned_src.clone())),
                windows,
                pinned: true,
                is_pulse_files: false,
                split: false,
                pin_source: Some(pinned_src.clone()),
                active,
                rect: D2D_RECT_F::default(),
                hit_left: 0.0,
                hit_right: 0.0,
            });
        }

        // Caminho fixado que ficou numa pasta de versão antiga (Electron
        // `app-<versão>`, pacote MSIX): migra uma vez para o caminho vivo, senão
        // abrir/desafixar continuariam apontando para uma pasta que não existe.
        let stale: Vec<(String, String)> = items
            .iter()
            .filter(|it| it.pinned && !it.is_pulse_files && !it.split)
            .filter_map(|it| {
                let saved = it.pin_source.clone()?;
                let live = it.source.clone()?;
                (!live.eq_ignore_ascii_case(&saved) && !Path::new(&saved).exists())
                    .then_some((saved, live))
            })
            .collect();
        if !stale.is_empty() {
            let pinned: Vec<String> = self
                .config
                .dock_pinned_apps
                .iter()
                .map(|src| {
                    stale
                        .iter()
                        .find(|(old, _)| old == src)
                        .map(|(_, new)| new.clone())
                        .unwrap_or_else(|| src.clone())
                })
                .collect();
            match crate::beta_features::save_dock_order(
                pinned,
                self.config.dock_unpinned_order.clone(),
            ) {
                Ok(config) => {
                    self.config = config.clone();
                    notify_config_changed(&config);
                }
                Err(err) => {
                    shell_log::error("dock_pin_source", "Falha ao migrar caminho fixado", &err)
                }
            }
        }

        // 2. Apps abertos não fixados. A ordem salva por arraste tem prioridade;
        //    chaves ainda não salvas mantêm a ordem de enumeração (stable sort).
        let saved_unpinned_order = self.config.dock_unpinned_order.clone();
        let mut unpinned_keys: Vec<String> = seen_order
            .into_iter()
            .filter(|key| !consumed.contains(key))
            .collect();
        unpinned_keys.sort_by_key(|key| {
            saved_unpinned_order
                .iter()
                .position(|saved| source_key(saved) == *key)
                .unwrap_or(usize::MAX)
        });
        for key in unpinned_keys {
            let Some((src, wins)) = grouped.remove(&key) else {
                continue;
            };
            let (windows, active, fg_title) = stabilize_windows(&key, wins);
            let label = src
                .as_deref()
                .map(|source| display_name_from_source_with_title(source, &fg_title))
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("ApplicationFrameHost"))
                .unwrap_or_else(|| fg_title.chars().take(28).collect());
            items.push(DockItem {
                key,
                label,
                source: src,
                windows,
                pinned: false,
                is_pulse_files: false,
                split: false,
                pin_source: None,
                active,
                rect: D2D_RECT_F::default(),
                hit_left: 0.0,
                hit_right: 0.0,
            });
        }

        if self.config.dock_separate_windows {
            let foreground = unsafe { GetForegroundWindow() };
            items = expand_split_windows(items, foreground);
        }

        self.items = items;
        self.reapply_drag_preview();
        // O painel de hover aponta para uma chave: se o item perdeu as janelas
        // extras (ou virou item separado), fecha em vez de mostrar lista velha.
        if self.preview_key.as_deref().is_some_and(|key| {
            !self
                .items
                .iter()
                .any(|it| it.key == key && it.windows.len() > 1)
        }) {
            self.close_preview();
        }
        self.settle_launch_bounces();
        ITEM_COUNT.store(self.items.len(), Ordering::SeqCst);
        self.reposition_window();
    }

    pub(super) fn compute_layout(&mut self) -> (i32, i32) {
        let m = DockMetrics::from_config(&self.config, self.scale);
        let n = self.items.len();
        let has_sep = self.has_separator();
        let widget_kinds = self.visible_widget_kinds();
        let widgets_w = widgets_total_width(&widget_kinds, m.base_icon, m.gap);
        // Divisória + vão antes dos widgets quando há apps à esquerda.
        let widgets_lead = if widget_kinds.is_empty() || n == 0 {
            0.0
        } else {
            m.gap + m.sep_width
        };

        // Largura fixa em repouso + folga lateral para expansão suave de zoom e sombra
        let rest_icons_w = if n == 0 && widget_kinds.is_empty() {
            160.0 * self.scale
        } else {
            m.pad_x * 2.0
                + n as f32 * m.base_icon
                + n.saturating_sub(1) as f32 * m.gap
                + if has_sep { m.sep_width } else { 0.0 }
                + widgets_lead
                + widgets_w
        };
        let zoom_extra_w = if self.config.dock_magnification {
            (m.max_icon - m.base_icon) * 2.6
        } else {
            0.0
        };
        let total_w = rest_icons_w + zoom_extra_w + m.shadow_pad * 2.0;
        let preview_rows = self.preview_row_count();
        // A altura do painel fica SEMPRE reservada (linhas máximas). Redimensionar
        // a janela layered no meio do hover faz o Windows disparar WM_MOUSELEAVE
        // sintético antes do UpdateLayeredWindow com o bitmap novo (alpha 0), o que
        // fechava a prévia e piscava a Dock. Com altura fixa não existe resize
        // durante a interação; a área extra é transparente e recebe clique através.
        let reserved_preview_extra = PREVIEW_MAX_ROWS as f32 * PREVIEW_ROW_H * self.scale
            + 2.0 * PREVIEW_PAD * self.scale
            + PREVIEW_GAP * self.scale;
        let top_headroom = (m.max_icon - m.base_icon) + m.tooltip_space + reserved_preview_extra;
        let total_h = top_headroom + m.pill_height() + m.shadow_pad;

        let base_left = (total_w - rest_icons_w) * 0.5 + m.pad_x;
        let pinned_exists = self.items.iter().any(|i| i.pinned);

        // Calcula tamanho de cada slot com base em `mouse_x_smooth` e `hover_intensity`
        let mut sizes: Vec<f32> = Vec::with_capacity(n);
        let mut cursor_base = base_left;
        let mut saw_unpinned = false;
        let range = 2.1 * (m.base_icon + m.gap);

        for item in &self.items {
            if pinned_exists && !item.pinned && !saw_unpinned {
                cursor_base += m.sep_width;
                saw_unpinned = true;
            }
            let center_base = cursor_base + m.base_icon * 0.5;
            let scale_up = if self.config.dock_magnification && self.hover_intensity > 0.001 {
                let d = (self.mouse_x_smooth - center_base).abs();
                if d < range {
                    let f = 0.5 * (1.0 + (std::f32::consts::PI * d / range).cos());
                    m.base_icon + (m.max_icon - m.base_icon) * f * self.hover_intensity
                } else {
                    m.base_icon
                }
            } else {
                m.base_icon
            };
            sizes.push(scale_up);
            cursor_base += m.base_icon + m.gap;
        }

        let drawn_total_w: f32 = sizes.iter().sum::<f32>()
            + n.saturating_sub(1) as f32 * m.gap
            + if has_sep { m.sep_width } else { 0.0 }
            + widgets_lead
            + widgets_w;

        let pill_left = (total_w - drawn_total_w) * 0.5 - m.pad_x;
        let pill_right = pill_left + drawn_total_w + m.pad_x * 2.0;
        let pill_top = top_headroom;
        let pill_bottom = top_headroom + m.pill_height();
        self.pill_rect = D2D_RECT_F {
            left: pill_left,
            top: pill_top,
            right: pill_right,
            bottom: pill_bottom,
        };
        // Referência estável para o overlay do assistente (fica acima da pílula,
        // não da janela inteira que reserva altura do painel de janelas).
        // Topo da zona do painel: o overlay do assistente é ancorado aqui para não
        // ficar por cima das linhas de janelas (ele é TOPMOST e engolia o clique).
        let panel_extra = (PREVIEW_MAX_ROWS as f32 * PREVIEW_ROW_H + 2.0 * PREVIEW_PAD)
            * self.scale
            + PREVIEW_GAP * self.scale;
        let zone_top = pill_top - (m.max_icon - m.base_icon) - panel_extra;
        let hover_top = pill_top - (m.max_icon - m.base_icon) - m.tooltip_space;
        DOCK_HOVER_TOP.store(hover_top.round() as i32, Ordering::Relaxed);
        DOCK_ZONE_TOP.store(zone_top.round() as i32, Ordering::Relaxed);
        DOCK_PILL_TOP.store(pill_top.round() as i32, Ordering::Relaxed);
        DOCK_PILL_BOTTOM.store(pill_bottom.round() as i32, Ordering::Relaxed);

        let icon_bottom = pill_bottom - m.pad_bottom;
        let mut x = pill_left + m.pad_x;
        let mut saw_unpinned = false;
        let mut hovered = None;
        // O ícone arrastado "sai" da pílula; os vizinhos abrem espaço (prévia ao vivo).
        let drag_key = self
            .drag_source
            .as_ref()
            .filter(|_| self.dragging)
            .map(|(key, _, _)| key.clone());
        let drag_lift = DRAG_LIFT * self.scale;

        for (idx, (item, size)) in self.items.iter_mut().zip(sizes).enumerate() {
            if pinned_exists && !item.pinned && !saw_unpinned {
                x += m.sep_width;
                saw_unpinned = true;
            }
            // Pulo de abertura: o ícone sobe sem mexer na área de clique.
            let lift = self.launching.get(&item.key).map_or(0.0, |b| {
                launch_bounce_offset(
                    b.started.elapsed().as_secs_f32(),
                    m.base_icon * LAUNCH_BOUNCE_AMPLITUDE,
                )
            }) + if drag_key.as_deref() == Some(item.key.as_str()) {
                drag_lift
            } else {
                0.0
            };
            let top = icon_bottom - size - lift;
            item.rect = D2D_RECT_F {
                left: x,
                top,
                right: x + size,
                bottom: icon_bottom - lift,
            };
            item.hit_left = x - m.gap * 0.5;
            item.hit_right = x + size + m.gap * 0.5;

            if let Some(mx) = self.mouse_x_target {
                if mx >= item.hit_left && mx < item.hit_right {
                    hovered = Some(idx);
                }
            }
            x += size + m.gap;
        }

        // Faixa de widgets: tamanho fixo (sem lupa), alinhada à base dos ícones.
        self.widgets.clear();
        if !widget_kinds.is_empty() {
            // `x` já inclui o vão depois do último app; a divisória fica no meio.
            let mut wx = if n == 0 {
                pill_left + m.pad_x
            } else {
                x + m.sep_width
            };
            let dragged_widget = self.widget_drag.filter(|_| self.dragging).map(|(k, _)| k);
            for kind in widget_kinds {
                let w = kind.width_factor() * m.base_icon;
                let lift = if dragged_widget == Some(kind) {
                    drag_lift
                } else {
                    0.0
                };
                self.widgets.push(WidgetSlot {
                    kind,
                    rect: D2D_RECT_F {
                        left: wx,
                        top: icon_bottom - m.base_icon - lift,
                        right: wx + w,
                        bottom: icon_bottom - lift,
                    },
                });
                wx += w + m.gap;
            }
        }

        self.hovered_index = hovered;

        // Geometria do painel de janelas: ancorado acima do ícone, dentro da folga
        // que `preview_extra` reservou no topo da janela.
        self.preview_rows.clear();
        self.preview_rect = D2D_RECT_F::default();
        if preview_rows > 0 {
            if let Some(item) = self
                .preview_key
                .as_deref()
                .and_then(|key| self.items.iter().find(|it| it.key == key))
            {
                let w = PREVIEW_WIDTH * self.scale;
                let pad = PREVIEW_PAD * self.scale;
                let row_h = PREVIEW_ROW_H * self.scale;
                let h = preview_rows as f32 * row_h + pad * 2.0;
                let cx = (item.rect.left + item.rect.right) * 0.5;
                let max_left = (total_w - w - 4.0 * self.scale).max(4.0 * self.scale);
                let left = (cx - w * 0.5).clamp(4.0 * self.scale, max_left);
                let bottom = item.rect.top - PREVIEW_GAP * self.scale;
                let top = (bottom - h).max(2.0 * self.scale);
                self.preview_rect = D2D_RECT_F {
                    left,
                    top,
                    right: left + w,
                    bottom,
                };
                let mut row_y = top + pad;
                for &hwnd in item.windows.iter().take(preview_rows) {
                    self.preview_rows.push((
                        D2D_RECT_F {
                            left: left + pad * 0.5,
                            top: row_y,
                            right: left + w - pad * 0.5,
                            bottom: row_y + row_h,
                        },
                        hwnd,
                    ));
                    row_y += row_h;
                }
            }
        }
        (total_w.ceil() as i32, total_h.ceil() as i32)
    }

    pub(super) fn reposition_window(&mut self) {
        // Mesmo motivo de reassert_topmost: SetWindowPos(HWND_TOPMOST) aqui
        // sobe a Dock na frente do menu de contexto. O layout é reaplicado
        // logo depois que o popup fecha (handle_right_click).
        if self.menu_open {
            return;
        }
        let mon = primary_monitor_rect();
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
        if (scale - self.scale).abs() > 0.01 {
            self.scale = scale;
            self.update_fonts();
        }
        self.monitor = mon;

        let (width, height) = self.compute_layout();
        if width != self.surface.width || height != self.surface.height {
            if let Ok(new_surface) = DibSurface::new(width, height) {
                self.surface = new_surface;
            }
        }

        let m = DockMetrics::from_config(&self.config, self.scale);
        let mon_w = mon.right - mon.left;
        self.win_x = mon.left + (mon_w - width) / 2;
        self.win_y =
            mon.bottom - height - m.bottom_margin.round() as i32 + m.shadow_pad.round() as i32;

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(self.z_anchor()),
                self.win_x,
                self.win_y,
                width,
                height,
                SWP_NOACTIVATE,
            );
            if self.hidden_by_autohide {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            } else {
                let _ = ShowWindow(self.hwnd, SW_SHOWNA);
            }
        }
    }

    pub(super) fn ensure_icon_bitmap(&mut self, item: &DockItem) -> Option<ID2D1Bitmap> {
        let m = DockMetrics::from_config(&self.config, self.scale);
        let target_px = (m.max_icon.ceil() as u32).clamp(48, 128);
        if self.cached_icon_px != target_px {
            self.icon_cache.clear();
            self.cached_icon_px = target_px;
        }
        if let Some(cached) = self.icon_cache.get(&item.key) {
            if cached.is_some() || item.windows.is_empty() {
                return cached.clone();
            }
        }

        let img: Option<IconImage> = if item.is_pulse_files {
            Some(create_pulse_files_icon(target_px))
        } else {
            load_high_res_icon(
                item.windows.first().copied(),
                item.source.as_deref(),
                target_px,
            )
        };
        let bmp = img.and_then(|im| d2d_bitmap_from_icon(&self.dc_target, &im));
        self.icon_cache.insert(item.key.clone(), bmp.clone());
        bmp
    }

    pub(super) fn render(&mut self) {
        if self.hidden_by_autohide {
            return;
        }
        self.compute_layout();

        let items_snapshot = self.items.clone();
        let bitmaps: Vec<Option<ID2D1Bitmap>> = items_snapshot
            .iter()
            .map(|it| self.ensure_icon_bitmap(it))
            .collect();

        let dark = self.config.dock_theme == "dark";
        let s = self.scale;
        let m = DockMetrics::from_config(&self.config, s);
        let pill = self.pill_rect;
        let foreground = unsafe { GetForegroundWindow() };

        let pill_fill = if dark {
            rgba(0.115, 0.135, 0.168, 0.86)
        } else {
            rgba(0.955, 0.968, 0.985, 0.86)
        };
        let inner_highlight = if dark {
            rgba(1.0, 1.0, 1.0, 0.14)
        } else {
            rgba(1.0, 1.0, 1.0, 0.72)
        };
        let outer_border = if dark {
            rgba(0.0, 0.0, 0.0, 0.42)
        } else {
            rgba(0.15, 0.22, 0.30, 0.15)
        };
        let divider_color = if dark {
            rgba(1.0, 1.0, 1.0, 0.18)
        } else {
            rgba(0.16, 0.23, 0.31, 0.18)
        };
        let slot_fallback = if dark {
            rgba(0.20, 0.24, 0.30, 0.92)
        } else {
            rgba(0.84, 0.88, 0.93, 0.92)
        };
        let tooltip_bg = if dark {
            rgba(0.11, 0.13, 0.16, 0.95)
        } else {
            rgba(0.98, 0.99, 1.0, 0.96)
        };
        let tooltip_border = if dark {
            rgba(1.0, 1.0, 1.0, 0.16)
        } else {
            rgba(0.15, 0.22, 0.30, 0.16)
        };
        let text_color = if dark {
            rgba(0.94, 0.96, 0.99, 1.0)
        } else {
            rgba(0.11, 0.16, 0.22, 1.0)
        };
        let accent = rgba(0.94, 0.56, 0.07, 1.0); // #ef8f12
        let dot_idle = if dark {
            rgba(0.84, 0.89, 0.95, 0.65)
        } else {
            rgba(0.22, 0.29, 0.38, 0.62)
        };

        self.surface.clear_bits();
        let bind_rc = RECT {
            left: 0,
            top: 0,
            right: self.surface.width,
            bottom: self.surface.height,
        };

        unsafe {
            if let Err(err) = self.dc_target.BindDC(self.surface.memdc, &bind_rc) {
                shell_log::error("dock_render", "BindDC falhou na Dock", format!("{err}"));
                return;
            }
            self.dc_target.BeginDraw();
            self.dc_target.Clear(Some(&rgba(0.0, 0.0, 0.0, 0.0)));

            // Sombra suave embaixo da pílula (camadas suaves sem hard-cut)
            for (spread, y_off, alpha) in [
                (6.0 * s, 4.0 * s, 0.06),
                (3.5 * s, 2.5 * s, 0.08),
                (1.5 * s, 1.5 * s, 0.09),
            ] {
                if let Ok(sh_brush) = self
                    .dc_target
                    .CreateSolidColorBrush(&rgba(0.0, 0.0, 0.0, alpha), None)
                {
                    let sr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: pill.left - spread,
                            top: pill.top - spread * 0.25 + y_off,
                            right: pill.right + spread,
                            bottom: pill.bottom + spread * 0.65 + y_off,
                        },
                        radiusX: m.pill_radius + spread * 0.5,
                        radiusY: m.pill_radius + spread * 0.5,
                    };
                    self.dc_target.FillRoundedRectangle(&sr, &sh_brush);
                }
            }

            if let (
                Ok(pill_brush),
                Ok(inner_brush),
                Ok(outer_brush),
                Ok(div_brush),
                Ok(slot_brush),
                Ok(tt_bg_brush),
                Ok(tt_border_brush),
                Ok(text_brush),
                Ok(accent_brush),
                Ok(dot_brush),
                Ok(badge_bg_brush),
                Ok(badge_fg_brush),
            ) = (
                self.dc_target.CreateSolidColorBrush(&pill_fill, None),
                self.dc_target.CreateSolidColorBrush(&inner_highlight, None),
                self.dc_target.CreateSolidColorBrush(&outer_border, None),
                self.dc_target.CreateSolidColorBrush(&divider_color, None),
                self.dc_target.CreateSolidColorBrush(&slot_fallback, None),
                self.dc_target.CreateSolidColorBrush(&tooltip_bg, None),
                self.dc_target.CreateSolidColorBrush(&tooltip_border, None),
                self.dc_target.CreateSolidColorBrush(&text_color, None),
                self.dc_target.CreateSolidColorBrush(&accent, None),
                self.dc_target.CreateSolidColorBrush(&dot_idle, None),
                self.dc_target
                    .CreateSolidColorBrush(&rgba(0.94, 0.56, 0.07, 0.94), None),
                self.dc_target
                    .CreateSolidColorBrush(&rgba(1.0, 1.0, 1.0, 1.0), None),
            ) {
                // Pílula principal justa aos ícones
                let outer_rr = D2D1_ROUNDED_RECT {
                    rect: pill,
                    radiusX: m.pill_radius,
                    radiusY: m.pill_radius,
                };
                self.dc_target.FillRoundedRectangle(&outer_rr, &pill_brush);
                self.dc_target
                    .DrawRoundedRectangle(&outer_rr, &outer_brush, 1.0, None);

                let inner_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: pill.left + 1.0,
                        top: pill.top + 1.0,
                        right: pill.right - 1.0,
                        bottom: pill.bottom - 1.0,
                    },
                    radiusX: (m.pill_radius - 1.0).max(2.0),
                    radiusY: (m.pill_radius - 1.0).max(2.0),
                };
                self.dc_target
                    .DrawRoundedRectangle(&inner_rr, &inner_brush, 1.0, None);

                let has_sep = self.has_separator();
                let pinned_count = items_snapshot.iter().filter(|i| i.pinned).count();

                for (idx, item) in items_snapshot.iter().enumerate() {
                    if has_sep && idx == pinned_count {
                        let sep_x = item.rect.left - m.sep_width * 0.5 - m.gap * 0.45;
                        let sep_rect = D2D_RECT_F {
                            left: sep_x - 0.5,
                            top: pill.top + m.pad_top * 1.1,
                            right: sep_x + 0.5,
                            bottom: pill.bottom - m.pad_bottom * 0.9,
                        };
                        self.dc_target.FillRectangle(&sep_rect, &div_brush);
                    }

                    if let Some(ref bmp) = bitmaps[idx] {
                        self.dc_target.DrawBitmap(
                            bmp,
                            Some(&item.rect),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    } else {
                        let fallback_rr = D2D1_ROUNDED_RECT {
                            rect: item.rect,
                            radiusX: 10.0 * s,
                            radiusY: 10.0 * s,
                        };
                        self.dc_target
                            .FillRoundedRectangle(&fallback_rr, &slot_brush);
                        let initial = item
                            .label
                            .chars()
                            .next()
                            .unwrap_or('?')
                            .to_uppercase()
                            .to_string();
                        let wide: Vec<u16> = initial.encode_utf16().collect();
                        self.dc_target.DrawText(
                            &wide,
                            &self.initial_format,
                            &item.rect,
                            &text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // Badge numérico discreto no canto superior direito quando >1 janela aberta
                    if item.windows.len() > 1 {
                        let badge_txt = item.windows.len().min(99).to_string();
                        let badge_sz = 15.0 * s;
                        let badge_rect = D2D_RECT_F {
                            left: item.rect.right - badge_sz + 1.0 * s,
                            top: item.rect.top - 1.0 * s,
                            right: item.rect.right + 1.0 * s,
                            bottom: item.rect.top + badge_sz - 1.0 * s,
                        };
                        let badge_rr = D2D1_ROUNDED_RECT {
                            rect: badge_rect,
                            radiusX: badge_sz * 0.5,
                            radiusY: badge_sz * 0.5,
                        };
                        self.dc_target
                            .FillRoundedRectangle(&badge_rr, &badge_bg_brush);
                        let wide: Vec<u16> = badge_txt.encode_utf16().collect();
                        self.dc_target.DrawText(
                            &wide,
                            &self.badge_format,
                            &badge_rect,
                            &badge_fg_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // Um ponto por janela aberta (o da janela em foco fica destacado);
                    // várias janelas não viram uma linha única.
                    if !item.windows.is_empty() {
                        let cx = (item.rect.left + item.rect.right) * 0.5;
                        let visible = item.windows.len().min(6);
                        let dot_h = 3.5 * s;
                        let gap = 2.2 * s;
                        let active_pos = item
                            .windows
                            .iter()
                            .position(|&h| h == foreground)
                            // Sem foreground rastreado (ex.: menu nativo aberto), o
                            // item marcado como ativo destaca a primeira janela.
                            .or_else(|| item.active.then_some(0));
                        let widths: Vec<f32> = (0..visible)
                            .map(|pos| {
                                if Some(pos) == active_pos {
                                    8.0 * s
                                } else {
                                    4.0 * s
                                }
                            })
                            .collect();
                        let total =
                            widths.iter().sum::<f32>() + gap * visible.saturating_sub(1) as f32;
                        let dot_y = pill.bottom - m.pad_bottom * 0.55 - dot_h * 0.5;
                        let mut dot_x = cx - total * 0.5;
                        for (pos, width) in widths.iter().enumerate() {
                            let dot_rr = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: dot_x,
                                    top: dot_y,
                                    right: dot_x + width,
                                    bottom: dot_y + dot_h,
                                },
                                radiusX: dot_h * 0.5,
                                radiusY: dot_h * 0.5,
                            };
                            let brush = if Some(pos) == active_pos {
                                &accent_brush
                            } else {
                                &dot_brush
                            };
                            self.dc_target.FillRoundedRectangle(&dot_rr, brush);
                            dot_x += width + gap;
                        }
                    }
                }

                self.draw_widgets(dark, &div_brush);

                // Painel de janelas do ícone sob o cursor: escolhe a janela direto,
                // sem ciclar por cliques no ícone.
                if !self.preview_rows.is_empty() {
                    let panel_rr = D2D1_ROUNDED_RECT {
                        rect: self.preview_rect,
                        radiusX: 12.0 * s,
                        radiusY: 12.0 * s,
                    };
                    self.dc_target.FillRoundedRectangle(&panel_rr, &tt_bg_brush);
                    self.dc_target
                        .DrawRoundedRectangle(&panel_rr, &tt_border_brush, 1.0, None);
                    let pad = PREVIEW_PAD * s;
                    for (row, (rect, hwnd)) in self.preview_rows.iter().enumerate() {
                        if self.preview_hover == Some(row) {
                            let tint = if dark {
                                rgba(1.0, 1.0, 1.0, 0.10)
                            } else {
                                rgba(0.15, 0.22, 0.30, 0.08)
                            };
                            if let Ok(brush) = self.dc_target.CreateSolidColorBrush(&tint, None) {
                                let rr = D2D1_ROUNDED_RECT {
                                    rect: *rect,
                                    radiusX: 8.0 * s,
                                    radiusY: 8.0 * s,
                                };
                                self.dc_target.FillRoundedRectangle(&rr, &brush);
                            }
                        }
                        let mid_y = (rect.top + rect.bottom) * 0.5;
                        let marker = D2D_RECT_F {
                            left: rect.left + pad * 0.8,
                            top: mid_y - 2.0 * s,
                            right: rect.left + pad * 0.8 + 4.0 * s,
                            bottom: mid_y + 2.0 * s,
                        };
                        let marker_rr = D2D1_ROUNDED_RECT {
                            rect: marker,
                            radiusX: 2.0 * s,
                            radiusY: 2.0 * s,
                        };
                        let marker_brush = if *hwnd == foreground {
                            &accent_brush
                        } else {
                            &dot_brush
                        };
                        self.dc_target
                            .FillRoundedRectangle(&marker_rr, marker_brush);
                        let text_rect = D2D_RECT_F {
                            left: rect.left + pad * 1.8,
                            right: rect.right - pad * 0.5,
                            top: rect.top,
                            bottom: rect.bottom,
                        };
                        let title = short_window_title(*hwnd, 36);
                        let wide: Vec<u16> = title.encode_utf16().collect();
                        self.dc_target.DrawText(
                            &wide,
                            &self.preview_format,
                            &text_rect,
                            &text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // Pílula flutuante de tooltip acima do ícone (ou widget) em foco
                // (ao redor é alpha = 0!).
                let app_tip = self
                    .hovered_index
                    .filter(|_| self.preview_key.is_none())
                    .and_then(|idx| items_snapshot.get(idx))
                    .map(|item| {
                        let tip = if item.windows.len() > 1 {
                            format!("{} ({})", item.label, item.windows.len())
                        } else {
                            item.label.clone()
                        };
                        (tip, item.rect)
                    });
                let widget_tip = || {
                    let mx = self.mouse_x_target?;
                    if self.preview_key.is_some() || self.dragging {
                        return None;
                    }
                    let kind = self.widget_at(mx, pill.top + m.pad_top + 1.0)?;
                    let rect = self.widgets.iter().find(|w| w.kind == kind)?.rect;
                    Some((self.widget_tooltip(kind), rect))
                };
                if let Some((tip, tip_anchor)) = app_tip.or_else(widget_tip) {
                    {
                        let wide: Vec<u16> = tip.encode_utf16().collect();
                        let text_w = self.measure_tooltip_width(&wide).min(240.0 * s);
                        let tip_w = text_w + 20.0 * s;
                        let tip_h = 24.0 * s;
                        let cx = (tip_anchor.left + tip_anchor.right) * 0.5;
                        let mut left = cx - tip_w * 0.5;
                        left = left.clamp(
                            4.0 * s,
                            (self.surface.width as f32 - tip_w - 4.0 * s).max(4.0 * s),
                        );
                        let bottom = (tip_anchor.top - 7.0 * s).max(tip_h + 2.0 * s);
                        let top = bottom - tip_h;

                        let tip_rect = D2D_RECT_F {
                            left,
                            top,
                            right: left + tip_w,
                            bottom,
                        };
                        let tip_rr = D2D1_ROUNDED_RECT {
                            rect: tip_rect,
                            radiusX: 10.0 * s,
                            radiusY: 10.0 * s,
                        };
                        self.dc_target.FillRoundedRectangle(&tip_rr, &tt_bg_brush);
                        self.dc_target
                            .DrawRoundedRectangle(&tip_rr, &tt_border_brush, 1.0, None);
                        self.dc_target.DrawText(
                            &wide,
                            &self.tooltip_format,
                            &tip_rect,
                            &text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            }

            if let Err(err) = self.dc_target.EndDraw(None, None) {
                shell_log::error("dock_render", "EndDraw falhou na Dock", format!("{err}"));
            }
            let _ = GdiFlush();

            let size = SIZE {
                cx: self.surface.width,
                cy: self.surface.height,
            };
            let pos = POINT {
                x: self.win_x,
                y: self.win_y,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ulw = windows::Win32::UI::WindowsAndMessaging::UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&pos),
                Some(&size),
                Some(self.surface.memdc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            if let Err(err) = ulw {
                shell_log::error(
                    "dock_render",
                    "UpdateLayeredWindow falhou na Dock",
                    format!(
                        "{err} pos=({},{}) size={}x{}",
                        pos.x, pos.y, size.cx, size.cy
                    ),
                );
            } else if !self.first_render_logged {
                self.first_render_logged = true;
                shell_log::info(
                    "dock_render",
                    format!(
                        "Primeiro frame da Dock renderizado {}x{} pos=({},{}) scale={:.2} itens={}",
                        size.cx,
                        size.cy,
                        pos.x,
                        pos.y,
                        self.scale,
                        items_snapshot.len()
                    ),
                );
            }
        }
    }

    pub(super) fn measure_tooltip_width(&self, wide: &[u16]) -> f32 {
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(
                wide,
                &self.tooltip_format,
                320.0 * self.scale,
                28.0 * self.scale,
            ) else {
                return (wide.len() as f32) * 7.0 * self.scale;
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            let _ = layout.GetMetrics(&mut metrics);
            metrics.width.ceil()
        }
    }

    pub(super) fn step_animation(&mut self) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_anim_tick)
            .as_secs_f32()
            .min(0.05);
        self.last_anim_tick = now;

        let follow = 1.0 - (-dt / 0.045).exp();
        if let Some(target_x) = self.mouse_x_target {
            self.mouse_x_smooth += (target_x - self.mouse_x_smooth) * follow;
        }
        self.hover_intensity +=
            (self.hover_target - self.hover_intensity) * (1.0 - (-dt / 0.06).exp());

        let settled_hover = (self.hover_target - self.hover_intensity).abs() < 0.01;
        let settled_mouse = self
            .mouse_x_target
            .is_none_or(|tx| (tx - self.mouse_x_smooth).abs() < 0.4);
        // Pulo de abertura vence o tempo limite aqui também (sem esperar o reconcile).
        self.launching
            .retain(|_, b| b.started.elapsed() < LAUNCH_BOUNCE_TIMEOUT);
        if settled_hover && settled_mouse && self.launching.is_empty() {
            self.hover_intensity = self.hover_target;
            if let Some(tx) = self.mouse_x_target {
                self.mouse_x_smooth = tx;
            }
            self.animating = false;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ANIM_ID);
            }
        }
        self.render();
    }

    pub(super) fn start_animation(&mut self) {
        if !self.animating {
            self.animating = true;
            self.last_anim_tick = Instant::now();
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_ANIM_ID, TIMER_ANIM_MS, None);
            }
        }
    }

    pub(super) fn item_index_at(&self, x: f32, y: f32) -> Option<usize> {
        self.items.iter().position(|it| {
            x >= it.hit_left && x < it.hit_right && y >= it.rect.top && y <= self.pill_rect.bottom
        })
    }

    pub(super) fn handle_left_click(&mut self, x: f32, y: f32) {
        if self.handle_widget_click(x, y) {
            return;
        }
        let Some(idx) = self.item_index_at(x, y) else {
            return;
        };
        let Some(item) = self.items.get(idx).cloned() else {
            return;
        };

        if item.is_pulse_files {
            open_standalone_files_window();
            return;
        }

        if item.windows.is_empty() {
            // Já está abrindo: um segundo clique não abre outra instância.
            if self.is_launching(&item.key) {
                return;
            }
            if let Some(ref src) = item.source {
                launch_source(src);
                self.begin_launch_bounce(&item.key, 0);
            }
            return;
        }

        unsafe {
            let fg = GetForegroundWindow();
            let focused_pos = if IsIconic(fg).as_bool() {
                None
            } else {
                item.windows.iter().position(|&h| h == fg)
            };
            match focused_pos {
                Some(_) if item.windows.len() == 1 => {
                    let target = item.windows[0];
                    let _ = ShowWindow(target, SW_MINIMIZE);
                    if !IsIconic(target).as_bool() {
                        let _ = PostMessageW(
                            Some(target),
                            WM_SYSCOMMAND,
                            WPARAM(SC_MINIMIZE as usize),
                            LPARAM(0),
                        );
                    }
                }
                Some(i) => {
                    let next = item.windows[(i + 1) % item.windows.len()];
                    focus_window_async(next);
                }
                None => {
                    let target = item
                        .windows
                        .iter()
                        .copied()
                        .find(|&h| IsWindow(Some(h)).as_bool() && !IsIconic(h).as_bool())
                        .unwrap_or(item.windows[0]);
                    focus_window_async(target);
                }
            }
        }
    }

    /// Inicia um candidato a arraste. Ícones sem origem (botão Arquivos) não
    /// participam: clique neles continua abrindo o módulo.
    pub(super) fn start_drag_candidate(&mut self, x: f32, y: f32) {
        self.widget_drag = None;
        self.widget_order_preview = None;
        if let Some(kind) = self.widget_at(x, y) {
            self.drag_source = None;
            self.dragging = false;
            self.widget_drag = Some((kind, x));
            self.mouse_x_target = None;
            self.hovered_index = None;
            self.hover_target = 0.0;
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
            return;
        }
        let Some(idx) = self.item_index_at(x, y) else {
            self.drag_source = None;
            self.dragging = false;
            return;
        };
        let Some(item) = self.items.get(idx) else {
            self.drag_source = None;
            self.dragging = false;
            return;
        };
        if item.is_pulse_files || item.source.is_none() || item.split {
            self.drag_source = None;
            self.dragging = false;
            return;
        }
        self.drag_source = Some((item.key.clone(), item.pinned, x));
        self.dragging = false;
        self.drag_slot = None;
        self.mouse_x_target = None;
        self.hovered_index = None;
        self.hover_target = 0.0;
        unsafe {
            let _ = SetCapture(self.hwnd);
        }
    }

    /// Solta o ícone: arraste confirma a nova ordem, clique simples mantém o
    /// comportamento original (focar/lançar app).
    pub(super) fn finish_drag_or_click(&mut self, x: f32, y: f32) {
        let was_dragging = self.dragging;
        let source = self.drag_source.take();
        // Antes do `ReleaseCapture`: ele dispara `WM_CAPTURECHANGED`, que cancelaria.
        let widget = self.widget_drag.take();
        self.dragging = false;
        unsafe {
            let _ = ReleaseCapture();
        }

        if was_dragging {
            if let Some((key, pinned, _)) = source {
                self.commit_dock_reorder(&key, pinned);
            } else if widget.is_some() {
                self.commit_widget_reorder();
            }
            self.render();
            return;
        }
        self.handle_left_click(x, y);
    }

    /// Prévia ao vivo do arraste: os vizinhos abrem espaço enquanto o ícone
    /// passa por eles (como na Dock do Linux). O destino conta só os OUTROS
    /// blocos do grupo cujo centro está à esquerda do cursor, então a troca
    /// não oscila quando o vizinho muda de lugar.
    pub(super) fn update_drag_preview(&mut self, x: f32) {
        let Some((key, pinned, _)) = self.drag_source.clone() else {
            return;
        };
        let centers: Vec<f32> = dock_units(&self.items, pinned)
            .into_iter()
            .filter(|unit| unit.key != key)
            .map(|unit| (self.items[unit.first].rect.left + self.items[unit.last].rect.right) * 0.5)
            .collect();
        let slot = centers.iter().filter(|center| **center < x).count();
        if self.drag_slot == Some(slot) {
            return;
        }
        if move_dock_unit(&mut self.items, &key, pinned, slot) {
            self.drag_slot = Some(slot);
        }
    }

    /// Reaplica a prévia depois de um reconcile no meio do arraste (o reconcile
    /// remonta `items` na ordem salva).
    fn reapply_drag_preview(&mut self) {
        if !self.dragging {
            return;
        }
        if let (Some((key, pinned, _)), Some(slot)) = (self.drag_source.clone(), self.drag_slot) {
            move_dock_unit(&mut self.items, &key, pinned, slot);
        }
    }

    /// Arraste cancelado (captura perdida): volta à ordem salva.
    pub(super) fn cancel_drag(&mut self) {
        let moved = self.drag_slot.take().is_some();
        self.dragging = false;
        self.drag_source = None;
        self.widget_drag = None;
        self.widget_order_preview = None;
        if moved {
            self.rebuild_items();
        }
    }

    /// Grava a ordem que a prévia deixou na tela, dentro do próprio grupo
    /// (fixados com fixados, abertos com abertos). Cruzar a divisória não
    /// altera o estado de fixação.
    pub(super) fn commit_dock_reorder(&mut self, src_key: &str, src_pinned: bool) {
        if self.drag_slot.take().is_none() {
            return;
        }
        // Vizinhos do item na tela, já na posição nova: a lista salva é
        // ancorada neles (ela pode ter entradas que não aparecem na Dock).
        let units = dock_units(&self.items, src_pinned);
        let Some(pos) = units.iter().position(|unit| unit.key == src_key) else {
            return;
        };
        let before = units.get(pos + 1).map(|unit| unit.key.clone());
        let after = pos
            .checked_sub(1)
            .and_then(|p| units.get(p))
            .map(|unit| unit.key.clone());

        let updated = if src_pinned {
            // Parte da lista SALVA (não dos itens da tela): com "separar janelas"
            // um app fixado com N janelas vira N itens `split`, e reconstruir a
            // ordem a partir da tela apagaria esse app do config.
            let mut entries: Vec<String> = self.config.dock_pinned_apps.clone();
            for item in self
                .items
                .iter()
                .filter(|it| it.pinned && !it.is_pulse_files && !it.split)
            {
                if !entries.iter().any(|src| source_key(src) == item.key) {
                    if let Some(src) = item.source.clone() {
                        entries.push(src);
                    }
                }
            }
            let Some(entries) = place_in_saved_order(
                entries,
                &source_key,
                src_key,
                before.as_deref(),
                after.as_deref(),
            ) else {
                self.rebuild_items();
                return;
            };
            crate::beta_features::save_dock_order(entries, self.config.dock_unpinned_order.clone())
        } else {
            // Mesma regra para abertos: a lista salva é preservada e só muda de
            // posição; apps que ainda não estavam nela entram no fim. Um app com
            // janelas separadas entra pela chave do app (sem `#hwnd`), para servir
            // de âncora como os demais.
            let mut order: Vec<String> = self.config.dock_unpinned_order.clone();
            for unit in &units {
                if !order.iter().any(|saved| source_key(saved) == unit.key) {
                    order.push(unit.key.clone());
                }
            }
            let Some(order) = place_in_saved_order(
                order,
                &source_key,
                src_key,
                before.as_deref(),
                after.as_deref(),
            ) else {
                self.rebuild_items();
                return;
            };
            crate::beta_features::save_dock_order(self.config.dock_pinned_apps.clone(), order)
        };

        match updated {
            Ok(config) => {
                self.config = config.clone();
                notify_config_changed(&config);
                self.rebuild_items();
            }
            Err(err) => {
                shell_log::error("dock_reorder", "Falha ao salvar ordem da Dock", &err);
                // A prévia não foi gravada: a tela volta à ordem salva.
                self.rebuild_items();
            }
        }
    }

    pub(super) fn handle_wheel(&self, x: f32, y: f32, delta: i16) {
        let Some(idx) = self.item_index_at(x, y) else {
            return;
        };
        let Some(item) = self.items.get(idx) else {
            return;
        };
        if item.windows.len() < 2 {
            return;
        }
        unsafe {
            let fg = GetForegroundWindow();
            let cur = item.windows.iter().position(|&h| h == fg).unwrap_or(0);
            let next = if delta < 0 {
                (cur + 1) % item.windows.len()
            } else {
                (cur + item.windows.len() - 1) % item.windows.len()
            };
            focus_window_async(item.windows[next]);
        }
    }

    pub(super) fn handle_right_click(&mut self, x: f32, y: f32) {
        let clicked_widget = self.widget_at(x, y);
        let clicked_item = self
            .item_index_at(x, y)
            .and_then(|i| self.items.get(i).cloned())
            .filter(|_| clicked_widget.is_none());

        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let mut open_hwnds: Vec<HWND> = Vec::new();

            if let Some(kind) = clicked_widget {
                self.append_widget_menu(menu, kind);
            }
            if let Some(ref target) = clicked_item {
                if target.is_pulse_files {
                    let _ = AppendMenuW(
                        menu,
                        MF_STRING,
                        MENU_OPEN_FILES as usize,
                        w!("Abrir Arquivos no Pulse"),
                    );
                    let _ = AppendMenuW(
                        menu,
                        MF_STRING,
                        MENU_OPEN_OVERVIEW as usize,
                        w!("Abrir Visão geral do Pulse"),
                    );
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                } else {
                    if !target.windows.is_empty() {
                        let fg = GetForegroundWindow();
                        for (wi, &win_hwnd) in target.windows.iter().take(10).enumerate() {
                            let title = menu_window_title(win_hwnd);
                            let wide: Vec<u16> =
                                title.encode_utf16().chain(std::iter::once(0)).collect();
                            let flags = if win_hwnd == fg {
                                MF_STRING | MF_CHECKED
                            } else {
                                MF_STRING
                            };
                            let _ = AppendMenuW(
                                menu,
                                flags,
                                (MENU_FOCUS_WINDOW_BASE as usize) + wi,
                                PCWSTR(wide.as_ptr()),
                            );
                            open_hwnds.push(win_hwnd);
                        }
                        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                    }

                    if target.source.is_some() {
                        let _ = AppendMenuW(
                            menu,
                            MF_STRING,
                            MENU_NEW_WINDOW as usize,
                            w!("Nova janela"),
                        );
                        let pin_label = if target.pinned {
                            w!("Desafixar da Dock")
                        } else {
                            w!("Fixar na Dock")
                        };
                        let _ = AppendMenuW(menu, MF_STRING, MENU_PIN_TOGGLE as usize, pin_label);
                    }

                    if !target.windows.is_empty() {
                        let close_label = if target.windows.len() > 1 {
                            w!("Fechar todas as janelas")
                        } else {
                            w!("Fechar janela")
                        };
                        let _ =
                            AppendMenuW(menu, MF_STRING, MENU_CLOSE_WINDOWS as usize, close_label);
                    }
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                }
            }

            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_SETTINGS as usize,
                w!("Configurar Pulse Shell"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_RESTORE_TASKBAR as usize,
                w!("Restaurar barra do Windows e desligar Pulse Shell"),
            );

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            // Como na barra nativa, o menu abre inteiro acima da Dock: alinhar
            // a base ao cursor fazia o popup cobrir os ícones. Com
            // TPM_BOTTOMALIGN, pt.y é a base do menu.
            let pill_top = self.win_y + self.pill_rect.top.round() as i32;
            if pill_top < pt.y {
                pt.y = pill_top;
            }
            // Marca `menu_open = true` ANTES de `SetForegroundWindow`:
            // o menu modal e a troca de foco disparam WM_MOUSELEAVE/WM_TIMER na
            // Dock; sem esta guarda antes do foco, o auto-hide escondia a Dock
            // e derrubava o popup recém-aberto.
            self.menu_open = true;
            // A janela da Dock usa WS_EX_NOACTIVATE; removemos temporariamente
            // apenas durante o menu modal para o Windows aceitar o foco em
            // `SetForegroundWindow` e manter o `TrackPopupMenu` aberto ao mover
            // o cursor para cima das opções.
            let prev_ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let _ = SetWindowLongPtrW(
                self.hwnd,
                GWL_EXSTYLE,
                prev_ex & !(WS_EX_NOACTIVATE.0 as isize),
            );
            // Reaplica o estilo na hora: sem SWP_FRAMECHANGED o Windows continua
            // tratando a janela como não-ativável e o popup fecha ao mover o mouse.
            let _ = SetWindowPos(
                self.hwnd,
                Some(self.z_anchor()),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            // `SetForegroundWindow` de um processo em segundo plano é recusado e o
            // popup ficava "inativo" — fechava ao levar o cursor para as opções.
            // O AttachThreadInput destrava a troca de foco (mesma técnica do foco
            // de janelas) e deixa o menu realmente modal.
            let foreground = GetForegroundWindow();
            let mut fg_pid = 0u32;
            let fg_thread = GetWindowThreadProcessId(foreground, Some(&mut fg_pid));
            let own_thread = GetCurrentThreadId();
            let attached = fg_thread != 0
                && fg_thread != own_thread
                && AttachThreadInput(own_thread, fg_thread, true).as_bool();
            let _ = SetForegroundWindow(self.hwnd);
            if attached {
                let _ = AttachThreadInput(own_thread, fg_thread, false);
            }
            let selected = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                Some(0),
                self.hwnd,
                None,
            );
            let _ = SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, prev_ex);
            self.menu_open = false;
            let _ = DestroyMenu(menu);
            if self.cursor_over_dock() {
                self.reveal_until = Some(Instant::now() + Duration::from_millis(350));
            }
            // Reaplica layout e TOPMOST agora que o popup fechou (o guard em
            // reposition_window/reassert_topmost impede fazer isso durante).
            self.reposition_window();
            self.update_visibility_state();
            self.render();

            let cmd = selected.0 as u32;
            if let Some(kind) = clicked_widget {
                if (MENU_WIDGET_OPEN..=MENU_WIDGET_LAST).contains(&cmd) {
                    self.run_widget_menu(kind, cmd);
                    return;
                }
            }
            if cmd >= MENU_FOCUS_WINDOW_BASE {
                let wi = (cmd - MENU_FOCUS_WINDOW_BASE) as usize;
                if let Some(&target_hwnd) = open_hwnds.get(wi) {
                    focus_window_async(target_hwnd);
                }
                return;
            }

            match cmd {
                MENU_OPEN_FILES => open_standalone_files_window(),
                MENU_OPEN_OVERVIEW => open_main_module("Visão geral"),
                MENU_NEW_WINDOW => {
                    if let Some(item) = clicked_item {
                        if let Some(src) = item.source.as_deref() {
                            launch_source(src);
                            self.begin_launch_bounce(&item.key, item.windows.len());
                        }
                    }
                }
                MENU_PIN_TOGGLE => {
                    if let Some(target) = clicked_item {
                        // O caminho salvo pode estar numa pasta de versão antiga: desafixar
                        // usa exatamente a entrada do config, não o caminho vivo da janela.
                        if let Some(src) = target.pin_source.or(target.source) {
                            if let Ok(updated) = crate::beta_features::toggle_pinned_app(&src) {
                                self.config = updated.clone();
                                notify_config_changed(&updated);
                                self.rebuild_items();
                                self.render();
                            }
                        }
                    }
                }
                MENU_CLOSE_WINDOWS => {
                    if let Some(target) = clicked_item {
                        for win_hwnd in target.windows {
                            let _ = PostMessageW(Some(win_hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                }
                MENU_OPEN_SETTINGS => open_beta_settings_in_main(),
                MENU_RESTORE_TASKBAR => trigger_emergency_restore_from_shell(),
                _ => {}
            }
        }
    }

    /// Em tela cheia, jogos em modo exclusivo recolocam a própria janela no
    /// topo da Z-order. Reafirmar TOPMOST a cada tick mantém a Dock acima deles
    /// (em jogos borderless isso é suficiente).
    pub(super) fn reassert_topmost(&self) {
        // Com o menu de contexto aberto (TrackPopupMenu), reafirmar TOPMOST
        // sobe a Dock acima do próprio popup — ele é topmost e filho desta
        // janela. A Z-order volta a ser reafirmada quando o menu fecha.
        if self.menu_open {
            return;
        }
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(self.z_anchor()),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }

    /// O cursor está sobre a janela da Dock.
    pub(super) fn cursor_over_dock(&self) -> bool {
        let mut cursor = POINT::default();
        let mut rect = RECT::default();
        unsafe {
            if GetCursorPos(&mut cursor).is_err() || GetWindowRect(self.hwnd, &mut rect).is_err() {
                return false;
            }
        }
        cursor.x >= rect.left
            && cursor.x < rect.right
            && cursor.y >= rect.top
            && cursor.y < rect.bottom
    }

    /// Posição na Z-order: acima de tudo, exceto com o Iniciar nativo aberto.
    /// Nesse caso a Dock fica logo abaixo dele (como a barra nativa): o
    /// Iniciar se ancora na altura da barra de 48 px, e a Dock maior (e a lupa,
    /// que cresce para cima) cobria a borda inferior do menu.
    pub(super) fn z_anchor(&self) -> HWND {
        if self.start_menu_open && self.start_probe.1 && self.start_probe.0 != 0 {
            HWND(self.start_probe.0 as *mut _)
        } else {
            HWND_TOPMOST
        }
    }

    /// Indica se a janela em primeiro plano é o Menu Iniciar/Pesquisa nativos.
    /// Só lê o foreground (nada de hook), com cache por hwnd.
    pub(super) fn probe_start_menu(&mut self) -> bool {
        let foreground = unsafe { GetForegroundWindow() };
        let key = foreground.0 as isize;
        if key == 0 {
            return false;
        }
        if self.start_probe.0 != key {
            self.start_probe = (key, is_start_menu_window(foreground));
        }
        self.start_probe.1
    }

    /// Aplica a lupa conforme a posição do cursor (coordenadas da janela).
    pub(super) fn apply_hover(&mut self, x: f32, y: f32) {
        let over_item = self.item_index_at(x, y).is_some()
            || (y >= self.pill_rect.top
                && y <= self.pill_rect.bottom
                && x >= self.pill_rect.left
                && x <= self.pill_rect.right);
        if over_item {
            if self.mouse_x_target.is_none() {
                self.mouse_x_smooth = x;
            }
            self.mouse_x_target = Some(x);
            self.hover_target = 1.0;
        } else {
            self.mouse_x_target = None;
            self.hovered_index = None;
            self.hover_target = 0.0;
        }
        self.start_animation();
    }

    pub(super) fn sync_hover_from_cursor(&mut self, cursor: POINT) {
        if self.dragging || self.menu_open {
            return;
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) }.is_err() {
            return;
        }
        let inside = cursor.x >= rect.left
            && cursor.x < rect.right
            && cursor.y >= rect.top
            && cursor.y < rect.bottom;
        if inside {
            self.apply_hover((cursor.x - rect.left) as f32, (cursor.y - rect.top) as f32);
        } else if self.mouse_x_target.is_some() {
            self.apply_hover(-1.0, -1.0);
        }
    }

    /// Milissegundos desde a última reconstrução por evento de janela
    /// (`None` = nunca houve uma desde o arranque).
    pub(super) fn last_refresh_ms_ago(&self) -> Option<u64> {
        self.last_refresh_at
            .map(|at| at.elapsed().as_millis().min(u64::MAX as u128) as u64)
    }

    /// Reconstrói e desenha por causa de um evento de janela, marcando o
    /// cooldown (`REFRESH_MIN_INTERVAL_MS`).
    pub(super) fn refresh_items_agora(&mut self) {
        self.rebuild_items();
        self.render();
        self.refresh_pending = false;
        self.last_refresh_at = Some(Instant::now());
    }

    /// Roda o pedido que caiu no cooldown, no tick do auto-hide (120 ms).
    /// Oculta, não há o que desenhar: o pedido é descartado lá na revelação
    /// (`update_visibility_state` já reconstrói antes de posicionar).
    pub(super) fn flush_pending_refresh(&mut self) {
        if !self.refresh_pending || self.hidden_by_autohide {
            return;
        }
        if !refresh_items_pode_reconstruir(self.last_refresh_ms_ago()) {
            return;
        }
        self.refresh_items_agora();
    }

    pub(super) fn update_visibility_state(&mut self) {
        let fullscreen = is_foreground_fullscreen_on_primary(self.hwnd);
        let now = Instant::now();
        if self.reveal_until.is_some_and(|until| now >= until) {
            self.reveal_until = None;
        }
        let start_open = self.probe_start_menu();
        if start_open != self.start_menu_open {
            shell_log::info(
                "dock_visibility",
                if start_open {
                    "Menu Iniciar aberto; Dock visível"
                } else {
                    "Menu Iniciar fechado; Dock liberada"
                },
            );
            self.start_menu_open = start_open;
            // Reaplica a Z-order na hora: abaixo do Iniciar ou de volta ao topo.
            self.reassert_topmost();
            // Clicar na Dock fecha o Iniciar no mouse-down; com um jogo em tela
            // cheia por trás, o tick seguinte escondia a Dock antes do
            // mouse-up e o clique se perdia. Com o cursor sobre ela, segura.
            if !start_open && self.cursor_over_dock() {
                self.reveal_until = Some(now + Duration::from_millis(START_CLOSE_GRACE_MS));
            }
        }
        let forced_visible =
            self.reveal_until.is_some() || self.hold_from_launcher || self.start_menu_open;

        let mut cursor = POINT::default();
        let has_cursor = unsafe { GetCursorPos(&mut cursor) }.is_ok();
        if has_cursor {
            self.close_preview_left_by_cursor(cursor);
        }
        if self.start_menu_open && has_cursor {
            // Com o Iniciar aberto a Dock pode não receber WM_MOUSEMOVE; a lupa
            // segue a posição do cursor lida a cada tick.
            self.sync_hover_from_cursor(cursor);
        }

        // Em tela cheia (jogo) a Dock fica sempre oculta, mesmo sem auto-hide,
        // e a borda inferior NÃO a revela: passar o mouse no fundo da tela
        // durante o jogo não pode cobrir nada. Só a tecla Windows (runner ou
        // Menu Iniciar) a mostra. Fora de tela cheia vale o hot corner.
        //
        // A Dock sumindo "sozinha" era consequência desta conta: ao abrir a
        // prévia de janelas o cursor está ACIMA do ícone, onde o rect da
        // janela da Dock ainda não chegou (ela cresce no tick seguinte). O tick
        // via `inside_pill = false` e escondia a Dock junto com o painel. Por
        // isso a permanência agora é medida pela faixa dela, não por
        // `mouse_x_target`.
        let mut want_hide_auto = false;
        if (self.config.dock_auto_hide || fullscreen)
            && !forced_visible
            && !self.menu_open
            && self.preview_key.is_none()
            && self.drag_source.is_none()
            && self.widget_drag.is_none()
            && has_cursor
        {
            // Fechada: reabre só encostando na borda inferior. Aberta: mantém só
            // enquanto o cursor estiver sobre a Dock (faixa com folga, que inclui
            // a ampliação e o topo do painel de prévia). Em tela cheia o cursor
            // não decide nada: a Dock fica oculta (ver `auto_hide_after_tick`).
            want_hide_auto = auto_hide_after_tick(
                fullscreen,
                self.hidden_by_autohide,
                self.cursor_leaves_hot_corner(cursor),
                self.cursor_over_dock_band(cursor),
            );
        }

        // Abrir e fechar do hot corner têm ritmos diferentes: a entrada responde
        // na hora, a saída espera o cursor realmente sair da faixa.
        let wanted_timer = if want_hide_auto {
            TIMER_AUTOHIDE_HIDDEN_MS
        } else {
            TIMER_AUTOHIDE_MS
        };
        if wanted_timer != self.visibility_timer_ms {
            self.visibility_timer_ms = wanted_timer;
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_AUTOHIDE_ID, wanted_timer, None);
            }
        }

        // Com o popup aberto, o timer não pode mexer em Z-order nem em posição:
        // qualquer SetWindowPos(HWND_TOPMOST) na Dock a coloca na frente do
        // menu. O estado fica adiado para o primeiro tick depois de fechar.
        if self.menu_open {
            return;
        }

        if fullscreen != self.fullscreen_active || want_hide_auto != self.hidden_by_autohide {
            if fullscreen != self.fullscreen_active {
                shell_log::info(
                    "dock_visibility",
                    format!(
                        "Foreground {} tela cheia; Dock em {}",
                        if fullscreen { "entrou em" } else { "saiu de" },
                        if want_hide_auto {
                            "auto-hide"
                        } else {
                            "overlay"
                        }
                    ),
                );
            }
            let was_hidden = self.hidden_by_autohide;
            self.fullscreen_active = fullscreen;
            self.hidden_by_autohide = want_hide_auto;
            if want_hide_auto {
                // Fechar a Dock não pode deixar hover, prévia ou timer de espera
                // vivos: eram eles que reapareciam "sozinhos" depois.
                self.close_preview();
                self.cancel_preview_timer();
                self.mouse_x_target = None;
                self.hovered_index = None;
                self.hover_target = 0.0;
            } else if was_hidden {
                self.reveal_instant = Instant::now();
                self.revealed_at = Some(self.reveal_instant);
                // Oculta, a Dock não reconcilia (ver `reconcile_tick_deve_reconstruir`):
                // os itens e os widgets da barra precisam estar atuais antes do
                // layout, que `reposition_window` já recalcula logo abaixo.
                self.rebuild_items();
                self.refresh_pending = false;
            }
            self.reposition_window();
            if !self.hidden_by_autohide {
                self.reassert_topmost();
                self.render();
            }
        } else if !self.hidden_by_autohide && forced_visible {
            // Enquanto estiver visível por atalho, compete com a Z-order do jogo.
            self.reassert_topmost();
        }
    }

    /// Cursor fora do hot corner: última linha do monitor **na largura da Dock**
    /// (rect da janela com a folga lateral). Só é consultado com a Dock oculta:
    /// aí a faixa vertical dela NÃO conta — a janela escondida mantém o rect e a
    /// faixa revelava a Dock bem antes de o cursor chegar ao fundo. O resto da
    /// borda inferior não revela: ali a Dock abria no tick de entrada e fechava
    /// no seguinte, porque `cursor_over_dock_band` é limitada à largura dela —
    /// mouse parado no rodapé, Dock piscando sem parar.
    fn cursor_leaves_hot_corner(&self, cursor: POINT) -> bool {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) }.is_err() {
            return true;
        }
        let pad = HOT_CORNER_EXIT_PX;
        !at_hot_corner(
            cursor,
            self.monitor,
            HOT_CORNER_ENTER_PX,
            rect.left - pad,
            rect.right + pad,
        )
    }

    /// Cursor dentro da faixa ocupada pela Dock: da parte VISÍVEL (pílula ou topo
    /// do painel) até a borda inferior, com folga lateral. Não usa o topo do rect
    /// da janela porque a altura do painel fica reservada (transparente) o tempo
    /// todo — o rect sozinho manteria a Dock aberta no meio da tela.
    fn cursor_over_dock_band(&self, cursor: POINT) -> bool {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) }.is_err() {
            return false;
        }
        let visible_top =
            if self.preview_key.is_some() && self.preview_rect.right > self.preview_rect.left {
                self.preview_rect.top
            } else {
                self.pill_rect.top
            };
        let pad = HOT_CORNER_EXIT_PX;
        let top = rect.top + visible_top as i32 - pad;
        cursor.x >= rect.left - pad
            && cursor.x < rect.right + pad
            && cursor.y >= top
            && cursor.y < self.monitor.bottom + pad
    }
}

pub(super) fn run_dock_thread(
    initial_config: BetaFeaturesConfig,
    ready: mpsc::Sender<Result<(), String>>,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let res = run_dock_loop(initial_config, &ready);
    if let Err(err) = res {
        let _ = ready.send(Err(err));
    }
    DOCK_RUNNING.store(false, Ordering::SeqCst);
    DOCK_HWND.store(0, Ordering::SeqCst);
    ITEM_COUNT.store(0, Ordering::SeqCst);
    unsafe {
        CoUninitialize();
    }
}

pub(super) fn run_dock_loop(
    initial_config: BetaFeaturesConfig,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let d2d_factory: ID2D1Factory = unsafe {
        D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
            .map_err(|e| format!("D2D1CreateFactory (Dock) falhou: {e}"))?
    };
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    let dc_target = unsafe {
        d2d_factory
            .CreateDCRenderTarget(&props)
            .map_err(|e| format!("CreateDCRenderTarget (Dock) falhou: {e}"))?
    };
    unsafe {
        dc_target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    }
    let dwrite: IDWriteFactory = unsafe {
        DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
            .map_err(|e| format!("DWriteCreateFactory (Dock) falhou: {e}"))?
    };

    let hinstance =
        unsafe { GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW falhou: {e}"))? };
    let class_name = w!("PulseMacDockLayeredClass");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(dock_wndproc),
        hInstance: hinstance.into(),
        lpszClassName: class_name,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            class_name,
            w!("Pulse Dock"),
            WS_POPUP,
            0,
            0,
            320,
            120,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .map_err(|e| format!("CreateWindowExW (Dock) falhou: {e}"))?
    };

    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
    let (tooltip_format, badge_format, initial_format, preview_format) =
        create_dock_fonts(&dwrite, scale)?;
    let surface = DibSurface::new(320, 120)?;
    let mon = primary_monitor_rect();

    let mut state = Box::new(DockState {
        hwnd,
        config: initial_config,
        scale,
        monitor: mon,
        appbar_space: None,
        dc_target,
        dwrite,
        tooltip_format,
        badge_format,
        initial_format,
        preview_format,
        surface,
        icon_cache: HashMap::new(),
        cached_icon_px: 0,
        items: Vec::new(),
        hovered_index: None,
        preview_key: None,
        preview_pending: None,
        preview_at: None,
        preview_captured: false,
        preview_hover: None,
        preview_rect: D2D_RECT_F::default(),
        preview_rows: Vec::new(),
        reveal_instant: Instant::now(),
        revealed_at: None,
        visibility_timer_ms: TIMER_AUTOHIDE_MS,
        refresh_pending: false,
        last_refresh_at: None,
        mouse_x_target: None,
        mouse_x_smooth: 0.0,
        hover_intensity: 0.0,
        hover_target: 0.0,
        animating: false,
        last_anim_tick: Instant::now(),
        tracking_mouse: false,
        hidden_by_autohide: false,
        fullscreen_active: false,
        menu_open: false,
        reveal_until: None,
        hold_from_launcher: false,
        start_menu_open: false,
        start_probe: (0, false),
        drag_source: None,
        dragging: false,
        drag_slot: None,
        widget_drag: None,
        widget_order_preview: None,
        win_x: 0,
        win_y: 0,
        pill_rect: D2D_RECT_F::default(),
        first_render_logged: false,
        widgets: Vec::new(),
        widget_feed: WidgetFeed::default(),
        widget_fonts: None,
        widget_icons: HashMap::new(),
        media_art: None,
        trash_full_drawn: None,
        launching: HashMap::new(),
    });

    // Renderiza a Dock imediatamente antes de reservar WorkArea (zero bloqueio).
    state.rebuild_items();
    state.render();
    state.sync_appbar();

    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        let _ = SetTimer(Some(hwnd), TIMER_RECONCILE_ID, TIMER_RECONCILE_MS, None);
        let _ = SetTimer(Some(hwnd), TIMER_AUTOHIDE_ID, TIMER_AUTOHIDE_MS, None);
    }

    DOCK_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    DOCK_RUNNING.store(true, Ordering::SeqCst);

    let hooks = install_win_event_hooks();
    let _ = ready.send(Ok(()));

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    for hook in hooks {
        if !hook.is_invalid() {
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
    }

    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_RECONCILE_ID);
        let _ = KillTimer(Some(hwnd), TIMER_AUTOHIDE_ID);
        let _ = KillTimer(Some(hwnd), TIMER_ANIM_ID);
        let _ = KillTimer(Some(hwnd), TIMER_PREVIEW_ID);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let mut boxed = Box::from_raw(state_ptr);
        if let Some(space) = boxed.appbar_space.take() {
            space.close();
        }
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(class_name, Some(hinstance.into()));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dock_item(key: &str, windows: Vec<HWND>) -> DockItem {
        DockItem {
            key: key.to_owned(),
            label: key.to_owned(),
            source: Some(r"C:\Apps\app.exe".to_owned()),
            windows,
            pinned: true,
            is_pulse_files: false,
            split: false,
            pin_source: None,
            active: false,
            rect: D2D_RECT_F::default(),
            hit_left: 0.0,
            hit_right: 0.0,
        }
    }

    fn hwnd(raw: isize) -> HWND {
        HWND(raw as *mut core::ffi::c_void)
    }

    fn keys(items: &[DockItem]) -> Vec<&str> {
        items.iter().map(|it| it.key.as_str()).collect()
    }

    fn row() -> Vec<DockItem> {
        let mut files = dock_item("pulse-files", vec![]);
        files.is_pulse_files = true;
        let mut split_b1 = dock_item("b#1", vec![hwnd(1)]);
        split_b1.split = true;
        let mut split_b2 = dock_item("b#2", vec![hwnd(2)]);
        split_b2.split = true;
        let mut x = dock_item("x", vec![hwnd(3)]);
        x.pinned = false;
        let mut y = dock_item("y", vec![hwnd(4)]);
        y.pinned = false;
        vec![
            files,
            dock_item("a", vec![]),
            split_b1,
            split_b2,
            dock_item("c", vec![]),
            x,
            y,
        ]
    }

    #[test]
    fn blocos_agrupam_janelas_separadas_e_ignoram_arquivos() {
        let units = dock_units(&row(), true);
        let summary: Vec<(&str, usize, usize)> = units
            .iter()
            .map(|u| (u.key.as_str(), u.first, u.last))
            .collect();
        assert_eq!(summary, vec![("a", 1, 1), ("b", 2, 3), ("c", 4, 4)]);
        assert_eq!(dock_units(&row(), false).len(), 2);
    }

    #[test]
    fn arraste_abre_espaco_sem_quebrar_bloco_nem_cruzar_grupo() {
        let mut items = row();
        // `a` passa por cima do bloco `b` (duas janelas) e cai antes de `c`.
        assert!(move_dock_unit(&mut items, "a", true, 1));
        assert_eq!(
            keys(&items),
            vec!["pulse-files", "b#1", "b#2", "a", "c", "x", "y"]
        );
        // Além do fim do grupo: fica no fim dos fixados, nunca entre os abertos.
        assert!(move_dock_unit(&mut items, "a", true, 99));
        assert_eq!(
            keys(&items),
            vec!["pulse-files", "b#1", "b#2", "c", "a", "x", "y"]
        );
        // Aberto só anda entre abertos.
        assert!(move_dock_unit(&mut items, "y", false, 0));
        assert_eq!(
            keys(&items),
            vec!["pulse-files", "b#1", "b#2", "c", "a", "y", "x"]
        );
        // Item de outro grupo ou inexistente não move nada.
        assert!(!move_dock_unit(&mut items, "x", true, 0));
        assert!(!move_dock_unit(&mut items, "nada", true, 0));
        assert_eq!(
            keys(&items),
            vec!["pulse-files", "b#1", "b#2", "c", "a", "y", "x"]
        );
    }

    #[test]
    fn ordem_salva_ancora_no_vizinho_e_preserva_entradas_ocultas() {
        let lower = |s: &str| s.to_lowercase();
        let saved: Vec<String> = ["A", "Oculto", "B", "C"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        // Na tela: B, A, C → A fica logo antes de C; "Oculto" não se mexe.
        let out = place_in_saved_order(saved.clone(), &lower, "a", Some("c"), Some("b")).unwrap();
        assert_eq!(out, vec!["Oculto", "B", "A", "C"]);
        // Último da fila: ancora depois do vizinho da esquerda.
        let out = place_in_saved_order(saved.clone(), &lower, "a", None, Some("c")).unwrap();
        assert_eq!(out, vec!["Oculto", "B", "C", "A"]);
        // Primeiro da fila.
        let out = place_in_saved_order(saved.clone(), &lower, "c", Some("a"), None).unwrap();
        assert_eq!(out, vec!["C", "A", "Oculto", "B"]);
        assert!(place_in_saved_order(saved, &lower, "z", None, None).is_none());
    }

    #[test]
    fn tela_cheia_nunca_revela_a_dock_pelo_cursor() {
        // Fechada e cursor parado no rodapé centralizado (dentro da faixa da
        // Dock): em tela cheia continua oculta; fora dela o hot corner revela.
        assert!(auto_hide_after_tick(true, true, false, true));
        assert!(!auto_hide_after_tick(false, true, false, true));
    }

    #[test]
    fn entrar_em_tela_cheia_esconde_mesmo_com_cursor_na_faixa() {
        // Transição: Dock aberta e cursor dentro da faixa no instante em que o
        // jogo entra em tela cheia — não pode ficar sobre o jogo.
        assert!(auto_hide_after_tick(true, false, false, true));
        assert!(!auto_hide_after_tick(false, false, false, true));
    }

    #[test]
    fn hot_corner_e_faixa_seguem_valendo_fora_de_tela_cheia() {
        // Fechada e o cursor saiu do hot corner → esconde.
        assert!(auto_hide_after_tick(false, true, true, false));
        // Aberta com o cursor na faixa (prévia/ampliação) → permanece.
        assert!(!auto_hide_after_tick(false, false, true, true));
        // Aberta com o cursor fora da faixa → esconde.
        assert!(auto_hide_after_tick(false, false, false, false));
    }

    #[test]
    fn ancora_do_overlay_ignora_painel_fechado() {
        // pílula em 260, hover (lupa + rótulo) em 200, zona do painel em 36.
        assert_eq!(anchor_rel_top(260, 200, 36, false), 200);
        // Painel de janelas aberto: sobe acima das linhas.
        assert_eq!(anchor_rel_top(260, 200, 36, true), 36);
        // Valores ainda não publicados: cai na pílula.
        assert_eq!(anchor_rel_top(260, 0, 0, false), 260);
    }

    #[test]
    fn dock_oculta_so_revela_na_ultima_linha_da_tela() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 3440,
            bottom: 1440,
        };
        let edge = HOT_CORNER_ENTER_PX;
        // Última linha física (y = bottom - 1): revela.
        assert!(at_bottom_edge(POINT { x: 1700, y: 1439 }, mon, edge));
        // Poucos pixels acima, sobre onde a pílula fica: não revela mais.
        assert!(!at_bottom_edge(POINT { x: 1700, y: 1436 }, mon, edge));
        assert!(!at_bottom_edge(POINT { x: 1700, y: 1350 }, mon, edge));
        // Fora da largura do monitor principal: não revela.
        assert!(!at_bottom_edge(POINT { x: 3500, y: 1439 }, mon, edge));
    }

    #[test]
    fn hot_corner_so_revela_na_largura_da_dock() {
        // Dock centralizada de 600 px (1420..2020) com a folga de saída: a faixa
        // que revela é a mesma que segura a Dock aberta. Fora dela o tick de
        // entrada mostrava e o de saída escondia — piscava sem parar.
        let mon = RECT {
            left: 0,
            top: 0,
            right: 3440,
            bottom: 1440,
        };
        let edge = HOT_CORNER_ENTER_PX;
        let pad = HOT_CORNER_EXIT_PX;
        let (left, right) = (1420 - pad, 2020 + pad);
        let hot = |x: i32, y: i32| at_hot_corner(POINT { x, y }, mon, edge, left, right);
        // Última linha dentro da faixa: revela (bordas incluídas/excluídas).
        assert!(hot(1720, 1439));
        assert!(hot(left, 1439));
        assert!(hot(right - 1, 1439));
        // Última linha fora da largura da Dock: não revela.
        assert!(!hot(800, 1439));
        assert!(!hot(left - 1, 1439));
        assert!(!hot(right, 1439));
        // Dentro da largura, mas acima da última linha: não revela.
        assert!(!hot(1720, 1436));
    }

    #[test]
    fn area_reservada_do_painel_nao_conta_como_dentro_da_dock() {
        // Janela de 300x420 com a pílula embaixo, o painel de prévia acima dela e
        // a altura reservada (alpha 0) no topo — chão do laço de WM_MOUSELEAVE.
        let pill = D2D_RECT_F {
            left: 20.0,
            top: 300.0,
            right: 280.0,
            bottom: 348.0,
        };
        let preview = D2D_RECT_F {
            left: 40.0,
            top: 180.0,
            right: 240.0,
            bottom: 294.0,
        };
        // Pílula, painel e o vão entre os dois contam como "dentro".
        assert!(point_in_visible_part(150.0, 320.0, pill, preview));
        assert!(point_in_visible_part(150.0, 200.0, pill, preview));
        assert!(point_in_visible_part(150.0, 296.0, pill, preview));
        // Área reservada acima do painel: transparente, não recebe hit, não conta.
        assert!(!point_in_visible_part(150.0, 60.0, pill, preview));
        // Fora da largura visível (folga lateral) também não conta.
        assert!(!point_in_visible_part(5.0, 320.0, pill, preview));
        // Painel fechado: o rect vazio não conta, a pílula continua contando.
        assert!(!point_in_visible_part(
            150.0,
            200.0,
            pill,
            D2D_RECT_F::default()
        ));
        assert!(point_in_visible_part(
            150.0,
            320.0,
            pill,
            D2D_RECT_F::default()
        ));
    }

    #[test]
    fn vao_entre_painel_e_pilula_nao_reassina_tracking() {
        // Geometria do bloqueio do QA #89 (com ampliação `preview.bottom` fica
        // ACIMA de `pill.top`): a faixa entre painel e pílula é alpha 0 — o
        // painel só é pintado em `preview_rect`. Reassinar o tracking ali
        // devolve WM_MOUSELEAVE na hora, então o leave tem que ser engolido.
        let pill = D2D_RECT_F {
            left: 20.0,
            top: 300.0,
            right: 280.0,
            bottom: 348.0,
        };
        let preview = D2D_RECT_F {
            left: 40.0,
            top: 180.0,
            right: 240.0,
            bottom: 294.0,
        };
        // Vão: dentro da faixa visível, mas em pixel transparente.
        assert!(point_in_visible_part(150.0, 297.0, pill, preview));
        assert!(!point_over_painted_part(150.0, 297.0, pill, preview));
        assert_eq!(leave_action(true, false, true), LeaveAction::SwallowGap);
        // Pílula e painel são pintados: leave sintético pode reassinar.
        assert!(point_over_painted_part(150.0, 320.0, pill, preview));
        assert!(point_over_painted_part(150.0, 200.0, pill, preview));
        assert_eq!(leave_action(true, true, true), LeaveAction::Rearm);
        // Área reservada / folga lateral: leave de verdade.
        assert_eq!(leave_action(true, false, false), LeaveAction::Close);
        // Sem prévia aberta não há o que reassinar.
        assert_eq!(leave_action(false, true, true), LeaveAction::Close);
    }

    #[test]
    fn split_expands_only_multi_window_apps() {
        let foreground = hwnd(2);
        let first = hwnd(1);
        let other = hwnd(9);
        let items = vec![
            dock_item("discord", vec![first, foreground]),
            dock_item("terminal", vec![other]),
        ];
        let out = expand_split_windows(items, foreground);

        assert_eq!(out.len(), 3);
        assert!(out[0].split && out[1].split && !out[2].split);
        assert_eq!(out[0].windows, vec![first]);
        assert_eq!(out[1].windows, vec![foreground]);
        assert!(!out[0].active && out[1].active);
        assert_ne!(out[0].key, out[1].key);
        assert!(out[0].pinned && out[1].pinned);
    }
}
