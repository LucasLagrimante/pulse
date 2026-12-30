use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(unix)]
mod unix;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TopProcess {
    pub name: String,
    pub id: u32,
    pub memory_mb: f64,
    #[serde(default)]
    pub process_ids: Vec<u32>,
    #[serde(default = "default_process_count")]
    pub process_count: usize,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub cpu_percent: Option<f64>,
    #[serde(default)]
    pub gpu_percent: Option<f64>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    /// Categoria de pseudo-processo do Windows sem executável legível
    /// (`kernel`, `memory`, `virtualization`, `security`).
    #[serde(default)]
    pub system_kind: Option<String>,
    /// Conta dona do processo (Linux/macOS). Ausente no Windows, onde o
    /// payload continua idêntico ao de antes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
}

fn default_process_count() -> usize {
    1
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SystemOverview {
    pub cpu_percent: Option<f64>,
    /// Engine gráfica mais ocupada do sistema (PDH), na mesma semântica do
    /// Gerenciador de Tarefas. `None` quando o driver não expõe os contadores.
    pub gpu_percent: Option<f64>,
    pub memory_used_gb: Option<f64>,
    pub memory_total_gb: Option<f64>,
    pub disk_used_gb: Option<f64>,
    pub disk_total_gb: Option<f64>,
    pub startup_item_count: u32,
    pub top_processes: Vec<TopProcess>,
    pub sampled_at_unix_ms: u64,
    pub source: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSystemOverview {
    cpu_percent: Option<f64>,
    memory_used_gb: Option<f64>,
    memory_total_gb: Option<f64>,
    disk_used_gb: Option<f64>,
    disk_total_gb: Option<f64>,
    startup_item_count: u32,
    top_processes: Vec<TopProcess>,
}

#[cfg(any(windows, test))]
const OVERVIEW_SCRIPT: &str = r#"
$all = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.WorkingSet64 -ge 0 })
$processById = @{}
$all | ForEach-Object { $processById[[int]$_.Id] = $_ }
$parentById = @{}
Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | ForEach-Object {
  $parentById[[int]$_.ProcessId] = [int]$_.ParentProcessId
}

# WebView2 é um runtime compartilhado: o nome do executável identifica o
# runtime, não o aplicativo que o está usando. Suba pela cadeia de pais até
# encontrar o primeiro processo que não seja outro WebView2 e use-o como dono.
$records = @($all | ForEach-Object {
  $groupKey = $_.ProcessName.ToLowerInvariant()
  if ($groupKey -eq "msedgewebview2") {
    $ownerId = $parentById[[int]$_.Id]
    while ($ownerId -and $processById.ContainsKey($ownerId) -and
      $processById[$ownerId].ProcessName.ToLowerInvariant() -eq "msedgewebview2") {
      $ownerId = $parentById[$ownerId]
    }
    if ($ownerId -and $processById.ContainsKey($ownerId)) {
      $groupKey = $processById[$ownerId].ProcessName.ToLowerInvariant()
    }
  }
  [pscustomobject]@{
    groupKey = $groupKey
    process = $_
  }
})
$processes = @($records | Group-Object groupKey | ForEach-Object {
  $group = @($_.Group | ForEach-Object { $_.process } | Sort-Object WorkingSet64 -Descending)
  $representative = @($group | Where-Object {
    $_.ProcessName.ToLowerInvariant() -ne "msedgewebview2"
  })[0]
  if (-not $representative) { $representative = $group[0] }
  [pscustomobject]@{
    name = $representative.ProcessName
    id = $representative.Id
    processIds = @($group | ForEach-Object { $_.Id })
    processCount = $group.Count
    memoryMb = [math]::Round((($group | Measure-Object WorkingSet64 -Sum).Sum / 1MB), 1)
  }
} | Sort-Object memoryMb -Descending | Select-Object -First 25)
$enrichedProcesses = @($processes | ForEach-Object {
  $displayName = [string]$_.name
  $publisher = $null
  $procPath = $null
  try {
    $nativeProcess = Get-Process -Id ([int]$_.id) -ErrorAction Stop
    $path = $nativeProcess.Path
    if ($path) {
      $procPath = [string]$path
      $versionInfo = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($path)
      if ($versionInfo.FileDescription) { $displayName = [string]$versionInfo.FileDescription }
      if ($versionInfo.CompanyName) { $publisher = [string]$versionInfo.CompanyName }
    }
  } catch {}
  [pscustomobject]@{
    name = $_.name
    id = $_.id
    processIds = $_.processIds
    processCount = $_.processCount
    memoryMb = $_.memoryMb
    displayName = $displayName
    publisher = $publisher
    path = $procPath
  }
})
@{
  # A CPU vem da leitura Win32 de delta (`GetSystemTimes`) em Rust. Consultar
  # `Win32_Processor.LoadPercentage` por CIM aqui custava ~1 s em cada coleta
  # (metade do script) para um número que era descartado logo em seguida.
  cpuPercent = $null
  memoryUsedGb = $null
  memoryTotalGb = $null
  diskUsedGb = $null
  diskTotalGb = $null
  startupItemCount = 0
  topProcesses = $enrichedProcesses
} | ConvertTo-Json -Compress -Depth 3
"#;

struct OverviewCache {
    data: SystemOverview,
    last_fetched: Instant,
}

static CACHE: Mutex<Option<OverviewCache>> = Mutex::new(None);
/// Evita que várias chamadas concorrentes no arranque executem a coleta
/// completa em paralelo antes do primeiro preenchimento do cache.
static COLLECT_LOCK: Mutex<()> = Mutex::new(());
static CONSECUTIVE_FAILURES: AtomicU32 = AtomicU32::new(0);
const CACHE_TTL: Duration = Duration::from_millis(3500);

fn now_unix_ms() -> Result<u64, String> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .map_err(|e| format!("Relógio do sistema inválido: {e}"))
}

