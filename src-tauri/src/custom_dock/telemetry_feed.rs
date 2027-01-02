//! Feed leve de telemetria em segundo plano para os widgets da Barra Superior.
//!
//! Coleta a cada ~2s sem subprocessos pesados e sem bloquear a thread Win32 da
//! Barra Superior. Nunca inventa zeros: leituras ausentes ficam `None`.

use super::shell_media::{sample_active_summary, ShellMediaSummary};
use super::shell_widgets::{
    sample_cached_quotas, sample_dock_quotas, DockQuotas, PeripheralSummary, QuotaAlertSummary,
};
use crate::beta_features::BetaFeaturesConfig;
use crate::github_activity::GithubDockSummary;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, OnceLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{ERROR_SUCCESS, FILETIME, HWND, LPARAM, WPARAM},
    Media::Audio::{
        eConsole, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator,
    },
    NetworkManagement::{
        IpHelper::{
            FreeMibTable, GetIfEntry2, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_ROW2,
            MIB_IF_TABLE2,
        },
        Ndis::{IfOperStatusUp, NET_LUID_LH},
    },
    System::{
        Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED},
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
    UI::WindowsAndMessaging::PostMessageW,
};

const IF_TYPE_TUNNEL_CONST: u32 = 131;
const POLL_INTERVAL: Duration = Duration::from_millis(2000);
const PERIPHERAL_POLL_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, Default)]
pub struct BatterySummary {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ShellTelemetrySnapshot {
    pub cpu_percent: Option<f64>,
    pub ram_percent: Option<f64>,
    pub ram_detail: Option<String>,
    pub gpu_percent: Option<f64>,
    pub net_rx_bps: Option<f64>,
    pub net_tx_bps: Option<f64>,
    pub volume_percent: Option<u8>,
    pub volume_muted: Option<bool>,
    pub battery: Option<BatterySummary>,
    pub peripherals: Vec<PeripheralSummary>,
    pub peripheral_enabled: bool,
    pub quotas: Vec<QuotaAlertSummary>,
    pub media: Option<ShellMediaSummary>,
    /// Player principal para o widget da Dock (tocando ou pausado).
    pub dock_media: Option<ShellMediaSummary>,
    pub dock_quotas: DockQuotas,
    pub dock_github: GithubDockSummary,
}

struct FeedState {
    snapshot: ShellTelemetrySnapshot,
    config: BetaFeaturesConfig,
    notify_hwnd: isize,
    notify_msg: u32,
    force_periph_refresh: bool,
}

struct FeedController {
    stop_flag: Arc<AtomicBool>,
    wake: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

static STATE: OnceLock<Mutex<FeedState>> = OnceLock::new();
static CONTROLLER: OnceLock<Mutex<FeedController>> = OnceLock::new();

fn state() -> &'static Mutex<FeedState> {
    STATE.get_or_init(|| {
        Mutex::new(FeedState {
            snapshot: ShellTelemetrySnapshot::default(),
            config: BetaFeaturesConfig::default(),
            notify_hwnd: 0,
            notify_msg: 0,
            force_periph_refresh: true,
        })
    })
}

fn controller() -> &'static Mutex<FeedController> {
    CONTROLLER.get_or_init(|| {
        Mutex::new(FeedController {
            stop_flag: Arc::new(AtomicBool::new(false)),
            wake: Arc::new((Mutex::new(false), Condvar::new())),
            thread: None,
        })
    })
}

pub fn bind_topbar(hwnd: HWND, notify_msg: u32) {
    if let Ok(mut guard) = state().lock() {
        guard.notify_hwnd = hwnd.0 as isize;
        guard.notify_msg = notify_msg;
    }
}

pub fn update_config(config: &BetaFeaturesConfig) {
    if let Ok(mut guard) = state().lock() {
        guard.config = config.clone();
        guard.snapshot.peripheral_enabled = config.peripheral_battery;
        guard.force_periph_refresh = true;
        if !config.peripheral_battery {
            guard.snapshot.peripherals.clear();
        }
    }
    if let Ok(ctrl) = controller().lock() {
        let (lock, cvar) = &*ctrl.wake;
        if let Ok(mut signaled) = lock.lock() {
            *signaled = true;
            cvar.notify_all();
        }
    }
}

