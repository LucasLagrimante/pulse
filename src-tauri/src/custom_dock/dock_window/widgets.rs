//! Widgets da Dock (Windows) e o pulo do ícone enquanto um app abre.
//!
//! Os widgets ficam à direita dos apps, depois de uma divisória, na ordem do
//! usuário (arrasto; de fábrica: tocador de mídia, CPU/RAM, cotas de IA,
//! GitHub, relógio, Downloads e Lixeira). Não ampliam com a lupa (são superfícies de leitura) e
//! nunca inventam valor: sem leitura, mostram `—`; sem player, o tocador some.

use super::*;
use crate::custom_dock::shell_media::ShellMediaSummary;
use crate::custom_dock::shell_widgets::DockQuotas;
use crate::custom_dock::telemetry_feed;
use crate::github_activity::GithubDockSummary;
use chrono::{Datelike, Local, Timelike};
use std::sync::atomic::{AtomicI64, AtomicU64};
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
    MF_GRAYED,
};

/// Período de um pulo completo (sobe e desce).
pub(super) const LAUNCH_BOUNCE_PERIOD_S: f32 = 0.62;
/// Depois disso o pulo para mesmo sem janela (app lento, ou que abre sem janela).
pub(super) const LAUNCH_BOUNCE_TIMEOUT: Duration = Duration::from_secs(10);
/// Altura do pulo em fração do ícone base.
pub(super) const LAUNCH_BOUNCE_AMPLITUDE: f32 = 0.38;
/// Quanto o ícone arrastado sobe acima da fileira (px lógicos, como no Linux).
pub(super) const DRAG_LIFT: f32 = 6.0;
/// A Lixeira é consultada fora da thread da Dock, no máximo a cada 4 s.
const TRASH_POLL_INTERVAL: Duration = Duration::from_secs(4);

pub(super) const MENU_WIDGET_OPEN: u32 = 1201;
pub(super) const MENU_WIDGET_HIDE: u32 = 1202;
pub(super) const MENU_MEDIA_PLAY_PAUSE: u32 = 1203;
pub(super) const MENU_MEDIA_NEXT: u32 = 1204;
pub(super) const MENU_MEDIA_PREVIOUS: u32 = 1205;
pub(super) const MENU_TRASH_EMPTY: u32 = 1206;
pub(super) const MENU_CLOCK_SETTINGS: u32 = 1207;
pub(super) const MENU_QUOTAS_MODULE: u32 = 1208;
pub(super) const MENU_GITHUB_WEB: u32 = 1209;
/// Último comando de widget: o menu da Dock encaminha até aqui.
pub(super) const MENU_WIDGET_LAST: u32 = MENU_GITHUB_WEB;

const SHELL_DOWNLOADS: &str = "shell:Downloads";
const SHELL_RECYCLE_BIN: &str = "shell:RecycleBinFolder";
/// Nome de parsing da Lixeira: o shell devolve o ícone cheio ou vazio.
const RECYCLE_BIN_CLSID: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

// Glifos de Segoe Fluent Icons / Segoe MDL2 Assets (mesmos códigos nas duas).
const GLYPH_PLAY: char = '\u{E768}';
const GLYPH_PAUSE: char = '\u{E769}';
const GLYPH_AUDIO: char = '\u{E8D6}';
const GLYPH_DOWNLOAD: char = '\u{E896}';
const GLYPH_DELETE: char = '\u{E74D}';

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum WidgetKind {
    Media,
    System,
    Quotas,
    Github,
    Clock,
    Downloads,
    Trash,
}