/// Soma o uso de CPU e GPU medido para todos os processos membros de cada
/// grupo. Ausência de medição vira `None` (indisponível), nunca zero falso.
/// Retorna o uso total da engine gráfica mais ocupada, se disponível.
fn attach_usage_metrics(processes: &mut [TopProcess]) -> Option<f64> {
    // Windows: GetProcessTimes + PDH. Linux/macOS: sysinfo + DRM fdinfo /
    // nvidia-smi. A agregação por grupo é a mesma em todas as plataformas.
    {
        let pids: Vec<u32> = processes.iter().flat_map(member_ids).collect();
        let cpu = crate::process_usage::cpu_percent_by_pid(&pids);
        let gpu = crate::process_usage::gpu_usage();

        for process in processes.iter_mut() {
            let (cpu_percent, gpu_percent) = aggregate_usage(
                &member_ids(process),
                &cpu,
                gpu.as_ref().map(|usage| &usage.per_pid),
            );
            process.cpu_percent = cpu_percent;
            process.gpu_percent = gpu_percent;
        }

        gpu.map(|usage| usage.total_percent)
    }
}

/// Extrai e anexa o ícone PNG do aplicativo para cada processo em execução.
/// Utiliza o cache compartilhado em `app_icons` para evitar reprocessamento GDI.
fn attach_process_icons(processes: &mut [TopProcess]) {
    #[cfg(windows)]
    {
        for process in processes.iter_mut() {
            if process.icon.is_some() {
                continue;
            }
            if let Some(path_str) = &process.path {
                let path = std::path::Path::new(path_str);
                if let Some(icon) = crate::app_icons::icon_for_path(path) {
                    process.icon = Some(icon);
                    continue;
                }
            }
            // Pseudo-processo: usa o executável que de fato o representa
            // (ex.: wsl.exe para vmmemWSL) ou fica com o glifo do frontend.
            if let Some(known) = crate::process_identity::known_process(&process.name) {
                process.icon = known
                    .icon_source
                    .and_then(crate::app_icons::icon_for_command);
                continue;
            }
            let exe_name = if process.name.to_lowercase().ends_with(".exe") {
                process.name.clone()
            } else {
                format!("{}.exe", process.name)
            };
            process.icon = crate::app_icons::icon_for_command(&exe_name);
        }
    }

    // Linux: entrada .desktop + tema de ícones; macOS ainda sem extração.
    #[cfg(unix)]
    {
        for process in processes.iter_mut() {
            if process.icon.is_none() {
                process.icon = crate::app_icons::icon_for_process(
                    process.id,
                    process.path.as_deref(),
                    &process.name,
                );
            }
        }
    }
}

/// Completa identidade e ícone de um recorte pequeno (ex.: painel por recurso)
/// sem rodar a varredura de ícones em todos os processos do sistema.
pub(crate) fn enrich_processes(processes: &mut [TopProcess]) {
    crate::process_identity::enrich(processes);
    attach_process_icons(processes);
}

fn member_ids(process: &TopProcess) -> Vec<u32> {
    if process.process_ids.is_empty() {
        vec![process.id]
    } else {
        process.process_ids.clone()
    }
}

/// Agrega os percentuais medidos de cada PID membro do grupo. Se nenhum membro
/// teve CPU medida, o grupo fica indisponível; GPU indisponível é propagada
/// quando o driver não expõe contadores.
fn aggregate_usage(
    process_ids: &[u32],
    cpu: &HashMap<u32, f64>,
    gpu: Option<&HashMap<u32, f64>>,
) -> (Option<f64>, Option<f64>) {
    let mut cpu_total = 0.0;
    let mut cpu_measured = false;
    let mut gpu_total = 0.0;
    for pid in process_ids {
        if let Some(value) = cpu.get(pid) {
            cpu_total += value;
            cpu_measured = true;
        }
        if let Some(map) = gpu {
            if let Some(value) = map.get(pid) {
                gpu_total += value;
            }
        }
    }

    (
        cpu_measured.then(|| crate::process_usage::round_usage(cpu_total)),
        gpu.map(|_| crate::process_usage::round_usage(gpu_total)),
    )
}

pub fn parse_overview(payload: &str, sampled_at_unix_ms: u64) -> Result<SystemOverview, String> {
    parse_overview_detailed(payload, sampled_at_unix_ms).map_err(|failure| {
        format!(
            "{}: {}",
            failure.message,
            failure.detail.unwrap_or_default()
        )
    })
}

/// Igual a `parse_overview`, mas a falha carrega o erro do serde e o trecho do
/// JSON onde ele ocorreu, para o log de auditoria apontar o dado culpado.
fn parse_overview_detailed(
    payload: &str,
    sampled_at_unix_ms: u64,
) -> Result<SystemOverview, crate::debug::Failure> {
    // O ConvertTo-Json do Windows PowerShell 5.1 não escapa todos os
    // caracteres de controle: metadados de executável (ex.: FileDescription do
    // Battle.net com BEL 0x07) saem crus e o serde rejeita o JSON inteiro,
    // derrubando a telemetria. Espaço é válido dentro e fora de strings JSON.
    let sanitized: String = payload
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let raw: RawSystemOverview = serde_json::from_str(&sanitized).map_err(|e| {
        let offset = byte_offset_of(&sanitized, e.line(), e.column());
        crate::debug::Failure::new("Não foi possível interpretar o resumo do Windows")
            .stage("parse")
            .detail(format!("{e} (payload com {} bytes)", payload.len()))
            .context(crate::debug::context_window(&sanitized, offset, 80))
    })?;
    Ok(SystemOverview {
        cpu_percent: raw.cpu_percent,
        gpu_percent: None,
        memory_used_gb: raw.memory_used_gb,
        memory_total_gb: raw.memory_total_gb,
        disk_used_gb: raw.disk_used_gb,
        disk_total_gb: raw.disk_total_gb,
        startup_item_count: raw.startup_item_count,
        top_processes: raw.top_processes.into_iter().take(25).collect(),
        sampled_at_unix_ms,
        source: "Windows CIM + Process API".to_owned(),
    })
}

/// Converte a posição (linha, coluna) do serde_json — ambas a partir de 1 —
/// em deslocamento de bytes no texto.
fn byte_offset_of(text: &str, line: usize, column: usize) -> usize {
    let line_start: usize = text
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum();
    (line_start + column.saturating_sub(1)).min(text.len())
}

#[cfg(windows)]
mod win32 {
    use std::sync::Mutex;
    use std::time::Duration;

    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct FileTime {
        low_date_time: u32,
        high_date_time: u32,
    }