/// Força re-leitura imediata dos periféricos (ex.: após renomear ou trocar ícone).
pub fn invalidate_peripherals() {
    if let Ok(mut guard) = state().lock() {
        guard.force_periph_refresh = true;
    }
    if let Ok(ctrl) = controller().lock() {
        let (lock, cvar) = &*ctrl.wake;
        if let Ok(mut signaled) = lock.lock() {
            *signaled = true;
            cvar.notify_all();
        }
    }
}

pub fn latest_snapshot() -> ShellTelemetrySnapshot {
    state()
        .lock()
        .map(|g| g.snapshot.clone())
        .unwrap_or_default()
}

pub fn start(initial_config: &BetaFeaturesConfig) {
    update_config(initial_config);
    let mut ctrl = controller().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref handle) = ctrl.thread {
        if !handle.is_finished() {
            return;
        }
    }
    if let Some(old) = ctrl.thread.take() {
        let _ = old.join();
    }
    ctrl.stop_flag.store(false, Ordering::SeqCst);
    let stop = Arc::clone(&ctrl.stop_flag);
    let wake = Arc::clone(&ctrl.wake);
    if let Ok(handle) = thread::Builder::new()
        .name("pulse-shell-telemetry".to_owned())
        .spawn(move || run_feed_loop(stop, wake))
    {
        ctrl.thread = Some(handle);
    }
}

pub fn stop() {
    let taken = {
        let mut ctrl = controller().lock().unwrap_or_else(|e| e.into_inner());
        ctrl.stop_flag.store(true, Ordering::SeqCst);
        let (lock, cvar) = &*ctrl.wake;
        if let Ok(mut signaled) = lock.lock() {
            *signaled = true;
            cvar.notify_all();
        }
        ctrl.thread.take()
    };
    if let Some(handle) = taken {
        let _ = handle.join();
    }
    if let Ok(mut guard) = state().lock() {
        guard.notify_hwnd = 0;
        guard.snapshot = ShellTelemetrySnapshot::default();
    }
}

pub fn adjust_master_volume_step(delta: f32) {
    if let Some((current, _)) = read_master_volume() {
        let next = (current + delta).clamp(0.0, 1.0);
        let _ = crate::audio::set_audio_mixer_master(None, Some(next), None);
        refresh_volume_only();
    }
}

pub fn toggle_master_mute() {
    if let Some((_, muted)) = read_master_volume() {
        let _ = crate::audio::set_audio_mixer_master(None, None, Some(!muted));
        refresh_volume_only();
    }
}