impl WidgetKind {
    pub(super) fn from_id(id: &str) -> Option<Self> {
        match id {
            "media" => Some(Self::Media),
            "system" => Some(Self::System),
            "quotas" => Some(Self::Quotas),
            "github" => Some(Self::Github),
            "clock" => Some(Self::Clock),
            "downloads" => Some(Self::Downloads),
            "trash" => Some(Self::Trash),
            _ => None,
        }
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Media => "media",
            Self::System => "system",
            Self::Quotas => "quotas",
            Self::Github => "github",
            Self::Clock => "clock",
            Self::Downloads => "downloads",
            Self::Trash => "trash",
        }
    }

    /// Largura do widget em múltiplos do ícone base.
    pub(super) fn width_factor(self) -> f32 {
        match self {
            Self::Media | Self::Downloads | Self::Trash => 1.0,
            Self::System | Self::Github => 1.45,
            Self::Quotas => 2.35,
            Self::Clock => 1.55,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct WidgetSlot {
    pub(super) kind: WidgetKind,
    pub(super) rect: D2D_RECT_F,
}

/// Leituras que alimentam os widgets (copiadas do feed de telemetria).
#[derive(Clone, Debug, Default)]
pub(super) struct WidgetFeed {
    pub(super) cpu: Option<f64>,
    pub(super) ram: Option<f64>,
    pub(super) media: Option<ShellMediaSummary>,
    pub(super) quotas: DockQuotas,
    pub(super) github: GithubDockSummary,
}

/// Formatos de texto e de glifo dos widgets, recriados quando o DPI muda.
pub(super) struct WidgetFonts {
    pub(super) time: IDWriteTextFormat,
    pub(super) small: IDWriteTextFormat,
    pub(super) small_leading: IDWriteTextFormat,
    pub(super) small_trailing: IDWriteTextFormat,
    pub(super) glyph: IDWriteTextFormat,
    pub(super) glyph_small: IDWriteTextFormat,
}

/// Pulo de um ícone: começa no clique e termina quando a janela aparece.
#[derive(Clone, Copy, Debug)]
pub(super) struct LaunchBounce {
    pub(super) started: Instant,
    /// Janelas do item no clique: o pulo para quando aparece uma a mais.
    pub(super) windows_at_start: usize,
}

/// Deslocamento vertical (para cima) do pulo após `elapsed_s` segundos.
/// Cada ciclo sobe rápido e desce como se caísse (|sen|), com um leve amortecimento.
pub(super) fn launch_bounce_offset(elapsed_s: f32, amplitude: f32) -> f32 {
    if !elapsed_s.is_finite() || elapsed_s <= 0.0 || amplitude <= 0.0 {
        return 0.0;
    }
    let phase = elapsed_s / LAUNCH_BOUNCE_PERIOD_S;
    let damping = 1.0 / (1.0 + 0.12 * phase.floor());
    (std::f32::consts::PI * phase).sin().abs() * amplitude * damping.max(0.55)
}

/// Nova ordem salva depois de soltar `dragged` na posição `slot` entre os outros
/// widgets visíveis. Os ocultos (tocador sem player) não saem do lugar.
pub(super) fn reorder_widgets(
    order: &[String],
    dragged: &str,
    visible_others: &[&str],
    slot: usize,
) -> Vec<String> {
    let mut next: Vec<String> = order.iter().filter(|w| *w != dragged).cloned().collect();
    let index_of = |id: &str| next.iter().position(|w| w == id);
    let at = match visible_others.get(slot) {
        Some(before) => index_of(before),
        None => visible_others
            .last()
            .and_then(|id| index_of(id))
            .map(|i| i + 1),
    };
    match at {
        Some(at) => next.insert(at, dragged.to_owned()),
        // Sem vizinho visível não há para onde mover.
        None => return order.to_vec(),
    }
    next
}

/// Widgets visíveis na ordem salva: o tocador só aparece com um player ativo.
pub(super) fn visible_widgets(enabled: &[String], has_media: bool) -> Vec<WidgetKind> {
    enabled
        .iter()
        .filter_map(|id| WidgetKind::from_id(id))
        .filter(|kind| *kind != WidgetKind::Media || has_media)
        .collect()
}

/// Largura total da faixa de widgets (sem a divisória).
pub(super) fn widgets_total_width(kinds: &[WidgetKind], base_icon: f32, gap: f32) -> f32 {
    if kinds.is_empty() {
        return 0.0;
    }
    kinds
        .iter()
        .map(|k| k.width_factor() * base_icon)
        .sum::<f32>()
        + gap * (kinds.len() - 1) as f32
}

/// `HH:MM` e `seg, 15 dez` (pt-BR, sem depender do locale do sistema).
pub(super) fn format_dock_clock(
    hour: u32,
    minute: u32,
    weekday: chrono::Weekday,
    day: u32,
    month: u32,
) -> (String, String) {
    let wd = match weekday {
        chrono::Weekday::Sun => "dom",
        chrono::Weekday::Mon => "seg",
        chrono::Weekday::Tue => "ter",
        chrono::Weekday::Wed => "qua",
        chrono::Weekday::Thu => "qui",
        chrono::Weekday::Fri => "sex",
        chrono::Weekday::Sat => "sáb",
    };
    let mon = match month {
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
    (
        format!("{hour:02}:{minute:02}"),
        format!("{wd}, {day} {mon}"),
    )
}

/// Percentual para exibição; `None`/NaN viram `—` (nunca `0%` fictício).
pub(super) fn percent_label(value: Option<f64>) -> String {
    match value {
        Some(v) if v.is_finite() => format!("{}%", v.clamp(0.0, 100.0).round() as u32),
        _ => "—".to_owned(),
    }
}

// ---------------------------------------------------------------------------
// Lixeira: consulta em segundo plano
// ---------------------------------------------------------------------------

/// Itens na Lixeira; `-1` = ainda sem leitura ou leitura falhou.
static TRASH_ITEMS: AtomicI64 = AtomicI64::new(-1);
static TRASH_BYTES: AtomicU64 = AtomicU64::new(0);
static TRASH_BUSY: AtomicBool = AtomicBool::new(false);
static TRASH_CHECKED: Mutex<Option<Instant>> = Mutex::new(None);

/// Dispara a consulta da Lixeira numa thread se a última estiver velha.
/// `SHQueryRecycleBinW` percorre as unidades e não pode travar a Dock.
pub(super) fn poll_trash(force: bool) {
    let stale = TRASH_CHECKED
        .lock()
        .map(|g| force || g.is_none_or(|at| at.elapsed() >= TRASH_POLL_INTERVAL))
        .unwrap_or(true);
    if !stale || TRASH_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Ok(mut g) = TRASH_CHECKED.lock() {
        *g = Some(Instant::now());
    }
    let spawned = thread::Builder::new()
        .name("pulse-dock-trash".to_owned())
        .spawn(|| {
            match crate::cleanup_os::query_recycle_bin() {
                Ok((bytes, items)) => {
                    TRASH_BYTES.store(bytes, Ordering::SeqCst);
                    TRASH_ITEMS.store(i64::try_from(items).unwrap_or(i64::MAX), Ordering::SeqCst);
                }
                Err(err) => {
                    TRASH_ITEMS.store(-1, Ordering::SeqCst);
                    crate::debug::record("dock_trash_query", 0, Err(&err));
                }
            }
            TRASH_BUSY.store(false, Ordering::SeqCst);
        });
    if spawned.is_err() {
        TRASH_BUSY.store(false, Ordering::SeqCst);
    }
}

/// `(itens, bytes)` da última leitura válida.
pub(super) fn trash_state() -> Option<(u64, u64)> {
    let items = TRASH_ITEMS.load(Ordering::SeqCst);
    (items >= 0).then(|| (items as u64, TRASH_BYTES.load(Ordering::SeqCst)))
}

fn format_bytes_pt(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit]).replace('.', ",")
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn wide_z(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(super) fn create_widget_fonts(
    dwrite: &IDWriteFactory,
    scale: f32,
) -> Result<WidgetFonts, String> {
    let mut fonts: Option<IDWriteFontCollection> = None;
    let _ = unsafe { dwrite.GetSystemFontCollection(&mut fonts, false) };
    let has_font = |name: PCWSTR| {
        let mut idx = 0u32;
        let mut exists = windows::core::BOOL(0);
        fonts.as_ref().is_some_and(|f| {
            unsafe { f.FindFamilyName(name, &mut idx, &mut exists) }.is_ok() && exists.as_bool()
        })
    };
    let text_family = if has_font(w!("Segoe UI Variable Text")) {
        w!("Segoe UI Variable Text")
    } else {
        w!("Segoe UI")
    };
    let glyph_family = if has_font(w!("Segoe Fluent Icons")) {
        w!("Segoe Fluent Icons")
    } else {
        w!("Segoe MDL2 Assets")
    };
    let make = |family: PCWSTR,
                weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
                size: f32,
                align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT|
     -> Result<IDWriteTextFormat, String> {
        unsafe {
            let fmt = dwrite
                .CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * scale,
                    w!("pt-BR"),
                )
                .map_err(|e| format!("CreateTextFormat (widgets da Dock) falhou: {e}"))?;
            let _ = fmt.SetTextAlignment(align);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            Ok(fmt)
        }
    };
    Ok(WidgetFonts {
        time: make(
            text_family,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            16.0,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?,
        small: make(
            text_family,
            DWRITE_FONT_WEIGHT_NORMAL,
            9.5,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?,
        small_leading: make(
            text_family,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            9.5,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?,
        small_trailing: make(
            text_family,
            DWRITE_FONT_WEIGHT_NORMAL,
            9.5,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
        )?,
        glyph: make(
            glyph_family,
            DWRITE_FONT_WEIGHT_NORMAL,
            20.0,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?,
        glyph_small: make(
            glyph_family,
            DWRITE_FONT_WEIGHT_NORMAL,
            9.0,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?,
    })
}

/// Cores do tema usadas pelos widgets (mesma paleta da pílula).
pub(super) struct WidgetPalette {
    pub(super) tile: D2D1_COLOR_F,
    pub(super) text: D2D1_COLOR_F,
    pub(super) muted: D2D1_COLOR_F,
    pub(super) track: D2D1_COLOR_F,
    pub(super) accent: D2D1_COLOR_F,
    pub(super) badge_bg: D2D1_COLOR_F,
    pub(super) danger: D2D1_COLOR_F,
}

impl WidgetPalette {
    pub(super) fn for_theme(dark: bool) -> Self {
        if dark {
            Self {
                tile: rgba(0.20, 0.24, 0.30, 0.92),
                text: rgba(0.94, 0.96, 0.99, 1.0),
                muted: rgba(0.74, 0.79, 0.86, 0.92),
                track: rgba(1.0, 1.0, 1.0, 0.14),
                accent: rgba(0.94, 0.56, 0.07, 1.0),
                badge_bg: rgba(0.08, 0.10, 0.13, 0.88),
                danger: rgba(0.96, 0.36, 0.34, 1.0),
            }
        } else {
            Self {
                tile: rgba(0.84, 0.88, 0.93, 0.92),
                text: rgba(0.11, 0.16, 0.22, 1.0),
                muted: rgba(0.30, 0.37, 0.46, 0.92),
                track: rgba(0.15, 0.22, 0.30, 0.14),
                accent: rgba(0.94, 0.56, 0.07, 1.0),
                badge_bg: rgba(1.0, 1.0, 1.0, 0.92),
                danger: rgba(0.80, 0.18, 0.18, 1.0),
            }
        }
    }
}

/// Barra de uma linha de medidor.
pub(super) enum MeterBar {
    /// Linha só de texto.
    None,
    /// Trilho com o percentual; sem leitura ele fica vazio, nunca em 0% fingido.
    Track(Option<f64>),
}

pub(super) struct MeterRow {
    label: String,
    value: String,
    bar: MeterBar,
    alert: bool,
}

struct MeterBrushes<'a> {
    label: &'a ID2D1SolidColorBrush,
    value: &'a ID2D1SolidColorBrush,
    track: &'a ID2D1SolidColorBrush,
    fill: &'a ID2D1SolidColorBrush,
    alert: &'a ID2D1SolidColorBrush,
}

/// Contagem para exibição; sem leitura vira `—`.
pub(super) fn count_label(value: Option<u64>) -> String {
    match value {
        Some(n) if n > 99 => "99+".to_owned(),
        Some(n) => n.to_string(),
        None => "—".to_owned(),
    }
}

/// Pinta até duas linhas de medidor na placa `r`; uma linha só fica centrada.
unsafe fn draw_meter_rows(
    rt: &ID2D1DCRenderTarget,
    fonts: &WidgetFonts,
    r: &D2D_RECT_F,
    s: f32,
    rows: &[MeterRow],
    brushes: &MeterBrushes,
) {
    let pad = 7.0 * s;
    let left = r.left + pad;
    let right = r.right - pad;
    let row_h = (r.bottom - r.top - pad * 2.0) / 2.0;
    let first_top = r.top + pad + (2.0 - rows.len().min(2) as f32) * row_h * 0.5;
    for (index, row) in rows.iter().take(2).enumerate() {
        let top = first_top + index as f32 * row_h;
        let text_bottom = match row.bar {
            MeterBar::None => top + row_h,
            MeterBar::Track(_) => top + row_h - 5.0 * s,
        };
        let value_rect = D2D_RECT_F {
            left,
            top,
            right,
            bottom: text_bottom,
        };
        // O nome é cortado antes do valor: os dois nunca se sobrepõem.
        let value_w = row.value.chars().count() as f32 * 6.0 * s + 3.0 * s;
        let label_rect = D2D_RECT_F {
            right: (right - value_w).max(left),
            ..value_rect
        };
        rt.DrawText(
            &wide(&row.label),
            &fonts.small_leading,
            &label_rect,
            brushes.label,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        rt.DrawText(
            &wide(&row.value),
            &fonts.small_trailing,
            &value_rect,
            brushes.value,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        let MeterBar::Track(percent) = row.bar else {
            continue;
        };
        let bar_h = 3.0 * s;
        let bar_top = top + row_h - 4.5 * s;
        let bar = D2D_RECT_F {
            left,
            top: bar_top,
            right,
            bottom: bar_top + bar_h,
        };
        let rounded = |rect| D2D1_ROUNDED_RECT {
            rect,
            radiusX: bar_h * 0.5,
            radiusY: bar_h * 0.5,
        };
        rt.FillRoundedRectangle(&rounded(bar), brushes.track);
        let frac = percent
            .filter(|v| v.is_finite())
            .map_or(0.0, |v| (v / 100.0).clamp(0.0, 1.0) as f32);
        if frac > 0.0 {
            rt.FillRoundedRectangle(
                &rounded(D2D_RECT_F {
                    right: left + ((right - left) * frac).max(bar_h),
                    ..bar
                }),
                if row.alert {
                    brushes.alert
                } else {
                    brushes.fill
                },
            );
        }
    }
}

impl DockState {
    /// Copia as leituras do feed e agenda a consulta da Lixeira.
    pub(super) fn refresh_widget_feed(&mut self) {
        let wants = |id: &str| self.config.dock_widgets.iter().any(|w| w == id);
        if ["system", "media", "quotas", "github"]
            .into_iter()
            .any(wants)
        {
            let snap = telemetry_feed::latest_snapshot();
            self.widget_feed = WidgetFeed {
                cpu: snap.cpu_percent,
                ram: snap.ram_percent,
                media: snap.dock_media,
                quotas: snap.dock_quotas,
                github: snap.dock_github,
            };
        } else {
            self.widget_feed = WidgetFeed::default();
        }
        if wants("trash") {
            poll_trash(false);
            let full = trash_state().map(|(items, _)| items > 0);
            if full != self.trash_full_drawn {
                // O ícone do shell muda com o estado: recarrega na próxima pintura.
                self.widget_icons.remove("trash");
                self.trash_full_drawn = full;
            }
        }
    }

    pub(super) fn visible_widget_kinds(&self) -> Vec<WidgetKind> {
        let order = self
            .widget_order_preview
            .as_ref()
            .unwrap_or(&self.config.dock_widgets);
        visible_widgets(order, self.widget_feed.media.is_some())
    }

    /// Prévia ao vivo do arrasto: conta os outros widgets com o centro à esquerda
    /// do cursor, como no arrasto dos ícones.
    pub(super) fn update_widget_drag_preview(&mut self, x: f32) {
        let Some((kind, _)) = self.widget_drag else {
            return;
        };
        let others: Vec<&WidgetSlot> = self.widgets.iter().filter(|w| w.kind != kind).collect();
        let slot = others
            .iter()
            .filter(|w| (w.rect.left + w.rect.right) * 0.5 < x)
            .count();
        let ids: Vec<&str> = others.iter().map(|w| w.kind.id()).collect();
        let current = self
            .widget_order_preview
            .as_ref()
            .unwrap_or(&self.config.dock_widgets);
        let next = reorder_widgets(current, kind.id(), &ids, slot);
        self.widget_order_preview = Some(next);
    }

    /// Grava a ordem que a prévia deixou na tela.
    pub(super) fn commit_widget_reorder(&mut self) {
        let Some(order) = self.widget_order_preview.take() else {
            return;
        };
        if order == self.config.dock_widgets {
            return;
        }
        match crate::beta_features::save_dock_widgets(order) {
            Ok(config) => self.config = config,
            Err(err) => shell_log::error("dock_widgets", "Ordem dos widgets da Dock", err),
        }
    }

    pub(super) fn widget_at(&self, x: f32, y: f32) -> Option<WidgetKind> {
        let m = DockMetrics::from_config(&self.config, self.scale);
        self.widgets.iter().find_map(|slot| {
            (x >= slot.rect.left - m.gap * 0.5
                && x < slot.rect.right + m.gap * 0.5
                && y >= slot.rect.top
                && y <= self.pill_rect.bottom)
                .then_some(slot.kind)
        })
    }

    /// Começa o pulo do item (clique em app fechado ou "Nova janela").
    pub(super) fn begin_launch_bounce(&mut self, key: &str, windows_now: usize) {
        self.launching.insert(
            key.to_owned(),
            LaunchBounce {
                started: Instant::now(),
                windows_at_start: windows_now,
            },
        );
        self.start_animation();
    }

    pub(super) fn is_launching(&self, key: &str) -> bool {
        self.launching.contains_key(key)
    }

    /// Encerra pulos cujo app já abriu janela, sumiu da Dock ou estourou o tempo.
    pub(super) fn settle_launch_bounces(&mut self) {
        if self.launching.is_empty() {
            return;
        }
        let items = &self.items;
        self.launching.retain(|key, bounce| {
            if bounce.started.elapsed() >= LAUNCH_BOUNCE_TIMEOUT {
                return false;
            }
            // Apps "separados" ganham chave `chave#hwnd`: a janela nova conta pelo prefixo.
            let windows_now: usize = items
                .iter()
                .filter(|it| it.key == *key || it.key.split('#').next() == Some(key.as_str()))
                .map(|it| it.windows.len())
                .sum();
            let still_listed = items
                .iter()
                .any(|it| it.key == *key || it.key.split('#').next() == Some(key.as_str()));
            still_listed && windows_now <= bounce.windows_at_start
        });
    }

    fn widget_bitmap(&mut self, id: &'static str, parsing_name: &str) -> Option<ID2D1Bitmap> {
        if let Some(cached) = self.widget_icons.get(id) {
            return cached.clone();
        }
        let m = DockMetrics::from_config(&self.config, self.scale);
        let px = (m.base_icon.ceil() as u32).clamp(48, 128);
        let bmp = load_shell_item_icon(parsing_name, px)
            .and_then(|img| d2d_bitmap_from_icon(&self.dc_target, &img));
        self.widget_icons.insert(id, bmp.clone());
        bmp
    }

    fn media_art_bitmap(&mut self) -> Option<ID2D1Bitmap> {
        let media = self.widget_feed.media.as_ref()?;
        let url = media.art_data_url.as_deref()?;
        // Chave barata: tamanho + início + fim do data URL identificam a capa.
        let key = format!(
            "{}:{}:{}",
            url.len(),
            &url[..url.len().min(48)],
            &url[url.len().saturating_sub(48)..]
        );
        if let Some((cached_key, bmp)) = &self.media_art {
            if *cached_key == key {
                return bmp.clone();
            }
        }
        let m = DockMetrics::from_config(&self.config, self.scale);
        let px = (m.base_icon.ceil() as u32).clamp(32, 160);
        let bmp = decode_art_data_url(url, px)
            .and_then(|img| d2d_bitmap_from_icon(&self.dc_target, &img));
        self.media_art = Some((key, bmp.clone()));
        bmp
    }

    fn ensure_widget_fonts(&mut self) -> bool {
        if self.widget_fonts.is_none() {
            match create_widget_fonts(&self.dwrite, self.scale) {
                Ok(fonts) => self.widget_fonts = Some(fonts),
                Err(err) => {
                    shell_log::error("dock_widgets", "Fontes dos widgets da Dock", err);
                    return false;
                }
            }
        }
        true
    }

    /// Pinta a faixa de widgets. Chamado dentro do `BeginDraw` da Dock.
    pub(super) unsafe fn draw_widgets(&mut self, dark: bool, div_brush: &ID2D1SolidColorBrush) {
        if self.widgets.is_empty() || !self.ensure_widget_fonts() {
            return;
        }
        let s = self.scale;
        let m = DockMetrics::from_config(&self.config, s);
        let pal = WidgetPalette::for_theme(dark);
        let pill = self.pill_rect;
        let rt = self.dc_target.clone();
        let (Ok(tile), Ok(text), Ok(muted), Ok(track), Ok(accent), Ok(badge_bg), Ok(danger)) = (
            rt.CreateSolidColorBrush(&pal.tile, None),
            rt.CreateSolidColorBrush(&pal.text, None),
            rt.CreateSolidColorBrush(&pal.muted, None),
            rt.CreateSolidColorBrush(&pal.track, None),
            rt.CreateSolidColorBrush(&pal.accent, None),
            rt.CreateSolidColorBrush(&pal.badge_bg, None),
            rt.CreateSolidColorBrush(&pal.danger, None),
        ) else {
            return;
        };
        let brushes = MeterBrushes {
            label: &muted,
            value: &text,
            track: &track,
            fill: &accent,
            alert: &danger,
        };

        // Divisória entre apps e widgets (só quando há apps à esquerda).
        if !self.items.is_empty() {
            if let Some(first) = self.widgets.first() {
                let sep_x = first.rect.left - m.sep_width * 0.5 - m.gap * 0.45;
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: sep_x - 0.5,
                        top: pill.top + m.pad_top * 1.1,
                        right: sep_x + 0.5,
                        bottom: pill.bottom - m.pad_bottom * 0.9,
                    },
                    div_brush,
                );
            }
        }

        let slots = self.widgets.clone();
        let radius = 10.0 * s;
        for slot in slots {
            let r = slot.rect;
            let rr = D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: radius,
                radiusY: radius,
            };
            match slot.kind {
                WidgetKind::Media => {
                    let is_playing = self
                        .widget_feed
                        .media
                        .as_ref()
                        .is_some_and(|m| m.is_playing);
                    if let Some(bmp) = self.media_art_bitmap() {
                        // Capa com cantos arredondados: pinta o fundo e a capa por cima.
                        rt.FillRoundedRectangle(&rr, &tile);
                        rt.DrawBitmap(
                            &bmp,
                            Some(&r),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    } else {
                        rt.FillRoundedRectangle(&rr, &tile);
                        if let Some(fonts) = &self.widget_fonts {
                            rt.DrawText(
                                &wide(&GLYPH_AUDIO.to_string()),
                                &fonts.glyph,
                                &r,
                                &text,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                    // Selo de estado no canto: ▶ pausado / ❚❚ tocando.
                    let badge = 17.0 * s;
                    let badge_rect = D2D_RECT_F {
                        left: r.right - badge + 3.0 * s,
                        top: r.bottom - badge + 3.0 * s,
                        right: r.right + 3.0 * s,
                        bottom: r.bottom + 3.0 * s,
                    };
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: badge_rect,
                            radiusX: badge * 0.5,
                            radiusY: badge * 0.5,
                        },
                        &badge_bg,
                    );
                    if let Some(fonts) = &self.widget_fonts {
                        let glyph = if is_playing { GLYPH_PAUSE } else { GLYPH_PLAY };
                        rt.DrawText(
                            &wide(&glyph.to_string()),
                            &fonts.glyph_small,
                            &badge_rect,
                            if is_playing { &accent } else { &text },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                WidgetKind::System => {
                    rt.FillRoundedRectangle(&rr, &tile);
                    let Some(fonts) = &self.widget_fonts else {
                        continue;
                    };
                    let rows = [("CPU", self.widget_feed.cpu), ("RAM", self.widget_feed.ram)].map(
                        |(label, value)| MeterRow {
                            label: label.to_owned(),
                            value: percent_label(value),
                            bar: MeterBar::Track(value),
                            alert: false,
                        },
                    );
                    draw_meter_rows(&rt, fonts, &r, s, &rows, &brushes);
                }
                WidgetKind::Quotas => {
                    rt.FillRoundedRectangle(&rr, &tile);
                    let Some(fonts) = &self.widget_fonts else {
                        continue;
                    };
                    let mut rows: Vec<MeterRow> = self
                        .widget_feed
                        .quotas
                        .rows
                        .iter()
                        .map(|quota| MeterRow {
                            label: quota.gauge.name.clone(),
                            value: quota.gauge.value.clone(),
                            bar: MeterBar::Track(quota.gauge.remaining_percent),
                            alert: quota.severity > 0,
                        })
                        .collect();
                    if rows.is_empty() {
                        rows.push(MeterRow {
                            label: "Cotas IA".to_owned(),
                            value: "—".to_owned(),
                            bar: MeterBar::Track(None),
                            alert: false,
                        });
                    }
                    draw_meter_rows(&rt, fonts, &r, s, &rows, &brushes);
                }
                WidgetKind::Github => {
                    rt.FillRoundedRectangle(&rr, &tile);
                    let Some(fonts) = &self.widget_fonts else {
                        continue;
                    };
                    let github = &self.widget_feed.github;
                    let rows = [
                        ("PRs", github.open_prs),
                        ("Revisar", github.review_requests),
                    ]
                    .map(|(label, value)| MeterRow {
                        label: label.to_owned(),
                        value: count_label(value),
                        bar: MeterBar::None,
                        alert: false,
                    });
                    draw_meter_rows(&rt, fonts, &r, s, &rows, &brushes);
                    // Selo no canto: laranja = revisão esperando, vermelho = PR travada ou CI.
                    if github.severity > 0 {
                        let dot = 8.0 * s;
                        let rect = D2D_RECT_F {
                            left: r.right - dot + 2.0 * s,
                            top: r.top - 2.0 * s,
                            right: r.right + 2.0 * s,
                            bottom: r.top + dot - 2.0 * s,
                        };
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect,
                                radiusX: dot * 0.5,
                                radiusY: dot * 0.5,
                            },
                            if github.severity > 1 {
                                &danger
                            } else {
                                &accent
                            },
                        );
                    }
                }
                WidgetKind::Clock => {
                    rt.FillRoundedRectangle(&rr, &tile);
                    let Some(fonts) = &self.widget_fonts else {
                        continue;
                    };
                    let now = Local::now();
                    let (time, date) = format_dock_clock(
                        now.hour(),
                        now.minute(),
                        now.weekday(),
                        now.day(),
                        now.month(),
                    );
                    let mid = r.top + (r.bottom - r.top) * 0.58;
                    rt.DrawText(
                        &wide(&time),
                        &fonts.time,
                        &D2D_RECT_F {
                            bottom: mid,
                            top: r.top + 2.0 * s,
                            ..r
                        },
                        &text,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    rt.DrawText(
                        &wide(&date),
                        &fonts.small,
                        &D2D_RECT_F {
                            top: mid - 1.0 * s,
                            bottom: r.bottom - 4.0 * s,
                            ..r
                        },
                        &muted,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                WidgetKind::Downloads | WidgetKind::Trash => {
                    let (id, parsing, glyph) = if slot.kind == WidgetKind::Downloads {
                        ("downloads", SHELL_DOWNLOADS, GLYPH_DOWNLOAD)
                    } else {
                        ("trash", RECYCLE_BIN_CLSID, GLYPH_DELETE)
                    };
                    if let Some(bmp) = self.widget_bitmap(id, parsing) {
                        rt.DrawBitmap(
                            &bmp,
                            Some(&r),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    } else {
                        rt.FillRoundedRectangle(&rr, &tile);
                        if let Some(fonts) = &self.widget_fonts {
                            rt.DrawText(
                                &wide(&glyph.to_string()),
                                &fonts.glyph,
                                &r,
                                &text,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }
            }
        }
    }

    /// Texto da dica do widget sob o cursor.
    pub(super) fn widget_tooltip(&self, kind: WidgetKind) -> String {
        match kind {
            WidgetKind::Media => match &self.widget_feed.media {
                Some(m) => {
                    let state = if m.is_playing { "" } else { " (pausado)" };
                    match m.artist.as_deref().filter(|a| !a.trim().is_empty()) {
                        Some(artist) => format!("{} — {}{state}", m.compact_label(32), artist),
                        None => format!("{}{state}", m.compact_label(40)),
                    }
                }
                None => "Tocador de mídia".to_owned(),
            },
            WidgetKind::System => format!(
                "CPU {} · RAM {}",
                percent_label(self.widget_feed.cpu),
                percent_label(self.widget_feed.ram)
            ),
            WidgetKind::Quotas => match self.widget_feed.quotas.tooltip.as_str() {
                "" => "Cotas de IA".to_owned(),
                tip => tip.to_owned(),
            },
            WidgetKind::Github => match self.widget_feed.github.tooltip.as_str() {
                "" => "GitHub".to_owned(),
                tip => tip.to_owned(),
            },
            WidgetKind::Clock => {
                let now = Local::now();
                format_dock_clock(
                    now.hour(),
                    now.minute(),
                    now.weekday(),
                    now.day(),
                    now.month(),
                )
                .1
            }
            WidgetKind::Downloads => "Downloads".to_owned(),
            WidgetKind::Trash => match trash_state() {
                Some((0, _)) => "Lixeira vazia".to_owned(),
                Some((1, bytes)) => format!("Lixeira · 1 item ({})", format_bytes_pt(bytes)),
                Some((items, bytes)) => {
                    format!("Lixeira · {items} itens ({})", format_bytes_pt(bytes))
                }
                None => "Lixeira".to_owned(),
            },
        }
    }

    /// Centro X e topo Y (tela) do widget: âncora do popup que abre acima da Dock.
    fn widget_screen_anchor(&self, kind: WidgetKind) -> Option<(i32, i32)> {
        let slot = self.widgets.iter().find(|w| w.kind == kind)?;
        let cx = self.win_x + ((slot.rect.left + slot.rect.right) * 0.5).round() as i32;
        let top = self.win_y + self.pill_rect.top.round() as i32;
        Some((cx, top))
    }

    fn toggle_popup_above(&self, mode: &'static str, kind: WidgetKind) {
        if let Some((cx, top)) = self.widget_screen_anchor(kind) {
            crate::custom_dock::toggle_shell_popup_above(mode, cx, top, self.monitor, self.scale);
        }
    }

    /// Clique esquerdo num widget. Devolve `true` se o clique era de um widget.
    pub(super) fn handle_widget_click(&mut self, x: f32, y: f32) -> bool {
        let Some(kind) = self.widget_at(x, y) else {
            return false;
        };
        match kind {
            WidgetKind::Media => self.toggle_popup_above("media", kind),
            WidgetKind::System => crate::custom_dock::open_main_module("Desempenho"),
            WidgetKind::Quotas => self.toggle_popup_above("quotas", kind),
            WidgetKind::Github => self.toggle_popup_above("github", kind),
            WidgetKind::Clock => self.toggle_popup_above("clock", kind),
            WidgetKind::Downloads => launch_source(SHELL_DOWNLOADS),
            WidgetKind::Trash => launch_source(SHELL_RECYCLE_BIN),
        }
        true
    }

    /// Entradas do menu de contexto de um widget (antes das opções gerais).
    pub(super) unsafe fn append_widget_menu(&self, menu: HMENU, kind: WidgetKind) {
        let item = |flags, id: u32, label: &str| {
            let text = wide_z(label);
            let _ = AppendMenuW(menu, flags, id as usize, PCWSTR(text.as_ptr()));
        };
        match kind {
            WidgetKind::Media => {
                let playing = self
                    .widget_feed
                    .media
                    .as_ref()
                    .is_some_and(|m| m.is_playing);
                item(
                    MF_STRING,
                    MENU_MEDIA_PLAY_PAUSE,
                    if playing { "Pausar" } else { "Tocar" },
                );
                item(MF_STRING, MENU_MEDIA_NEXT, "Próxima faixa");
                item(MF_STRING, MENU_MEDIA_PREVIOUS, "Faixa anterior");
                item(MF_STRING, MENU_WIDGET_OPEN, "Abrir tocador");
            }
            WidgetKind::System => item(MF_STRING, MENU_WIDGET_OPEN, "Abrir Desempenho no Pulse"),
            WidgetKind::Quotas => {
                item(MF_STRING, MENU_WIDGET_OPEN, "Ver cotas");
                item(MF_STRING, MENU_QUOTAS_MODULE, "Abrir Cotas de IA no Pulse");
            }
            WidgetKind::Github => {
                item(MF_STRING, MENU_WIDGET_OPEN, "Ver PRs e revisões");
                item(MF_STRING, MENU_GITHUB_WEB, "Abrir PRs no navegador");
            }
            WidgetKind::Clock => {
                item(MF_STRING, MENU_WIDGET_OPEN, "Abrir calendário");
                item(MF_STRING, MENU_CLOCK_SETTINGS, "Ajustar data e hora");
            }
            WidgetKind::Downloads => item(MF_STRING, MENU_WIDGET_OPEN, "Abrir Downloads"),
            WidgetKind::Trash => {
                item(MF_STRING, MENU_WIDGET_OPEN, "Abrir Lixeira");
                let has_items = trash_state().is_some_and(|(items, _)| items > 0);
                let flags = if has_items {
                    MF_STRING
                } else {
                    MF_STRING | MF_GRAYED
                };
                item(flags, MENU_TRASH_EMPTY, "Esvaziar Lixeira…");
            }
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        item(MF_STRING, MENU_WIDGET_HIDE, "Remover widget da Dock");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    }

    /// Executa o comando escolhido no menu de um widget.
    pub(super) fn run_widget_menu(&mut self, kind: WidgetKind, cmd: u32) {
        match cmd {
            MENU_WIDGET_OPEN => match kind {
                WidgetKind::Media => self.toggle_popup_above("media", kind),
                WidgetKind::System => crate::custom_dock::open_main_module("Desempenho"),
                WidgetKind::Quotas => self.toggle_popup_above("quotas", kind),
                WidgetKind::Github => self.toggle_popup_above("github", kind),
                WidgetKind::Clock => self.toggle_popup_above("clock", kind),
                WidgetKind::Downloads => launch_source(SHELL_DOWNLOADS),
                WidgetKind::Trash => launch_source(SHELL_RECYCLE_BIN),
            },
            MENU_MEDIA_PLAY_PAUSE | MENU_MEDIA_NEXT | MENU_MEDIA_PREVIOUS => {
                let action = match cmd {
                    MENU_MEDIA_PLAY_PAUSE => "play_pause",
                    MENU_MEDIA_NEXT => "next",
                    _ => "previous",
                };
                let player = self.widget_feed.media.as_ref().map(|m| m.id.clone());
                // SMTC é assíncrono e pode demorar: nunca na thread da Dock.
                let _ = thread::Builder::new()
                    .name("pulse-dock-media".to_owned())
                    .spawn(move || {
                        if let Err(err) = crate::custom_dock::shell_media::execute_media_command(
                            player.as_deref(),
                            action,
                            None,
                        ) {
                            let msg = format!("{action}: {err}");
                            crate::debug::record("dock_media_command", 0, Err(&msg));
                        }
                    });
            }
            MENU_CLOCK_SETTINGS => launch_source("ms-settings:dateandtime"),
            MENU_QUOTAS_MODULE => crate::custom_dock::open_main_module("Assinaturas"),
            MENU_GITHUB_WEB => launch_source(crate::github_activity::GITHUB_PULLS_URL),
            MENU_TRASH_EMPTY => self.confirm_and_empty_trash(),
            MENU_WIDGET_HIDE => match crate::beta_features::set_dock_widget(kind.id(), false) {
                Ok(updated) => {
                    self.config = updated.clone();
                    telemetry_feed::update_config(&updated);
                    crate::custom_dock::notify_config_changed(&updated);
                    self.rebuild_items();
                    self.render();
                }
                Err(err) => crate::debug::record("dock_widget_hide", 0, Err(&err)),
            },
            _ => {}
        }
    }

    /// Esvaziar é irreversível: sempre pede confirmação com a contagem real.
    fn confirm_and_empty_trash(&mut self) {
        let Some((items, bytes)) = trash_state().filter(|(items, _)| *items > 0) else {
            return;
        };
        let body = format!(
            "Apagar definitivamente {} {} ({}) da Lixeira?\n\nNão é possível desfazer.",
            items,
            if items == 1 { "item" } else { "itens" },
            format_bytes_pt(bytes)
        );
        let body_w = wide_z(&body);
        let title_w = wide_z("Esvaziar Lixeira");
        self.menu_open = true;
        let answer = unsafe {
            MessageBoxW(
                Some(self.hwnd),
                PCWSTR(body_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND,
            )
        };
        self.menu_open = false;
        if answer != IDYES {
            return;
        }
        let _ = thread::Builder::new()
            .name("pulse-dock-trash-empty".to_owned())
            .spawn(|| {
                if !crate::cleanup_os::empty_recycle_bin() {
                    crate::debug::record(
                        "dock_trash_empty",
                        0,
                        Err("SHEmptyRecycleBinW recusou esvaziar a Lixeira"),
                    );
                }
                poll_trash(true);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulo_comeca_e_volta_ao_chao_a_cada_periodo() {
        assert_eq!(launch_bounce_offset(0.0, 20.0), 0.0);
        let topo = launch_bounce_offset(LAUNCH_BOUNCE_PERIOD_S * 0.5, 20.0);
        assert!((topo - 20.0).abs() < 0.01, "topo do primeiro pulo: {topo}");
        assert!(launch_bounce_offset(LAUNCH_BOUNCE_PERIOD_S, 20.0) < 0.01);
        // Amortece, mas continua visível até a janela aparecer.
        let tarde = launch_bounce_offset(LAUNCH_BOUNCE_PERIOD_S * 12.5, 20.0);
        assert!((10.0..20.0).contains(&tarde), "pulo tardio: {tarde}");
        assert_eq!(launch_bounce_offset(f32::NAN, 20.0), 0.0);
    }

    #[test]
    fn widgets_seguem_a_ordem_salva_e_tocador_some_sem_player() {
        let enabled = vec!["trash".to_owned(), "media".to_owned(), "clock".to_owned()];
        assert_eq!(
            visible_widgets(&enabled, false),
            vec![WidgetKind::Trash, WidgetKind::Clock]
        );
        assert_eq!(
            visible_widgets(&enabled, true),
            vec![WidgetKind::Trash, WidgetKind::Media, WidgetKind::Clock]
        );
        assert!(visible_widgets(&[], true).is_empty());
    }

    #[test]
    fn arrasto_reordena_sem_mover_o_tocador_oculto() {
        let order: Vec<String> = ["clock", "media", "trash", "system"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let others = ["trash", "system"];
        assert_eq!(
            reorder_widgets(&order, "clock", &others, 1),
            ["media", "trash", "clock", "system"]
        );
        assert_eq!(
            reorder_widgets(&order, "clock", &others, 2),
            ["media", "trash", "system", "clock"]
        );
        assert_eq!(reorder_widgets(&order, "clock", &[], 0), order);
    }

    #[test]
    fn largura_da_faixa_soma_widgets_e_vaos() {
        let kinds = [WidgetKind::Downloads, WidgetKind::Trash];
        assert_eq!(widgets_total_width(&kinds, 40.0, 9.0), 89.0);
        assert_eq!(widgets_total_width(&[], 40.0, 9.0), 0.0);
    }

    #[test]
    fn relogio_em_pt_br_e_percentual_honesto() {
        let (time, date) = format_dock_clock(9, 5, chrono::Weekday::Mon, 15, 12);
        assert_eq!(time, "09:05");
        assert_eq!(date, "seg, 15 dez");
        assert_eq!(percent_label(None), "—");
        assert_eq!(percent_label(Some(f64::NAN)), "—");
        assert_eq!(percent_label(Some(42.4)), "42%");
        assert_eq!(percent_label(Some(0.0)), "0%");
        assert_eq!(count_label(None), "—");
        assert_eq!(count_label(Some(0)), "0");
        assert_eq!(count_label(Some(120)), "99+");
    }

    #[test]
    fn bytes_da_lixeira_em_pt_br() {
        assert_eq!(format_bytes_pt(512), "512 B");
        assert_eq!(format_bytes_pt(1536), "1,5 KB");
    }
}