    extern "system" {
        fn GlobalMemoryStatusEx(stat: *mut MemoryStatusEx) -> i32;
        fn GetDiskFreeSpaceExW(
            directory_name: *const u16,
            free_bytes_available: *mut u64,
            total_number_of_bytes: *mut u64,
            total_number_of_free_bytes: *mut u64,
        ) -> i32;
        fn GetSystemTimes(
            idle_time: *mut FileTime,
            kernel_time: *mut FileTime,
            user_time: *mut FileTime,
        ) -> i32;
    }

    fn file_time_to_u64(ft: FileTime) -> u64 {
        ((ft.high_date_time as u64) << 32) | (ft.low_date_time as u64)
    }

    struct CpuTimes {
        idle: u64,
        kernel: u64,
        user: u64,
    }

    static LAST_CPU: Mutex<Option<CpuTimes>> = Mutex::new(None);
    /// Intervalo entre as duas amostras da primeira leitura de CPU (ver
    /// `read_cpu_percent`). Curto o bastante para não pesar na coleta e longo
    /// o bastante para o delta não zerar.
    const PRIME_SAMPLE_MS: u64 = 120;

    fn read_cpu_times() -> Option<CpuTimes> {
        let mut idle = FileTime {
            low_date_time: 0,
            high_date_time: 0,
        };
        let mut kernel = FileTime {
            low_date_time: 0,
            high_date_time: 0,
        };
        let mut user = FileTime {
            low_date_time: 0,
            high_date_time: 0,
        };

        let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
        if ok == 0 {
            return None;
        }

        let idle_u = file_time_to_u64(idle);
        let kernel_u = file_time_to_u64(kernel);
        let user_u = file_time_to_u64(user);

        Some(CpuTimes {
            idle: idle_u,
            kernel: kernel_u,
            user: user_u,
        })
    }

    pub fn read_cpu_percent() -> Option<f64> {
        let mut guard = LAST_CPU.lock().ok()?;
        if guard.is_none() {
            // Primeira leitura do processo: semeia a amostra e espera um
            // intervalo curto para devolver um delta real. Antes o script do
            // PowerShell trazia `Win32_Processor.LoadPercentage` só para este
            // primeiro número, ao custo de ~1 s em toda coleta (#136).
            *guard = Some(read_cpu_times()?);
            std::thread::sleep(Duration::from_millis(PRIME_SAMPLE_MS));
        }
        let current = read_cpu_times()?;
        let prev = guard.as_ref()?;
        let pct = cpu_percent_between(prev, &current);
        *guard = Some(current);
        pct
    }

    /// Uso de CPU (0–100 %) entre duas amostras de `GetSystemTimes`. O tempo de
    /// kernel já inclui o ocioso, então o total é kernel + user. `None` quando
    /// não correu tempo de CPU entre as amostras.
    fn cpu_percent_between(prev: &CpuTimes, current: &CpuTimes) -> Option<f64> {
        let idle_diff = current.idle.saturating_sub(prev.idle);
        let kernel_diff = current.kernel.saturating_sub(prev.kernel);
        let user_diff = current.user.saturating_sub(prev.user);
        let total = kernel_diff + user_diff;
        if total == 0 {
            return None;
        }
        let busy = total.saturating_sub(idle_diff);
        let pct = (busy as f64 / total as f64) * 100.0;
        Some((pct * 10.0).round() / 10.0)
    }

    pub fn read_memory_gb() -> Option<(f64, f64)> {
        let mut stat = MemoryStatusEx {
            length: std::mem::size_of::<MemoryStatusEx>() as u32,
            memory_load: 0,
            total_phys: 0,
            avail_phys: 0,
            total_page_file: 0,
            avail_page_file: 0,
            total_virtual: 0,
            avail_virtual: 0,
            avail_extended_virtual: 0,
        };
        if unsafe { GlobalMemoryStatusEx(&mut stat) } == 0 {
            return None;
        }
        let gb = 1024.0 * 1024.0 * 1024.0;
        let total = (stat.total_phys as f64 / gb * 10.0).round() / 10.0;
        let used =
            (stat.total_phys.saturating_sub(stat.avail_phys) as f64 / gb * 10.0).round() / 10.0;
        Some((used, total))
    }

    pub fn read_disk_c_gb() -> Option<(f64, f64)> {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;

        let path: Vec<u16> = OsStr::new("C:\\")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free_avail: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free: u64 = 0;

        if unsafe {
            GetDiskFreeSpaceExW(
                path.as_ptr(),
                &mut free_avail,
                &mut total_bytes,
                &mut total_free,
            )
        } == 0
        {
            return None;
        }
        let gb = 1024.0 * 1024.0 * 1024.0;
        let total = (total_bytes as f64 / gb * 10.0).round() / 10.0;
        let used = (total_bytes.saturating_sub(total_free) as f64 / gb * 10.0).round() / 10.0;
        Some((used, total))
    }
    #[cfg(test)]
    mod tests {
        use super::*;

        fn times(idle: u64, kernel: u64, user: u64) -> CpuTimes {
            CpuTimes { idle, kernel, user }
        }

        #[test]
        fn delta_de_cpu_ignora_amostras_sem_tempo_corrido() {
            // Sem tempo de CPU entre as amostras não há leitura honesta.
            assert_eq!(
                cpu_percent_between(&times(10, 20, 30), &times(10, 20, 30)),
                None
            );
        }

        #[test]
        fn delta_de_cpu_desconta_o_ocioso_do_total() {
            // kernel + user = 200, ocioso = 100 → 50 % de uso.
            assert_eq!(
                cpu_percent_between(&times(0, 0, 0), &times(100, 100, 100)),
                Some(50.0)
            );
            // Máquina parada: 100 % ocioso vira 0 %, não None.
            assert_eq!(
                cpu_percent_between(&times(0, 0, 0), &times(100, 100, 0)),
                Some(0.0)
            );
        }

        #[test]
        fn primeira_leitura_devolve_amostra_em_vez_de_none() {
            // Regressão do #136: a primeira leitura devolvia None e o script do
            // PowerShell consultava `Win32_Processor.LoadPercentage` (~1 s por
            // coleta) só para cobrir esse primeiro número.
            let pct = read_cpu_percent().expect("amostra de CPU");
            assert!((0.0..=100.0).contains(&pct), "{pct}");
        }
    }
}