fn refresh_volume_only() {
    let vol = read_master_volume();
    let (hwnd_raw, msg) = {
        let Ok(mut guard) = state().lock() else {
            return;
        };
        guard.snapshot.volume_percent = vol.map(|(lvl, _)| (lvl * 100.0).round() as u8);
        guard.snapshot.volume_muted = vol.map(|(_, m)| m);
        (guard.notify_hwnd, guard.notify_msg)
    };
    if hwnd_raw != 0 && msg != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

struct CpuSample {
    idle: u64,
    kernel: u64,
    user: u64,
}

struct NetSample {
    rx: u64,
    tx: u64,
    at: Instant,
}

fn run_feed_loop(stop: Arc<AtomicBool>, wake: Arc<(Mutex<bool>, Condvar)>) {
    // O apartamento COM desta thread fica inicializado enquanto o laço existe: o
    // endpoint do volume é guardado entre as voltas (ver MasterVolumeReader).
    let com_ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let mut volume_reader = MasterVolumeReader::new();
    let mut prev_cpu: Option<CpuSample> = None;
    let mut net_sampler = NetSampler::new();
    let mut last_periph_poll: Option<Instant> = None;
    let mut cached_periph: Vec<PeripheralSummary> = Vec::new();

    while !stop.load(Ordering::Relaxed) {
        let (cfg, forced_periph) = if let Ok(mut guard) = state().lock() {
            let forced = guard.force_periph_refresh;
            guard.force_periph_refresh = false;
            (guard.config.clone(), forced)
        } else {
            (BetaFeaturesConfig::default(), false)
        };

        let widgets = &cfg.top_bar_widgets;
        let dock_wants = |id: &str| cfg.custom_dock && cfg.dock_widgets.iter().any(|w| w == id);
        let want_dock_system = dock_wants("system");
        let want_dock_media = dock_wants("media");
        let want_cpu = want_dock_system || widgets.iter().any(|w| w == "cpu");
        let want_ram = want_dock_system || widgets.iter().any(|w| w == "ram");
        let want_gpu = widgets.iter().any(|w| w == "gpu");
        let want_net = widgets.iter().any(|w| w == "network");
        let want_periph = cfg.peripheral_battery && widgets.iter().any(|w| w == "peripherals");
        let want_quotas = widgets.iter().any(|w| w == "quotas");
        let want_media = widgets.iter().any(|w| w == "media");

        let cpu_percent = if want_cpu {
            sample_cpu_percent(&mut prev_cpu)
        } else {
            None
        };

        let (ram_percent, ram_detail) = if want_ram {
            sample_ram_status()
        } else {
            (None, None)
        };

        let gpu_percent = if want_gpu { sample_gpu_percent() } else { None };

        let (net_rx_bps, net_tx_bps) = if want_net {
            net_sampler.sample()
        } else {
            (None, None)
        };

        let volume = volume_reader.read();
        let battery = read_notebook_battery();

        if want_periph {
            let should_poll = forced_periph
                || last_periph_poll.is_none_or(|at| at.elapsed() >= PERIPHERAL_POLL_INTERVAL);
            if should_poll {
                last_periph_poll = Some(Instant::now());
                cached_periph = sample_peripherals(&cfg.top_bar_peripheral_devices);
            }
        } else {
            cached_periph.clear();
            last_periph_poll = None;
        }

        let quotas = if want_quotas {
            sample_cached_quotas(&cfg.top_bar_quota_windows, &cfg.top_bar_quota_providers)
        } else {
            Vec::new()
        };
        // Uma leitura só para os dois consumidores (o cache curto evita SMTC duplicado).
        let active_media = if want_media || want_dock_media {
            sample_active_summary()
        } else {
            None
        };
        let media = active_media.clone().filter(|m| want_media && m.is_playing);
        let dock_media = active_media.filter(|_| want_dock_media);
        let dock_quotas = if dock_wants("quotas") {
            sample_dock_quotas(&cfg.top_bar_quota_windows, &cfg.top_bar_quota_providers)
        } else {
            DockQuotas::default()
        };
        let dock_github = if dock_wants("github") {
            crate::github_activity::poll_in_background();
            crate::github_activity::dock_summary()
        } else {
            GithubDockSummary::default()
        };

        let next_snapshot = ShellTelemetrySnapshot {
            cpu_percent,
            ram_percent,
            ram_detail,
            gpu_percent,
            net_rx_bps,
            net_tx_bps,
            volume_percent: volume.map(|(lvl, _)| (lvl * 100.0).round() as u8),
            volume_muted: volume.map(|(_, muted)| muted),
            battery,
            peripherals: cached_periph.clone(),
            peripheral_enabled: cfg.peripheral_battery,
            quotas,
            media,
            dock_media,
            dock_quotas,
            dock_github,
        };

        let (hwnd_raw, msg) = {
            if let Ok(mut guard) = state().lock() {
                guard.snapshot = next_snapshot;
                (guard.notify_hwnd, guard.notify_msg)
            } else {
                (0, 0)
            }
        };

        if hwnd_raw != 0 && msg != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), msg, WPARAM(0), LPARAM(0));
            }
        }

        let (lock, cvar) = &*wake;
        if let Ok(mut guard) = lock.lock() {
            if !*guard && !stop.load(Ordering::Relaxed) {
                let (new_guard, _) = cvar
                    .wait_timeout(guard, POLL_INTERVAL)
                    .unwrap_or_else(|e| e.into_inner());
                guard = new_guard;
            }
            *guard = false;
        }
    }
    if com_ready {
        unsafe { CoUninitialize() };
    }
}

fn filetime_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn sample_cpu_percent(prev: &mut Option<CpuSample>) -> Option<f64> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
    }
    let cur = CpuSample {
        idle: filetime_u64(idle),
        kernel: filetime_u64(kernel),
        user: filetime_u64(user),
    };
    let result = if let Some(ref p) = *prev {
        let idle_d = cur.idle.saturating_sub(p.idle);
        let kernel_d = cur.kernel.saturating_sub(p.kernel);
        let user_d = cur.user.saturating_sub(p.user);
        let total = kernel_d.saturating_add(user_d);
        if total > 0 {
            let busy = total.saturating_sub(idle_d);
            Some(((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0))
        } else {
            None
        }
    } else {
        None
    };
    *prev = Some(cur);
    result
}

fn sample_ram_status() -> (Option<f64>, Option<String>) {
    let mut mem = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_err() || mem.ullTotalPhys == 0 {
        return (None, None);
    }
    let gib = 1024.0 * 1024.0 * 1024.0;
    let total = mem.ullTotalPhys as f64 / gib;
    let used = mem.ullTotalPhys.saturating_sub(mem.ullAvailPhys) as f64 / gib;
    let pct = ((used / total) * 100.0).clamp(0.0, 100.0);
    (Some(pct), Some(format!("RAM: {used:.1} / {total:.1} GB")))
}

fn sample_gpu_percent() -> Option<f64> {
    // Caminho leve: só a fonte de GPU. Montar o snapshot completo de hardware aqui
    // custa ~60 ms de parede a cada 2 s (nvidia-smi e sensores WMI) por um número.
    if let Some(pct) = crate::hardware_telemetry::gpu_usage_percent_only().filter(|v| v.is_finite())
    {
        return Some(pct.clamp(0.0, 100.0));
    }
    crate::process_usage::gpu_usage()
        .map(|g| g.total_percent.clamp(0.0, 100.0))
        .filter(|v| v.is_finite())
}

/// Quanto tempo a lista de LUIDs qualificados vale antes de reler a tabela
/// inteira. `GetIfTable2` mede **1,35 ms** por chamada com 35 linhas (a cada
/// 2 s isso é 0,68 ms/s, o maior item do feed); `GetIfEntry2` sobre os LUIDs
/// guardados custa **0,08 ms** — 16x menos para o mesmo número (sonda no
/// espelho NTFS, 02/01).
const NET_INTERFACE_TTL: Duration = Duration::from_secs(30);

/// Interface física entra na conta de rede? Loopback, túnel e interface virtual
/// (`HardwareInterface` = 0) ficam de fora — o mesmo filtro que a soma linha a
/// linha aplicava, menos o estado operacional (esse vale a cada amostra).
fn interface_candidata(row: &MIB_IF_ROW2) -> bool {
    row.Type != IF_TYPE_SOFTWARE_LOOPBACK
        && row.Type != IF_TYPE_TUNNEL_CONST
        && row.InterfaceAndOperStatusFlags._bitfield & 0x01 != 0
}

/// Linha conta para o total de bytes? Candidata e com enlace up.
fn interface_conta_para_rede(row: &MIB_IF_ROW2) -> bool {
    interface_candidata(row) && row.OperStatus == IfOperStatusUp
}

/// A lista de LUIDs guardada venceu? Separada da leitura para o teste travar o TTL.
fn net_luids_stale(age: Option<Duration>, ttl: Duration) -> bool {
    !age.is_some_and(|age| age < ttl)
}

/// Amostrador de rede do feed: guarda os LUIDs das interfaces físicas e lê cada
/// uma com `GetIfEntry2` em vez de reler a tabela inteira a cada volta.
struct NetSampler {
    prev: Option<NetSample>,
    luids: Vec<NET_LUID_LH>,
    luids_at: Option<Instant>,
}

impl NetSampler {
    fn new() -> Self {
        Self {
            prev: None,
            luids: Vec::new(),
            luids_at: None,
        }
    }

    /// Relê a tabela uma vez, anotando o LUID das interfaces físicas (loopback,
    /// túnel e virtuais ficam fora). `false` = tabela indisponível.
    fn refresh_luids(&mut self, now: Instant) -> bool {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() {
            self.luids.clear();
            self.luids_at = Some(now);
            return false;
        }
        let mut luids = Vec::new();
        unsafe {
            let count = (*table).NumEntries as usize;
            let rows = std::slice::from_raw_parts(
                std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
                count,
            );
            for row in rows {
                if interface_candidata(row) {
                    luids.push(row.InterfaceLuid);
                }
            }
            FreeMibTable(table.cast());
        }
        self.luids = luids;
        self.luids_at = Some(now);
        true
    }