fn fresh_from_cache() -> Option<SystemOverview> {
    let cached_data = {
        let guard = CACHE.lock().ok()?;
        let cached = guard.as_ref()?;
        if cached.last_fetched.elapsed() >= CACHE_TTL {
            return None;
        }
        cached.data.clone()
    };

    #[cfg(windows)]
    {
        let mut fresh = cached_data;
        if let Some(cpu) = win32::read_cpu_percent() {
            fresh.cpu_percent = Some(cpu);
        }
        if let Some((used, total)) = win32::read_memory_gb() {
            fresh.memory_used_gb = Some(used);
            fresh.memory_total_gb = Some(total);
        }
        if let Ok(ms) = now_unix_ms() {
            fresh.sampled_at_unix_ms = ms;
        }
        // Uso por processo é uma janela de delta: recalcular a cada
        // entrega mantém CPU/GPU atuais mesmo vindo do cache.
        fresh.gpu_percent = attach_usage_metrics(&mut fresh.top_processes);
        attach_process_icons(&mut fresh.top_processes);
        Some(fresh)
    }
    #[cfg(unix)]
    {
        let mut fresh = cached_data;
        if let Some(cpu) = unix::read_cpu_percent() {
            fresh.cpu_percent = Some(cpu);
        }
        if let Some((used, total)) = unix::read_memory_gb() {
            fresh.memory_used_gb = Some(used);
            fresh.memory_total_gb = Some(total);
        }
        if let Ok(ms) = now_unix_ms() {
            fresh.sampled_at_unix_ms = ms;
        }
        fresh.gpu_percent = attach_usage_metrics(&mut fresh.top_processes);
        attach_process_icons(&mut fresh.top_processes);
        Some(fresh)
    }
    #[cfg(not(any(windows, unix)))]
    {
        Some(cached_data)
    }
}

pub fn get_system_overview_sync() -> Result<SystemOverview, String> {
    if let Some(fresh) = fresh_from_cache() {
        return Ok(fresh);
    }

    // Serializa coletas frias/expiradas para que chamadas simultâneas no
    // arranque reaproveitem o resultado da primeira em vez de multiplicar
    // o trabalho de subprocessos e varredura de processos.
    let _collect_guard = COLLECT_LOCK.lock().ok();
    if let Some(fresh) = fresh_from_cache() {
        return Ok(fresh);
    }

    let started = Instant::now();
    let result = (|| -> Result<SystemOverview, crate::debug::Failure> {
        #[cfg(windows)]
        {
            use crate::debug::Failure;
            let output = crate::process::hidden_command("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", OVERVIEW_SCRIPT])
                .output()
                .map_err(|e| {
                    Failure::new("Não foi possível iniciar a coleta do Windows")
                        .stage("spawn")
                        .detail(e.to_string())
                })?;

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(Failure::new("A coleta do Windows falhou")
                    .stage("exit_status")
                    .detail(format!("PowerShell saiu com {}", output.status))
                    .context(stderr.trim().to_owned()));
            }

            let stdout = std::str::from_utf8(&output.stdout).map_err(|e| {
                Failure::new("A coleta retornou texto inválido")
                    .stage("utf8")
                    .detail(e.to_string())
            })?;
            let sampled_at = now_unix_ms().map_err(|e| {
                Failure::new("Relógio do sistema inválido")
                    .stage("clock")
                    .detail(e)
            })?;
            let mut overview = parse_overview_detailed(stdout.trim(), sampled_at)?;

            // Aplica leituras Win32 de precisão instantânea para CPU, RAM e Disco se disponíveis
            if let Some(cpu) = win32::read_cpu_percent() {
                overview.cpu_percent = Some(cpu);
            }
            if let Some((used, total)) = win32::read_memory_gb() {
                overview.memory_used_gb = Some(used);
                overview.memory_total_gb = Some(total);
            }
            if let Some((used, total)) = win32::read_disk_c_gb() {
                overview.disk_used_gb = Some(used);
                overview.disk_total_gb = Some(total);
            }
            // O card e o módulo usam o mesmo inventário cacheado (TTL de 10s),
            // evitando que o resumo mostre zero enquanto a tela detalhada mostra itens.
            if let Ok(items) = crate::startup_inventory::list_startup_items() {
                overview.startup_item_count = items.len() as u32;
            }

            crate::process_identity::enrich(&mut overview.top_processes);
            overview.gpu_percent = attach_usage_metrics(&mut overview.top_processes);
            attach_process_icons(&mut overview.top_processes);

            Ok(overview)
        }
        #[cfg(unix)]
        {
            use crate::debug::Failure;
            let sampled_at = now_unix_ms().map_err(|e| {
                Failure::new("Relógio do sistema inválido")
                    .stage("clock")
                    .detail(e)
            })?;
            let top_processes = unix::collect_top_processes().map_err(|e| {
                Failure::new("Não foi possível listar os processos")
                    .stage("processes")
                    .detail(e)
            })?;
            let memory = unix::read_memory_gb();
            let disk = unix::read_root_disk_gb();
            let mut overview = SystemOverview {
                cpu_percent: unix::read_cpu_percent(),
                gpu_percent: None,
                memory_used_gb: memory.map(|(used, _)| used),
                memory_total_gb: memory.map(|(_, total)| total),
                disk_used_gb: disk.map(|(used, _)| used),
                disk_total_gb: disk.map(|(_, total)| total),
                startup_item_count: 0,
                top_processes,
                sampled_at_unix_ms: sampled_at,
                source: UNIX_SOURCE.to_owned(),
            };
            if let Ok(items) = crate::startup_inventory::list_startup_items() {
                overview.startup_item_count = items.len() as u32;
            }

            crate::process_identity::enrich(&mut overview.top_processes);
            overview.gpu_percent = attach_usage_metrics(&mut overview.top_processes);
            attach_process_icons(&mut overview.top_processes);

            Ok(overview)
        }
        #[cfg(not(any(windows, unix)))]
        {
            Err(crate::debug::Failure::new(
                "A coleta de telemetria não é compatível com este sistema operacional.",
            )
            .stage("platform"))
        }
    })();

    let elapsed = started.elapsed().as_millis();
    match result {
        Ok(overview) => {
            CONSECUTIVE_FAILURES.store(0, Ordering::Relaxed);
            if let Ok(mut guard) = CACHE.lock() {
                *guard = Some(OverviewCache {
                    data: overview.clone(),
                    last_fetched: Instant::now(),
                });
            }
            crate::debug::record("system_overview", elapsed, Ok(()));
            Ok(overview)
        }
        Err(mut failure) => {
            // Sem coleta bem-sucedida não há cache: a tela fica em
            // "Telemetria indisponível" até a causa sumir. O contador mostra
            // se a falha é pontual ou permanente.
            let streak = CONSECUTIVE_FAILURES.fetch_add(1, Ordering::Relaxed) + 1;
            let user_message = failure.message.clone();
            failure.message = format!("Falha na coleta · {user_message} · {streak}ª seguida");
            crate::debug::record_failure("system_overview", elapsed, failure);
            Err(user_message)
        }
    }
}