    fn sample(&mut self) -> (Option<f64>, Option<f64>) {
        let now = Instant::now();
        if net_luids_stale(
            self.luids_at.map(|at| now.saturating_duration_since(at)),
            NET_INTERFACE_TTL,
        ) && !self.refresh_luids(now)
        {
            self.prev = None;
            return (None, None);
        }

        let mut rx_total = 0u64;
        let mut tx_total = 0u64;
        let mut has_up = false;
        for luid in &self.luids {
            let mut row = MIB_IF_ROW2 {
                InterfaceLuid: *luid,
                ..Default::default()
            };
            if unsafe { GetIfEntry2(&mut row) } != ERROR_SUCCESS {
                // Interface sumiu entre voltas: relê a lista na próxima.
                self.luids_at = None;
                self.prev = None;
                return (None, None);
            }
            if !interface_conta_para_rede(&row) {
                continue;
            }
            has_up = true;
            rx_total = rx_total.saturating_add(row.InOctets);
            tx_total = tx_total.saturating_add(row.OutOctets);
        }

        if !has_up {
            self.prev = None;
            return (None, None);
        }

        let out = if let Some(ref p) = self.prev {
            let dt = now.saturating_duration_since(p.at).as_secs_f64();
            if dt > 0.1 && rx_total >= p.rx && tx_total >= p.tx {
                let rx_bps = (rx_total - p.rx) as f64 / dt;
                let tx_bps = (tx_total - p.tx) as f64 / dt;
                (Some(rx_bps), Some(tx_bps))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };
        self.prev = Some(NetSample {
            rx: rx_total,
            tx: tx_total,
            at: now,
        });
        out
    }
}

/// Endpoint do volume master reaproveitado entre as voltas do feed.
///
/// Abrir o endpoint a cada leitura custa ~2,8 ms (CoCreateInstance +
/// GetDefaultAudioEndpoint + Activate a cada 2 s); com o endpoint guardado,
/// ler volume e mudo cai para ~50 µs. O TTL re-resolve o padrão para acompanhar
/// a troca de dispositivo (fone, HDMI, dock) e uma leitura que falha derruba o cache.
const MASTER_VOLUME_ENDPOINT_TTL: Duration = Duration::from_secs(30);

/// Idade do endpoint guardado ainda vale? Separada da leitura para o teste travar o TTL.
fn volume_endpoint_fresh(age: Option<Duration>, ttl: Duration) -> bool {
    age.is_some_and(|age| age < ttl)
}

struct MasterVolumeReader {
    endpoint: Option<IAudioEndpointVolume>,
    resolved_at: Option<Instant>,
}

impl MasterVolumeReader {
    fn new() -> Self {
        Self {
            endpoint: None,
            resolved_at: None,
        }
    }

    fn read(&mut self) -> Option<(f32, bool)> {
        let fresh = volume_endpoint_fresh(
            self.resolved_at.map(|at| at.elapsed()),
            MASTER_VOLUME_ENDPOINT_TTL,
        );
        if fresh {
            if let Some(value) = self.endpoint.as_ref().and_then(read_volume_endpoint) {
                return Some(value);
            }
        }
        self.endpoint = None;
        self.resolved_at = None;
        let endpoint = open_master_volume_endpoint()?;
        let value = read_volume_endpoint(&endpoint)?;
        self.endpoint = Some(endpoint);
        self.resolved_at = Some(Instant::now());
        Some(value)
    }
}

/// Volume e mudo do endpoint já aberto: duas chamadas COM de ~25 µs cada.
fn read_volume_endpoint(endpoint: &IAudioEndpointVolume) -> Option<(f32, bool)> {
    let scalar = unsafe { endpoint.GetMasterVolumeLevelScalar() }
        .ok()?
        .clamp(0.0, 1.0);
    let muted = unsafe { endpoint.GetMute() }
        .map(|mute| mute.as_bool())
        .unwrap_or(false);
    Some((scalar, muted))
}

/// Abre o endpoint padrão de renderização. O apartamento COM precisa estar
/// inicializado na thread chamadora (o laço do feed inicializa no arranque).
fn open_master_volume_endpoint() -> Option<IAudioEndpointVolume> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        device.Activate(CLSCTX_ALL, None).ok()
    }
}

/// Leitura avulsa (`adjust_master_volume_step`/`toggle_master_mute`): inicializa o
/// COM na thread chamadora e fecha o endpoint ao sair.
fn read_master_volume() -> Option<(f32, bool)> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let need_uninit = hr.is_ok();
        let result = open_master_volume_endpoint()
            .as_ref()
            .and_then(read_volume_endpoint);
        if need_uninit {
            CoUninitialize();
        }
        result
    }
}