/// Ícone de um executável sob demanda: o chamador guarda o cache por caminho e
/// só pede as entradas que ainda não tem.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProcessIcon {
    pub path: String,
    pub icon: Option<String>,
}

/// Teto de caminhos por chamada: o comando é chamável pelo frontend e o custo
/// de extrair ícone é GDI, então o tamanho do lote não pode vir da entrada.
const MAX_ICON_PATHS: usize = 64;

/// Recorta o ranking e decide quem leva ícone no payload desta chamada.
///
/// O cache do backend continua com os 25 processos: recorte e remoção dos PNGs
/// acontecem só na cópia devolvida ao chamador. `include_icons = false` é o modo
/// de polling — o frontend mantém um cache por caminho e pede `get_process_icons`
/// só para executáveis novos. Processo sem caminho (pseudo-processo como
/// `kernel`/`vmmemWSL`) mantém o ícone: não há chave para reidratá-lo e o glifo
/// do frontend seria regressão visual.
fn prepare_overview(
    mut overview: SystemOverview,
    limit: Option<usize>,
    include_icons: bool,
) -> SystemOverview {
    if let Some(limit) = limit {
        overview.top_processes.truncate(limit);
    }
    if !include_icons {
        for process in overview.top_processes.iter_mut() {
            if process.path.is_some() {
                process.icon = None;
            }
        }
    }
    overview
}

fn process_icons_sync(paths: Vec<String>) -> Vec<ProcessIcon> {
    paths
        .into_iter()
        .take(MAX_ICON_PATHS)
        .map(|path| {
            let icon = crate::app_icons::icon_for_path(std::path::Path::new(&path));
            ProcessIcon { path, icon }
        })
        .collect()
}

/// Ícones sob demanda para o cache do frontend, na mesma ordem dos caminhos
/// pedidos. Caminho inexistente devolve `icon: None` (nunca ícone fictício).
#[tauri::command]
pub async fn get_process_icons(paths: Vec<String>) -> Result<Vec<ProcessIcon>, String> {
    tauri::async_runtime::spawn_blocking(move || process_icons_sync(paths))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_system_overview(
    top_processes: Option<usize>,
    include_icons: Option<bool>,
) -> Result<SystemOverview, String> {
    let include_icons = include_icons.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(get_system_overview_sync)
        .await
        .map_err(|e| e.to_string())?
        .map(|overview| prepare_overview(overview, top_processes, include_icons))
}

#[tauri::command]
pub async fn terminate_process(id: u32) -> Result<(), String> {
    let started = Instant::now();
    let result = tauri::async_runtime::spawn_blocking(move || terminate_process_sync(id))
        .await
        .map_err(|e| e.to_string())?;
    crate::debug::record_result(
        "terminate_process",
        started.elapsed().as_millis(),
        &result,
        "Ação recusada ou falhou",
    );
    result
}

fn terminate_process_sync(id: u32) -> Result<(), String> {
    if id == 0 || id == std::process::id() {
        return Err("O Pulse não pode encerrar este processo.".to_owned());
    }

    // O painel por recurso mostra processos que podem não estar entre os 25
    // maiores em memória do panorama. Consulta primeiro a coleta recente do
    // próprio painel e só então a coleta completa (que é mais cara).
    let process = match crate::resource_usage::find_group(id) {
        Some(process) => process,
        None => get_system_overview_sync()?
            .top_processes
            .into_iter()
            .find(|process| process.id == id)
            .ok_or_else(|| "O processo não pertence mais à coleta atual.".to_owned())?,
    };
    let process_ids = if process.process_ids.is_empty() {
        vec![process.id]
    } else {
        process.process_ids.clone()
    };

    if process_ids
        .iter()
        .any(|process_id| *process_id == 0 || *process_id == std::process::id())
    {
        return Err("O Pulse não pode encerrar este processo.".to_owned());
    }

    #[cfg(windows)]
    {
        let display_name = process.display_name.as_deref().unwrap_or(&process.name);

        if is_wsl_host_process(&process.name) {
            let output = crate::process::hidden_command("wsl.exe")
                .arg("--shutdown")
                .output()
                .map_err(|error| {
                    format!("Não foi possível solicitar o desligamento do WSL: {error}")
                })?;

            if !output.status.success() {
                return Err(command_failure_detail(
                    &output,
                    "O WSL não permitiu desligar a máquina virtual.",
                ));
            }
        } else {
            let mut graceful_args = vec!["/PID".to_owned()];
            for (index, process_id) in process_ids.iter().enumerate() {
                if index > 0 {
                    graceful_args.push("/PID".to_owned());
                }
                graceful_args.push(process_id.to_string());
            }
            let graceful = crate::process::hidden_command("taskkill.exe")
                .args(&graceful_args)
                .output()
                .map_err(|error| format!("Não foi possível solicitar o encerramento: {error}"))?;

            if !graceful.status.success() {
                if !requires_forced_termination(&graceful.stderr) {
                    return Err(command_failure_detail(
                        &graceful,
                        &format!("O Windows não permitiu encerrar {display_name}."),
                    ));
                }

                let mut forced_args = vec!["/F".to_owned()];
                forced_args.extend(graceful_args.iter().cloned());
                let forced = crate::process::hidden_command("taskkill.exe")
                    .args(&forced_args)
                    .output()
                    .map_err(|error| format!("Não foi possível forçar o encerramento: {error}"))?;

                if !forced.status.success() {
                    return Err(command_failure_detail(
                        &forced,
                        &format!("O Windows não permitiu encerrar {display_name}."),
                    ));
                }
            }
        }

        if let Ok(mut guard) = CACHE.lock() {
            *guard = None;
        }
        crate::resource_usage::invalidate();
        Ok(())
    }

    #[cfg(unix)]
    {
        let display_name = process.display_name.as_deref().unwrap_or(&process.name);
        signal_group(&process_ids, display_name)?;
        if let Ok(mut guard) = CACHE.lock() {
            *guard = None;
        }
        crate::resource_usage::invalidate();
        Ok(())
    }

    #[cfg(not(any(windows, unix)))]
    Err(format!(
        "Encerramento de processos não é compatível com este sistema (PID {}).",
        process_ids[0]
    ))
}

#[cfg(target_os = "linux")]
const UNIX_SOURCE: &str = "Linux /proc + sysinfo";
#[cfg(all(unix, not(target_os = "linux")))]
const UNIX_SOURCE: &str = "macOS sysinfo";

/// Envia SIGTERM (encerramento educado, equivalente ao `taskkill` sem `/F`)
/// a cada membro do grupo. Não escala para SIGKILL: no Windows o Pulse só
/// força quando o próprio sistema declara que o processo não aceita o pedido
/// educado, e o Linux não tem esse sinal. Quem decide permissão é o kernel:
/// processo de outro usuário devolve o EPERM real.
#[cfg(unix)]
fn signal_group(process_ids: &[u32], display_name: &str) -> Result<(), String> {
    // PID 1 é o init; PID acima de i32::MAX viraria negativo em `kill(2)` e
    // atingiria um grupo de processos inteiro.
    if process_ids
        .iter()
        .any(|pid| *pid <= 1 || *pid > i32::MAX as u32)
    {
        return Err("O Pulse não pode encerrar este processo.".to_owned());
    }

    let mut delivered = 0usize;
    let mut denied: Option<u32> = None;
    for &pid in process_ids {
        // SAFETY: `kill` só lê os argumentos; o PID foi validado como positivo.
        let rc = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        if rc == 0 {
            delivered += 1;
            continue;
        }
        let error = std::io::Error::last_os_error();
        match error.raw_os_error() {
            // Encerrou sozinho entre a coleta e o pedido.
            Some(libc::ESRCH) => {}
            Some(libc::EPERM) => {
                denied.get_or_insert(pid);
            }
            _ => {
                return Err(format!(
                    "Não foi possível encerrar {display_name} (PID {pid}): {error}"
                ))
            }
        }
    }

    if let Some(pid) = denied {
        let partial = match delivered {
            0 => String::new(),
            1 => " 1 processo do grupo recebeu o pedido.".to_string(),
            outros => format!(" {outros} processos do grupo receberam o pedido."),
        };
        return Err(format!(
            "Permissão negada para encerrar {display_name} (PID {pid}): o processo pertence a outro usuário ou é protegido pelo sistema (EPERM).{partial}"
        ));
    }
    if delivered == 0 {
        return Err(format!("{display_name} já não estava em execução."));
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn is_wsl_host_process(name: &str) -> bool {
    name.trim_end_matches(".exe")
        .eq_ignore_ascii_case("vmmemWSL")
}

#[cfg(any(windows, test))]
fn requires_forced_termination(stderr: &[u8]) -> bool {
    let detail = String::from_utf8_lossy(stderr).to_lowercase();
    detail.contains("can only be terminated forcefully")
        || detail.contains("só pode ser encerrado à força")
        || detail.contains("só pode ser terminado à força")
        || detail.contains("somente pode ser encerrado à força")
        || detail.contains("somente pode ser terminado à força")
}

#[cfg(windows)]
fn command_failure_detail(output: &std::process::Output, fallback: &str) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if stderr.is_empty() {
        fallback.to_owned()
    } else {
        stderr
    }
}

#[cfg(test)]
mod tests {
    use super::{
        aggregate_usage, is_wsl_host_process, parse_overview, prepare_overview, process_icons_sync,
        requires_forced_termination, terminate_process_sync, SystemOverview, TopProcess,
        MAX_ICON_PATHS, OVERVIEW_SCRIPT,
    };
    use std::collections::HashMap;

    fn overview_de_teste(processos: usize) -> SystemOverview {
        SystemOverview {
            cpu_percent: None,
            gpu_percent: None,
            memory_used_gb: None,
            memory_total_gb: None,
            disk_used_gb: None,
            disk_total_gb: None,
            startup_item_count: 0,
            top_processes: (0..processos)
                .map(|indice| TopProcess {
                    name: format!("app{indice}.exe"),
                    id: indice as u32,
                    memory_mb: indice as f64,
                    process_ids: vec![indice as u32],
                    process_count: 1,
                    display_name: None,
                    publisher: None,
                    cpu_percent: None,
                    gpu_percent: None,
                    icon: Some("data:image/png;base64,AAAA".to_owned()),
                    path: None,
                    system_kind: None,
                    user: None,
                })
                .collect(),
            sampled_at_unix_ms: 0,
            source: "teste".to_owned(),
        }
    }

    /// O recorte existe só para a cópia entregue ao chamador: o cache mantém o
    /// ranking completo e a lista original não pode ser mutilada.
    #[test]
    fn trim_recorta_apenas_a_visao_entregue() {
        let completo = overview_de_teste(25);
        let recortado = prepare_overview(completo.clone(), Some(5), true);
        assert_eq!(recortado.top_processes.len(), 5);
        assert_eq!(completo.top_processes.len(), 25);
        assert_eq!(
            prepare_overview(completo, None, true).top_processes.len(),
            25
        );
    }

    /// Modo de polling: sem PNG para quem tem caminho (reidratável pelo front),
    /// com PNG para pseudo-processo (sem chave) — e o cache fica intacto.
    #[test]
    fn polling_mode_drops_icons_only_for_path_backed_processes() {
        let mut completo = overview_de_teste(3);
        for (indice, process) in completo.top_processes.iter_mut().enumerate() {
            if indice != 1 {
                process.path = Some(format!("C:\\app{indice}.exe"));
            }
        }
        completo.top_processes[1].icon = Some("data:image/png;base64,BBB".to_owned());

        let magro = prepare_overview(completo.clone(), None, false);
        assert_eq!(magro.top_processes[0].icon, None);
        assert_eq!(
            magro.top_processes[1].icon.as_deref(),
            Some("data:image/png;base64,BBB")
        );
        assert_eq!(magro.top_processes[2].icon, None);
        assert!(completo.top_processes.iter().all(|p| p.icon.is_some()));

        let cheio = prepare_overview(completo, None, true);
        assert!(cheio.top_processes.iter().all(|p| p.icon.is_some()));
    }

    /// O ganho é o payload: cada ícone custa ~1,8 kB de base64 no ciclo.
    #[test]
    fn polling_payload_drops_every_icon_byte() {
        let png = format!("data:image/png;base64,{}", "A".repeat(1826));
        let mut completo = overview_de_teste(5);
        for process in completo.top_processes.iter_mut() {
            process.path = Some(format!("C:\\app{}.exe", process.id));
            process.icon = Some(png.clone());
        }
        let cheio =
            serde_json::to_string(&prepare_overview(completo.clone(), Some(5), true)).unwrap();
        let magro = serde_json::to_string(&prepare_overview(completo, Some(5), false)).unwrap();
        assert!(
            cheio.len() > magro.len() + 5 * 1800,
            "cheio {} magro {}",
            cheio.len(),
            magro.len()
        );
    }

    /// Lote de ícones: caminho inexistente devolve `None` (nunca ícone
    /// fictício) e a entrada não define o tamanho do lote.
    #[test]
    fn process_icons_sync_bounds_the_batch_and_never_invents_icons() {
        let pedidos: Vec<String> = (0..(MAX_ICON_PATHS + 6))
            .map(|indice| format!("C:\\pulse-probe\\nao-existe-{indice}.exe"))
            .collect();
        let icones = process_icons_sync(pedidos.clone());
        assert_eq!(icones.len(), MAX_ICON_PATHS);
        assert!(icones.iter().all(|entrada| entrada.icon.is_none()));
        assert_eq!(icones[0].path, pedidos[0]);
    }

    #[test]
    fn process_termination_rejects_invalid_and_own_pid() {
        assert!(terminate_process_sync(0).is_err());
        assert!(terminate_process_sync(std::process::id()).is_err());
    }

    #[test]
    fn recognizes_only_the_wsl_virtual_machine_host() {
        assert!(is_wsl_host_process("vmmemWSL"));
        assert!(is_wsl_host_process("VMMEMWSL.exe"));
        assert!(!is_wsl_host_process("vmmem"));
        assert!(!is_wsl_host_process("wsl"));
    }

    #[test]
    fn forces_only_when_windows_explicitly_requires_it() {
        assert!(requires_forced_termination(
            b"This process can only be terminated forcefully (with /F option)."
        ));
        assert!(requires_forced_termination(
            "Este processo só pode ser encerrado à força.".as_bytes()
        ));
        assert!(!requires_forced_termination(b"Access is denied."));
    }

    #[test]
    fn overview_is_capped_at_twenty_five_processes() {
        let processes = (0..26)
            .map(|i| format!(r#"{{"name":"p{i}","id":{i},"memoryMb":1.0}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let payload = format!(
            r#"{{"cpuPercent":1,"memoryUsedGb":1,"memoryTotalGb":2,"diskUsedGb":3,"diskTotalGb":4,"startupItemCount":0,"topProcesses":[{processes}]}}"#
        );
        assert_eq!(
            parse_overview(&payload, 123).unwrap().top_processes.len(),
            25
        );
    }

    #[test]
    fn parse_failure_points_to_the_offending_payload() {
        let payload = r#"{"cpuPercent":1,"startupItemCount":0,"topProcesses":[{"name":"x","id":"nao-numero","memoryMb":1}]}"#;
        let failure = super::parse_overview_detailed(payload, 1).unwrap_err();
        assert_eq!(failure.stage.as_deref(), Some("parse"));
        assert!(failure.detail.unwrap().contains("column"));
        assert!(failure.context.unwrap().contains("nao-numero"));
    }

    #[test]
    fn overview_tolerates_raw_control_characters_in_metadata() {
        // Reproduz a saída real do PowerShell 5.1 com BEL cru no FileDescription.
        let payload = "{\"cpuPercent\":1,\"startupItemCount\":0,\"topProcesses\":[{\"name\":\"Battle.net\",\"id\":8784,\"memoryMb\":149.4,\"displayName\":\"Battle\u{7}net\",\"publisher\":\"Blizzard\tEntertainment\"}]}";
        let process = &parse_overview(payload, 123).unwrap().top_processes[0];
        assert_eq!(process.display_name.as_deref(), Some("Battle net"));
        assert_eq!(process.publisher.as_deref(), Some("Blizzard Entertainment"));
    }

    #[test]
    fn overview_preserves_optional_process_identity() {
        let payload = r#"{"cpuPercent":1,"memoryUsedGb":1,"memoryTotalGb":2,"diskUsedGb":3,"diskTotalGb":4,"startupItemCount":2,"topProcesses":[{"name":"code","id":42,"memoryMb":512.0,"displayName":"Visual Studio Code","publisher":"Microsoft Corporation"}]}"#;
        let process = &parse_overview(payload, 123).unwrap().top_processes[0];
        assert_eq!(process.display_name.as_deref(), Some("Visual Studio Code"));
        assert_eq!(process.publisher.as_deref(), Some("Microsoft Corporation"));
    }

    #[test]
    fn overview_preserves_grouped_process_members() {
        let payload = r#"{"cpuPercent":1,"memoryUsedGb":1,"memoryTotalGb":2,"diskUsedGb":3,"diskTotalGb":4,"startupItemCount":0,"topProcesses":[{"name":"codex","id":42,"processIds":[42,43,44],"processCount":3,"memoryMb":1200.0}]}"#;
        let process = &parse_overview(payload, 123).unwrap().top_processes[0];
        assert_eq!(process.process_ids, vec![42, 43, 44]);
        assert_eq!(process.process_count, 3);
    }

    #[test]
    fn overview_preserves_group_usage_metrics() {
        let payload = r#"{"cpuPercent":1,"memoryUsedGb":1,"memoryTotalGb":2,"diskUsedGb":3,"diskTotalGb":4,"startupItemCount":0,"topProcesses":[{"name":"chrome","id":42,"processIds":[42,43],"processCount":2,"memoryMb":900.0,"cpuPercent":12.5,"gpuPercent":3.2}]}"#;
        let process = &parse_overview(payload, 123).unwrap().top_processes[0];
        assert_eq!(process.cpu_percent, Some(12.5));
        assert_eq!(process.gpu_percent, Some(3.2));
    }

    #[test]
    fn overview_marks_missing_group_usage_as_unavailable() {
        let payload = r#"{"cpuPercent":1,"memoryUsedGb":1,"memoryTotalGb":2,"diskUsedGb":3,"diskTotalGb":4,"startupItemCount":0,"topProcesses":[{"name":"chrome","id":42,"memoryMb":900.0}]}"#;
        let process = &parse_overview(payload, 123).unwrap().top_processes[0];
        assert_eq!(process.cpu_percent, None);
        assert_eq!(process.gpu_percent, None);
    }

    #[test]
    fn aggregates_usage_across_group_members() {
        let mut cpu = HashMap::new();
        cpu.insert(1u32, 4.25);
        cpu.insert(2u32, 2.04);
        // 3 está ausente: grupo parcialmente medido ainda soma o que existe.
        let mut gpu = HashMap::new();
        gpu.insert(3u32, 7.5);

        let (cpu_percent, gpu_percent) = aggregate_usage(&[1, 2, 3], &cpu, Some(&gpu));
        assert_eq!(cpu_percent, Some(6.3));
        assert_eq!(gpu_percent, Some(7.5));
    }

    #[test]
    fn unavailable_usage_never_becomes_zero() {
        let cpu = HashMap::new();
        let (cpu_percent, gpu_percent) = aggregate_usage(&[1], &cpu, None);
        assert_eq!(cpu_percent, None);
        assert_eq!(gpu_percent, None);

        // GPU medida sem uso real do grupo é zero legítimo.
        let mut cpu_measured = HashMap::new();
        cpu_measured.insert(1u32, 0.0);
        let (cpu_zero, gpu_zero) = aggregate_usage(&[1], &cpu_measured, Some(&HashMap::new()));
        assert_eq!(cpu_zero, Some(0.0));
        assert_eq!(gpu_zero, Some(0.0));
    }

    #[test]
    fn overview_script_nao_consulta_cim_do_processador() {
        // `Win32_Processor.LoadPercentage` custava ~1 s em cada coleta (~metade
        // do script) e era descartado pela leitura Win32 de delta em Rust (#136).
        assert!(!OVERVIEW_SCRIPT.contains("Get-CimInstance Win32_Processor"));
        // Guarda contra falso limpo: o CIM dos processos continua sendo usado
        // (é ele que dá o ParentProcessId do agrupamento WebView2).
        assert!(OVERVIEW_SCRIPT.contains("Get-CimInstance Win32_Process"));
    }

    #[test]
    fn overview_attributes_webview2_to_its_owner_process() {
        assert!(OVERVIEW_SCRIPT.contains("$parentById"));
        assert!(OVERVIEW_SCRIPT.contains("msedgewebview2"));
        assert!(OVERVIEW_SCRIPT.contains("$groupKey = $processById[$ownerId].ProcessName"));
        assert!(
            OVERVIEW_SCRIPT.contains("$_.ProcessName.ToLowerInvariant() -ne \"msedgewebview2\"")
        );
        assert!(!OVERVIEW_SCRIPT.contains("Group-Object { $_.ProcessName.ToLowerInvariant() }"));
    }

    #[test]
    fn overview_preserves_optional_process_icon_and_path() {
        let payload = r#"{"cpuPercent":1,"memoryUsedGb":1,"memoryTotalGb":2,"diskUsedGb":3,"diskTotalGb":4,"startupItemCount":0,"topProcesses":[{"name":"app","id":42,"memoryMb":100.0,"path":"C:\\app.exe","icon":"data:image/png;base64,abc"}]}"#;
        let process = &parse_overview(payload, 123).unwrap().top_processes[0];
        assert_eq!(process.path.as_deref(), Some("C:\\app.exe"));
        assert_eq!(process.icon.as_deref(), Some("data:image/png;base64,abc"));
    }

    #[test]
    fn user_field_is_omitted_when_absent() {
        let payload = r#"{"cpuPercent":1,"startupItemCount":0,"topProcesses":[{"name":"app","id":42,"memoryMb":1.0}]}"#;
        let overview = parse_overview(payload, 1).unwrap();
        let json = serde_json::to_string(&overview).unwrap();
        assert!(!json.contains("\"user\""));
    }

    #[cfg(unix)]
    #[test]
    fn signal_group_refuses_init_and_negative_pids() {
        assert!(super::signal_group(&[1], "init").is_err());
        assert!(super::signal_group(&[u32::MAX], "x").is_err());
        assert!(super::signal_group(&[0], "x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn signal_group_terminates_own_child_with_sigterm() {
        use std::os::unix::process::ExitStatusExt;
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        super::signal_group(&[child.id()], "sleep").unwrap();
        let status = child.wait().unwrap();
        assert_eq!(status.signal(), Some(libc::SIGTERM));
        // Processo já encerrado (e colhido) não é sucesso silencioso.
        assert!(super::signal_group(&[child.id()], "sleep").is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn signal_group_reports_real_eperm_for_other_users() {
        // Só faz sentido sem privilégio de root.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let error = super::signal_group(&[2], "kthreadd").unwrap_err();
        assert!(error.contains("EPERM"), "{error}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn coleta_completa_do_overview_enriquece_e_respeita_forma() {
        let overview = super::get_system_overview_sync().expect("system_overview");
        assert!(overview
            .cpu_percent
            .is_some_and(|v| (0.0..=100.0).contains(&v)));
        assert!(overview.memory_total_gb.is_some_and(|v| v > 0.0));
        assert!(overview.disk_total_gb.is_some_and(|v| v > 0.0));
        assert!(!overview.top_processes.is_empty() && overview.top_processes.len() <= 25);
        assert!(overview.top_processes.iter().any(|p| p.user.is_some()));
        assert!(overview.top_processes.iter().any(|p| p.path.is_some()));
    }
}