fn read_notebook_battery() -> Option<BatterySummary> {
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return None;
    }
    // Regra estrita: exibir somente se BatteryFlag != 128 (sem bateria) e <= 100%.
    if (status.BatteryFlag & 128) != 0
        || status.BatteryFlag == 255
        || status.BatteryLifePercent > 100
    {
        return None;
    }
    Some(BatterySummary {
        percent: status.BatteryLifePercent,
        charging: status.ACLineStatus == 1 || (status.BatteryFlag & 8) != 0,
    })
}

fn sample_peripherals(selected_ids: &[String]) -> Vec<PeripheralSummary> {
    let snapshot =
        tauri::async_runtime::block_on(crate::peripheral_battery::get_peripheral_batteries());
    super::shell_widgets::summarize_peripherals(&snapshot.devices, selected_ids)
}

pub fn format_rate_compact(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec < 0.0 {
        return "—".to_owned();
    }
    if bytes_per_sec >= 1_048_576.0 {
        format!("{:.1}M", bytes_per_sec / 1_048_576.0)
    } else if bytes_per_sec >= 1024.0 {
        format!("{:.0}K", bytes_per_sec / 1024.0)
    } else {
        format!("{:.0}B", bytes_per_sec)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        interface_candidata, interface_conta_para_rede, net_luids_stale, volume_endpoint_fresh,
        IfOperStatusUp, MASTER_VOLUME_ENDPOINT_TTL, MIB_IF_ROW2, NET_INTERFACE_TTL,
    };
    use std::time::Duration;
    use windows::Win32::NetworkManagement::{
        IpHelper::{IF_TYPE_ETHERNET_CSMACD, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_ROW2_0},
        Ndis::IfOperStatusDown,
    };

    /// Bloco de uma `fn` do fonte: da assinatura até o `}` da coluna zero.
    fn bloco_da_fn<'a>(fonte: &'a str, assinatura: &str) -> &'a str {
        let ini = fonte
            .find(assinatura)
            .unwrap_or_else(|| panic!("função {assinatura} sumiu do fonte"));
        let fim = fonte[ini..]
            .find("\n}\n")
            .map(|i| ini + i + 3)
            .unwrap_or(fonte.len());
        &fonte[ini..fim]
    }

    /// O widget de GPU da barra não pode voltar a montar o snapshot completo de
    /// hardware a cada 2 s: o snapshot traz CPU, RAM, discos, catálogo de métricas
    /// e sensores WMI (consulta de ~360 ms a cada 5 s) para entregar um número só.
    fn monta_snapshot_completo(fonte: &str) -> bool {
        bloco_da_fn(fonte, "fn sample_gpu_percent").contains("collect_hardware_telemetry_sync")
    }

    #[test]
    fn gpu_da_barra_nao_monta_snapshot_completo_de_hardware() {
        let fonte = include_str!("telemetry_feed.rs");
        assert!(
            !monta_snapshot_completo(fonte),
            "sample_gpu_percent voltou a chamar collect_hardware_telemetry_sync"
        );
        assert!(bloco_da_fn(fonte, "fn sample_gpu_percent").contains("gpu_usage_percent_only"));
    }

    #[test]
    fn invariante_do_sampler_de_gpu_pega_a_forma_antiga() {
        let antigo = "fn sample_gpu_percent() -> Option<f64> {\n    let hw = crate::hardware_telemetry::collect_hardware_telemetry_sync();\n    hw.gpu.usage_percent\n}\n";
        assert!(monta_snapshot_completo(antigo));
    }

    /// A volta do feed não pode voltar a abrir o endpoint COM do volume: cada
    /// `read_master_volume()` custa ~2,8 ms de CoCreateInstance +
    /// GetDefaultAudioEndpoint + Activate por volta (2 s).
    fn leitura_do_volume_abre_endpoint_por_volta(fonte: &str) -> bool {
        bloco_da_fn(fonte, "fn run_feed_loop").contains("read_master_volume()")
    }

    #[test]
    fn feed_nao_abre_endpoint_de_volume_a_cada_volta() {
        let fonte = include_str!("telemetry_feed.rs");
        assert!(
            !leitura_do_volume_abre_endpoint_por_volta(fonte),
            "run_feed_loop voltou a chamar read_master_volume() sem cache de endpoint"
        );
        let laco = bloco_da_fn(fonte, "fn run_feed_loop");
        assert!(laco.contains("volume_reader.read()"));
        assert!(laco.contains("CoInitializeEx"));
        assert!(laco.contains("CoUninitialize"));
    }

    #[test]
    fn invariante_do_leitor_de_volume_pega_a_forma_antiga() {
        let antigo = "fn run_feed_loop(stop: Arc<AtomicBool>) {\n    let volume = read_master_volume();\n}\n";
        assert!(leitura_do_volume_abre_endpoint_por_volta(antigo));
    }

    #[test]
    fn endpoint_de_volume_vence_depois_do_ttl() {
        assert!(!volume_endpoint_fresh(None, MASTER_VOLUME_ENDPOINT_TTL));
        assert!(volume_endpoint_fresh(
            Some(Duration::from_secs(5)),
            MASTER_VOLUME_ENDPOINT_TTL
        ));
        assert!(!volume_endpoint_fresh(
            Some(MASTER_VOLUME_ENDPOINT_TTL),
            MASTER_VOLUME_ENDPOINT_TTL
        ));
    }

    fn linha_de_rede(tipo: u32, up: bool, hardware: u8) -> MIB_IF_ROW2 {
        MIB_IF_ROW2 {
            Type: tipo,
            OperStatus: if up { IfOperStatusUp } else { IfOperStatusDown },
            InterfaceAndOperStatusFlags: MIB_IF_ROW2_0 {
                _bitfield: hardware,
            },
            ..Default::default()
        }
    }

    #[test]
    fn interface_conta_para_rede_filtra_loopback_tunel_virtual_e_link_caido() {
        let ethernet = linha_de_rede(IF_TYPE_ETHERNET_CSMACD, true, 1);
        assert!(interface_candidata(&ethernet));
        assert!(interface_conta_para_rede(&ethernet));
        assert!(!interface_conta_para_rede(&linha_de_rede(
            IF_TYPE_SOFTWARE_LOOPBACK,
            true,
            1
        )));
        assert!(!interface_conta_para_rede(&linha_de_rede(
            super::IF_TYPE_TUNNEL_CONST,
            true,
            1
        )));
        // virtual (`HardwareInterface` = 0): fica fora mesmo up
        assert!(!interface_conta_para_rede(&linha_de_rede(
            IF_TYPE_ETHERNET_CSMACD,
            true,
            0
        )));
        // física caída: candidata para a lista, mas não soma
        let caida = linha_de_rede(IF_TYPE_ETHERNET_CSMACD, false, 1);
        assert!(interface_candidata(&caida));
        assert!(!interface_conta_para_rede(&caida));
    }

    #[test]
    fn lista_de_interfaces_vence_depois_do_ttl() {
        assert!(net_luids_stale(None, NET_INTERFACE_TTL));
        assert!(!net_luids_stale(
            Some(Duration::from_secs(5)),
            NET_INTERFACE_TTL
        ));
        assert!(net_luids_stale(Some(NET_INTERFACE_TTL), NET_INTERFACE_TTL));
    }

    /// A volta do feed não pode voltar a reler a tabela inteira de interfaces:
    /// `GetIfTable2` mede 1,35 ms por chamada (35 linhas) contra 0,08 ms de
    /// `GetIfEntry2` sobre os LUIDs guardados.
    fn rele_tabela_de_interfaces_por_volta(fonte: &str) -> bool {
        let laco = bloco_da_fn(fonte, "fn run_feed_loop");
        laco.contains("GetIfTable2") || laco.contains("sample_network_bps(")
    }

    #[test]
    fn feed_nao_rele_a_tabela_de_interfaces_a_cada_volta() {
        let fonte = include_str!("telemetry_feed.rs");
        assert!(
            !rele_tabela_de_interfaces_por_volta(fonte),
            "run_feed_loop voltou a reler a tabela de interfaces por volta"
        );
        assert!(bloco_da_fn(fonte, "fn run_feed_loop").contains("net_sampler.sample()"));
    }

    #[test]
    fn invariante_da_rede_pega_a_volta_antiga() {
        let antigo = "fn run_feed_loop(stop: Arc<AtomicBool>) {\n    let mut prev_net = None;\n    let _ = sample_network_bps(&mut prev_net);\n}\n";
        assert!(rele_tabela_de_interfaces_por_volta(antigo));
        assert!(!rele_tabela_de_interfaces_por_volta(
            "fn run_feed_loop(stop: Arc<AtomicBool>) {\n    let _ = net_sampler.sample();\n}\n"
        ));
    }
}
