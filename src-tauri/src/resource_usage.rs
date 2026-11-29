//! Ranking ao vivo de processos por recurso para os popups da Barra Superior.
//!
//! CPU e memória vêm de um coletor `sysinfo` próprio, separado do coletor do
//! panorama (`system_overview`): os dois amostram conjuntos de PIDs diferentes
//! e dividir o mesmo estado de delta produziria leituras ausentes a cada
//! alternância. GPU reutiliza a medição por PID do Desempenho.
//!
//! Rede é o único recurso sem bytes por processo no Windows sem elevação. O
//! painel ordena pelos sockets ativos de cada aplicativo (a mesma tabela
//! verificável da tela de Rede e Segurança) e declara isso na interface, em vez
//! de inventar uma taxa por processo.

use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::system_overview::TopProcess;

/// Teto de linhas do painel: o flyout é um resumo, não o Gerenciador de Tarefas.
const MAX_RANKED: usize = 10;
/// Os PIDs de um grupo só podem ser encerrados enquanto a coleta que os
/// mostrou ainda for recente (evita reaproveitamento de PID após minutos).
const GROUP_CACHE_TTL: Duration = Duration::from_secs(8);
/// Evita duas coletas completas no mesmo instante (StrictMode/re-render).
const RANKING_CACHE_TTL: Duration = Duration::from_millis(900);

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResourceProcess {
    pub name: String,
    pub id: u32,
    pub process_ids: Vec<u32>,
    pub process_count: usize,
    pub display_name: Option<String>,
    pub publisher: Option<String>,
    pub icon: Option<String>,
    pub path: Option<String>,
    pub system_kind: Option<String>,
    pub memory_mb: Option<f64>,
    pub cpu_percent: Option<f64>,
    pub gpu_percent: Option<f64>,
    pub network_connections: Option<usize>,
    pub network_external_connections: Option<usize>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResourceProcessRanking {
    pub kind: String,
    pub processes: Vec<ResourceProcess>,
    pub unavailable_reason: Option<String>,
    /// `true` na primeira coleta de CPU: ainda não existe delta para medir.
    pub measuring: bool,
    pub network_established_total: Option<usize>,
    pub network_external_total: Option<usize>,
    pub collected_at_unix_ms: u64,
}

struct Collector {
    system: System,
    /// PID → instante de início da coleta anterior.
    previous: HashMap<u32, u64>,
    refreshed_once: bool,
}

static COLLECTOR: Mutex<Option<Collector>> = Mutex::new(None);
/// Último conjunto de grupos coletado, usado para validar o encerramento.
static LAST_GROUPS: Mutex<Option<(Vec<TopProcess>, Instant)>> = Mutex::new(None);
static RANKING_CACHE: Mutex<Option<(String, ResourceProcessRanking, Instant)>> = Mutex::new(None);

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// Candidato a uma linha do painel. O `TopProcess` concentra identidade,
/// caminho e os PIDs do grupo; as métricas ficam ao lado para não alterar o
/// contrato serializado do panorama.
struct Candidate {
    process: TopProcess,
    cpu_percent: Option<f64>,
    gpu_percent: Option<f64>,
    network_connections: Option<usize>,
    network_external_connections: Option<usize>,
}

struct RawProcess {
    pid: u32,
    name: String,
    exe: Option<String>,
    memory_bytes: u64,
    cpu_percent: Option<f64>,
    parent: Option<u32>,
    user: Option<String>,
}

/// Metadados mínimos obtidos diretamente do kernel no Windows
/// (`NtQuerySystemInformation(SystemProcessInformation)`), que não exige
/// `OpenProcess` e portanto enxerga processos protegidos ou de VM (como
/// `vmmemWSL` e `Memory Compression`) sem elevação.
#[cfg(any(windows, test))]
struct KernelProcessInfo {
    name: String,
    working_set_bytes: u64,
    parent_pid: Option<u32>,
}

/// Preenche a memória ausente (`0`) nos processos vindos do `sysinfo` e
/// acrescenta processos do kernel que o `sysinfo` não listou (ex.: `vmmemWSL`).
#[cfg(any(windows, test))]
fn apply_kernel_memory_fallback(
    raw: &mut Vec<RawProcess>,
    kernel: &HashMap<u32, KernelProcessInfo>,
) {
    let mut seen: std::collections::HashSet<u32> =
        std::collections::HashSet::with_capacity(raw.len());
    for process in raw.iter_mut() {
        seen.insert(process.pid);
        if process.memory_bytes == 0 {
            if let Some(info) = kernel.get(&process.pid) {
                process.memory_bytes = info.working_set_bytes;
            }
        }
    }
    raw.retain(|process| process.memory_bytes > 0);

    for (&pid, info) in kernel {
        if pid == 0 || info.working_set_bytes == 0 || info.name.is_empty() || seen.contains(&pid) {
            continue;
        }
        raw.push(RawProcess {
            pid,
            name: info.name.clone(),
            exe: None,
            memory_bytes: info.working_set_bytes,
            cpu_percent: None,
            parent: info.parent_pid,
            user: None,
        });
    }
}

#[cfg(windows)]
fn windows_kernel_processes() -> HashMap<u32, KernelProcessInfo> {
    use std::ffi::c_void;
    use std::mem::size_of;

    const SYSTEM_PROCESS_INFORMATION_CLASS: u32 = 5;
    const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *mut u16,
    }

    // Layout idêntico a `windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESS_INFORMATION`.
    #[repr(C)]
    struct SystemProcessInformation {
        next_entry_offset: u32,
        number_of_threads: u32,
        reserved1: [u8; 48],
        image_name: UnicodeString,
        base_priority: i32,
        unique_process_id: *mut c_void,
        inherited_from_unique_process_id: *mut c_void,
        handle_count: u32,
        session_id: u32,
        reserved3: *mut c_void,
        peak_virtual_size: usize,
        virtual_size: usize,
        reserved4: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        reserved5: *mut c_void,
        quota_paged_pool_usage: usize,
        reserved6: *mut c_void,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_page_count: usize,
        reserved7: [i64; 6],
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQuerySystemInformation(
            system_information_class: u32,
            system_information: *mut c_void,
            system_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
    }

    // Buffer em `u64` garante alinhamento de 8 bytes para `SystemProcessInformation`.
    let mut buffer: Vec<u64> = vec![0; 32 * 1024];
    let mut valid_len = 0usize;

    for _ in 0..6 {
        let byte_cap = buffer.len() * size_of::<u64>();
        let Ok(byte_cap_u32) = u32::try_from(byte_cap) else {
            return HashMap::new();
        };
        let mut return_len: u32 = 0;
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESS_INFORMATION_CLASS,
                buffer.as_mut_ptr().cast::<c_void>(),
                byte_cap_u32,
                &mut return_len,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            let needed = (return_len as usize).max(byte_cap) + 64 * 1024;
            buffer.resize(needed.div_ceil(size_of::<u64>()), 0);
            continue;
        }
        if status < 0 {
            return HashMap::new();
        }
        valid_len = (return_len as usize).min(byte_cap);
        break;
    }

    if valid_len < size_of::<SystemProcessInformation>() {
        return HashMap::new();
    }

    let base_ptr = buffer.as_ptr().cast::<u8>();
    let base_addr = base_ptr as usize;
    let end_addr = base_addr.saturating_add(valid_len);
    let mut result = HashMap::new();
    let mut offset = 0usize;

    while offset + size_of::<SystemProcessInformation>() <= valid_len {
        let entry = unsafe { &*(base_ptr.add(offset).cast::<SystemProcessInformation>()) };
        let pid = entry.unique_process_id as usize as u32;
        if pid != 0 && entry.working_set_size > 0 {
            let parent = entry.inherited_from_unique_process_id as usize as u32;
            let name = {
                let bytes = entry.image_name.length as usize;
                let ptr = entry.image_name.buffer;
                let addr = ptr as usize;
                if !ptr.is_null()
                    && bytes >= 2
                    && addr >= base_addr
                    && addr.saturating_add(bytes) <= end_addr
                    && addr.is_multiple_of(std::mem::align_of::<u16>())
                {
                    let slice = unsafe { std::slice::from_raw_parts(ptr, bytes / 2) };
                    String::from_utf16_lossy(slice)
                } else {
                    String::new()
                }
            };
            result.insert(
                pid,
                KernelProcessInfo {
                    name,
                    working_set_bytes: entry.working_set_size as u64,
                    parent_pid: (parent != 0).then_some(parent),
                },
            );
        }
        if entry.next_entry_offset == 0 {
            break;
        }
        let Some(next) = offset.checked_add(entry.next_entry_offset as usize) else {
            break;
        };
        if next <= offset {
            break;
        }
        offset = next;
    }

    result
}

fn group_label(process: &RawProcess) -> String {
    process
        .exe
        .as_deref()
        .and_then(|path| path.rsplit(['\\', '/']).next())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| process.name.clone())
}

fn is_webview2(label: &str) -> bool {
    label.eq_ignore_ascii_case("msedgewebview2.exe") || label.eq_ignore_ascii_case("msedgewebview2")
}

/// WebView2 é um runtime compartilhado. Sobe pela cadeia de pais até o primeiro
/// processo que não seja outro WebView2, como o script do panorama faz, para o
/// consumo aparecer no aplicativo dono — e não em um "msedgewebview2" genérico.
fn owner_label(
    process: &RawProcess,
    labels: &HashMap<u32, String>,
    parents: &HashMap<u32, u32>,
) -> String {
    let mut label = group_label(process);
    if !is_webview2(&label) {
        return label;
    }
    let mut current = process.parent;
    let mut hops = 0usize;
    while let Some(parent) = current {
        let Some(parent_label) = labels.get(&parent) else {
            break;
        };
        if !is_webview2(parent_label) {
            label = parent_label.clone();
            break;
        }
        current = parents.get(&parent).copied();
        hops += 1;
        if hops > 64 {
            break;
        }
    }
    label
}

fn collect_candidates(kind: &str) -> Result<(Vec<Candidate>, bool, Option<String>), String> {
    let mut guard = COLLECTOR
        .lock()
        .map_err(|_| "Coletor de recursos indisponível.".to_owned())?;
    let collector = guard.get_or_insert_with(|| Collector {
        system: System::new(),
        previous: HashMap::new(),
        refreshed_once: false,
    });

    collector.system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_user(UpdateKind::OnlyIfNotSet)
            .without_tasks(),
    );

    let logical_processors = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1) as f64;
    let measuring = !collector.refreshed_once;

    let mut raw = Vec::with_capacity(collector.system.processes().len());
    let mut current = HashMap::with_capacity(collector.system.processes().len());
    for (pid, process) in collector.system.processes() {
        if process.thread_kind().is_some() {
            continue;
        }
        let memory_bytes = process.memory();
        #[cfg(not(windows))]
        if memory_bytes == 0 {
            continue;
        }
        let pid = pid.as_u32();
        let started = process.start_time();
        current.insert(pid, started);
        // Só é medição quando o mesmo PID foi visto na coleta anterior com o
        // mesmo instante de início. Processo novo não vira 0%.
        let cpu_percent =
            (!measuring && collector.previous.get(&pid) == Some(&started)).then(|| {
                let percent = process.cpu_usage() as f64 / logical_processors;
                round1(percent.clamp(0.0, 100.0))
            });
        raw.push(RawProcess {
            pid,
            name: process.name().to_string_lossy().into_owned(),
            exe: process.exe().and_then(|path| {
                let text = path.to_string_lossy();
                (!text.is_empty()).then(|| text.into_owned())
            }),
            memory_bytes,
            cpu_percent,
            parent: process.parent().map(|parent| parent.as_u32()),
            user: process.user_id().map(|uid| uid.to_string()),
        });
    }
    collector.previous = current;
    collector.refreshed_once = true;
    drop(guard);

    #[cfg(windows)]
    {
        let kernel = windows_kernel_processes();
        apply_kernel_memory_fallback(&mut raw, &kernel);
    }

    let labels: HashMap<u32, String> = raw
        .iter()
        .map(|process| (process.pid, group_label(process)))
        .collect();
    let parents: HashMap<u32, u32> = raw
        .iter()
        .filter_map(|process| process.parent.map(|parent| (process.pid, parent)))
        .collect();

    let gpu = if kind == "gpu" {
        crate::process_usage::gpu_usage()
    } else {
        None
    };
    let gpu_unavailable = kind == "gpu" && gpu.is_none();

    struct Group {
        user: Option<String>,
        members: Vec<RawProcess>,
    }

    let mut groups: HashMap<(String, Option<String>), Group> = HashMap::new();
    for process in raw {
        let label = owner_label(&process, &labels, &parents);
        let key = (label.to_lowercase(), process.user.clone());
        groups
            .entry(key)
            .or_insert_with(|| Group {
                user: process.user.clone(),
                members: Vec::new(),
            })
            .members
            .push(process);
    }

    let mut candidates = Vec::with_capacity(groups.len());
    for group in groups.into_values() {
        let mut members = group.members;
        members.sort_by(|left, right| {
            right
                .memory_bytes
                .cmp(&left.memory_bytes)
                .then_with(|| left.pid.cmp(&right.pid))
        });
        let representative = &members[0];
        let memory_mb = round1(
            members
                .iter()
                .map(|member| member.memory_bytes)
                .sum::<u64>() as f64
                / (1024.0 * 1024.0),
        );

        let mut cpu_total = 0.0f64;
        let mut cpu_measured = false;
        let mut gpu_total = 0.0f64;
        let mut gpu_measured = false;
        for member in &members {
            if let Some(value) = member.cpu_percent {
                cpu_total += value;
                cpu_measured = true;
            }
            if let Some(usage) = gpu.as_ref() {
                if let Some(value) = usage.per_pid.get(&member.pid) {
                    gpu_total += *value;
                    gpu_measured = true;
                }
            }
        }

        let process_ids: Vec<u32> = members.iter().map(|member| member.pid).collect();
        let process = TopProcess {
            name: representative.name.clone(),
            id: representative.pid,
            memory_mb,
            process_ids: process_ids.clone(),
            process_count: process_ids.len(),
            display_name: None,
            publisher: None,
            cpu_percent: None,
            gpu_percent: None,
            icon: None,
            path: representative.exe.clone(),
            system_kind: None,
            user: group.user,
        };
        candidates.push(Candidate {
            process,
            cpu_percent: cpu_measured.then(|| round1(cpu_total)),
            gpu_percent: (gpu.is_some() && gpu_measured).then(|| round1(gpu_total)),
            network_connections: None,
            network_external_connections: None,
        });
    }

    let reason = gpu_unavailable.then(|| {
        "Este driver não expõe uso de GPU por processo; a medição fica indisponível.".to_owned()
    });
    Ok((candidates, measuring, reason))
}

fn sort_candidates(kind: &str, candidates: &mut [Candidate]) {
    match kind {
        "cpu" => candidates.sort_by(|left, right| {
            right
                .cpu_percent
                .unwrap_or(-1.0)
                .partial_cmp(&left.cpu_percent.unwrap_or(-1.0))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| right.process.memory_mb.total_cmp(&left.process.memory_mb))
        }),
        "gpu" => candidates.sort_by(|left, right| {
            right
                .gpu_percent
                .unwrap_or(-1.0)
                .partial_cmp(&left.gpu_percent.unwrap_or(-1.0))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| right.process.memory_mb.total_cmp(&left.process.memory_mb))
        }),
        _ => candidates.sort_by(|left, right| {
            right
                .process
                .memory_mb
                .total_cmp(&left.process.memory_mb)
                .then_with(|| left.process.name.cmp(&right.process.name))
        }),
    }
}

fn candidate_is_visible(kind: &str, candidate: &Candidate) -> bool {
    match kind {
        "cpu" => candidate.cpu_percent.is_some_and(|value| value > 0.0),
        "gpu" => candidate.gpu_percent.is_some_and(|value| value > 0.0),
        "network" => candidate.network_connections.is_some_and(|value| value > 0),
        _ => candidate.process.memory_mb > 0.0,
    }
}

/// Enriquecer só as linhas visíveis: nome oficial, editor e ícone exigem
/// leitura de recursos do executável e não devem rodar para todos os processos.
fn enrich_and_cap(kind: &str, candidates: Vec<Candidate>) -> Vec<ResourceProcess> {
    let visible: Vec<Candidate> = candidates
        .into_iter()
        .filter(|candidate| candidate_is_visible(kind, candidate))
        .take(MAX_RANKED)
        .collect();
    if visible.is_empty() {
        return Vec::new();
    }

    let mut processes: Vec<TopProcess> = visible
        .iter()
        .map(|candidate| candidate.process.clone())
        .collect();
    crate::system_overview::enrich_processes(&mut processes);

    visible
        .iter()
        .zip(processes)
        .map(|(candidate, process)| {
            let mut enriched = candidate.clone_for(&process);
            enriched.display_name = process.display_name;
            enriched.publisher = process.publisher;
            enriched.icon = process.icon;
            enriched.path = process.path;
            enriched.system_kind = process.system_kind;
            enriched
        })
        .collect()
}

impl Candidate {
    fn clone_for(&self, process: &TopProcess) -> ResourceProcess {
        ResourceProcess {
            name: process.name.clone(),
            id: process.id,
            process_ids: process.process_ids.clone(),
            process_count: process.process_count,
            display_name: process.display_name.clone(),
            publisher: process.publisher.clone(),
            icon: process.icon.clone(),
            path: process.path.clone(),
            system_kind: process.system_kind.clone(),
            memory_mb: Some(process.memory_mb),
            cpu_percent: self.cpu_percent,
            gpu_percent: self.gpu_percent,
            network_connections: self.network_connections,
            network_external_connections: self.network_external_connections,
        }
    }
}

fn collect_network_ranking() -> ResourceProcessRanking {
    let snapshot = crate::network_security::network_snapshot(false);
    let mut groups: HashMap<String, Candidate> = HashMap::new();

    for traffic in snapshot.processes {
        let key = traffic.process_name.to_lowercase();
        let entry = groups.entry(key).or_insert_with(|| Candidate {
            process: TopProcess {
                name: traffic.process_name.clone(),
                id: traffic.pid,
                memory_mb: 0.0,
                process_ids: Vec::new(),
                process_count: 0,
                display_name: None,
                publisher: None,
                cpu_percent: None,
                gpu_percent: None,
                icon: None,
                path: traffic.executable_path.clone(),
                system_kind: None,
                user: None,
            },
            cpu_percent: None,
            gpu_percent: None,
            network_connections: Some(0),
            network_external_connections: Some(0),
        });
        if !entry.process.process_ids.contains(&traffic.pid) {
            entry.process.process_ids.push(traffic.pid);
        }
        entry.process.process_count = entry.process.process_ids.len();
        *entry.network_connections.get_or_insert(0) +=
            traffic.established_count + traffic.udp_socket_count;
        *entry.network_external_connections.get_or_insert(0) += traffic.external_total;
        if entry.process.path.is_none() {
            entry.process.path = traffic.executable_path;
        }
    }

    let mut candidates: Vec<Candidate> = groups.into_values().collect();
    candidates.sort_by(|left, right| {
        right
            .network_external_connections
            .unwrap_or(0)
            .cmp(&left.network_external_connections.unwrap_or(0))
            .then_with(|| {
                right
                    .network_connections
                    .unwrap_or(0)
                    .cmp(&left.network_connections.unwrap_or(0))
            })
            .then_with(|| left.process.name.cmp(&right.process.name))
    });
    candidates.retain(|candidate| candidate.network_connections.unwrap_or(0) > 0);

    // A lista de rede também precisa validar o encerramento: os aplicativos
    // com mais conexões raramente estão entre os 25 maiores em memória.
    let all_groups: Vec<TopProcess> = candidates
        .iter()
        .map(|candidate| candidate.process.clone())
        .collect();
    if let Ok(mut guard) = LAST_GROUPS.lock() {
        *guard = Some((all_groups, Instant::now()));
    }

    let mut ranking = ResourceProcessRanking {
        kind: "network".to_owned(),
        processes: enrich_and_cap("network", candidates),
        unavailable_reason: snapshot.unavailable_reason,
        measuring: false,
        network_established_total: Some(snapshot.established_total),
        network_external_total: Some(snapshot.established_external),
        collected_at_unix_ms: now_unix_ms(),
    };
    if ranking.processes.is_empty() && ranking.unavailable_reason.is_none() {
        ranking.unavailable_reason =
            Some("Nenhum aplicativo com conexão de rede ativa nesta coleta.".to_owned());
    }
    ranking
}

fn collect(kind: &str) -> Result<ResourceProcessRanking, String> {
    if kind == "network" {
        return Ok(collect_network_ranking());
    }
    if !matches!(kind, "cpu" | "ram" | "gpu") {
        return Err(format!("Recurso desconhecido para o painel: {kind}"));
    }

    let (mut candidates, measuring, unavailable_reason) = collect_candidates(kind)?;
    sort_candidates(kind, &mut candidates);

    // Guarda todos os grupos (não só os 10 visíveis) para o encerramento
    // validar o PID contra a coleta que o usuário acabou de ver.
    let all_groups: Vec<TopProcess> = candidates
        .iter()
        .map(|candidate| candidate.process.clone())
        .collect();
    if let Ok(mut guard) = LAST_GROUPS.lock() {
        *guard = Some((all_groups, Instant::now()));
    }

    let processes = enrich_and_cap(kind, candidates);
    let reason = unavailable_reason.or_else(|| {
        (kind == "gpu" && processes.is_empty()).then(|| {
            "Nenhum aplicativo usando a GPU agora. Se isso persistir, o driver pode não expor a medição por processo."
                .to_owned()
        })
    });

    Ok(ResourceProcessRanking {
        kind: kind.to_owned(),
        processes,
        unavailable_reason: reason,
        measuring: measuring && kind == "cpu",
        network_established_total: None,
        network_external_total: None,
        collected_at_unix_ms: now_unix_ms(),
    })
}

/// Descarta os grupos em cache depois de um encerramento confirmado.
pub fn invalidate() {
    if let Ok(mut guard) = LAST_GROUPS.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = RANKING_CACHE.lock() {
        *guard = None;
    }
}

/// Localiza um grupo recente pelo PID representante para validar o fechamento.
pub fn find_group(process_id: u32) -> Option<TopProcess> {
    let guard = LAST_GROUPS.lock().ok()?;
    let (groups, collected_at) = guard.as_ref()?;
    if collected_at.elapsed() > GROUP_CACHE_TTL {
        return None;
    }
    groups
        .iter()
        .find(|process| process.id == process_id || process.process_ids.contains(&process_id))
        .cloned()
}

#[tauri::command]
pub async fn get_resource_processes(kind: String) -> Result<ResourceProcessRanking, String> {
    let normalized = kind.to_lowercase();
    if let Ok(guard) = RANKING_CACHE.lock() {
        if let Some((cached_kind, ranking, cached_at)) = guard.as_ref() {
            if cached_kind == &normalized && cached_at.elapsed() < RANKING_CACHE_TTL {
                return Ok(ranking.clone());
            }
        }
    }

    let target = normalized.clone();
    let ranking = tauri::async_runtime::spawn_blocking(move || collect(&target))
        .await
        .map_err(|error| format!("Falha ao coletar processos por recurso: {error}"))??;

    if let Ok(mut guard) = RANKING_CACHE.lock() {
        *guard = Some((normalized, ranking.clone(), Instant::now()));
    }
    Ok(ranking)
}

#[cfg(test)]
mod tests {
    use super::{apply_kernel_memory_fallback, owner_label, KernelProcessInfo, RawProcess};
    use std::collections::HashMap;

    fn raw(pid: u32, name: &str, parent: Option<u32>) -> RawProcess {
        RawProcess {
            pid,
            name: name.to_owned(),
            exe: Some(format!("C:\\Apps\\{name}")),
            memory_bytes: 1024,
            cpu_percent: None,
            parent,
            user: None,
        }
    }

    #[test]
    fn webview2_pertence_ao_aplicativo_dono() {
        let child = raw(30, "msedgewebview2.exe", Some(20));
        let middle = raw(20, "msedgewebview2.exe", Some(10));
        let owner = raw(10, "Code.exe", None);
        let labels = HashMap::from([
            (30, "msedgewebview2.exe".to_owned()),
            (20, "msedgewebview2.exe".to_owned()),
            (10, "Code.exe".to_owned()),
        ]);
        let parents = HashMap::from([(30, 20), (20, 10)]);
        assert_eq!(owner_label(&child, &labels, &parents), "Code.exe");
        assert_eq!(owner_label(&middle, &labels, &parents), "Code.exe");
        assert_eq!(owner_label(&owner, &labels, &parents), "Code.exe");
    }

    #[test]
    fn webview2_sem_dono_nao_inventa_aplicativo() {
        let child = raw(30, "msedgewebview2.exe", Some(99));
        let labels = HashMap::from([(30, "msedgewebview2.exe".to_owned())]);
        assert_eq!(
            owner_label(&child, &labels, &HashMap::new()),
            "msedgewebview2.exe"
        );
    }

    #[test]
    fn fallback_do_kernel_recupera_memoria_de_vmmemwsl_e_processos_ausentes() {
        let mut list = vec![
            RawProcess {
                pid: 100,
                name: "vmmemWSL".to_owned(),
                exe: None,
                memory_bytes: 0,
                cpu_percent: None,
                parent: Some(4),
                user: None,
            },
            RawProcess {
                pid: 200,
                name: "chrome.exe".to_owned(),
                exe: Some("C:\\Apps\\chrome.exe".to_owned()),
                memory_bytes: 512 * 1024 * 1024,
                cpu_percent: Some(1.2),
                parent: None,
                user: Some("S-1-5-21".to_owned()),
            },
            RawProcess {
                pid: 300,
                name: "fantasma.exe".to_owned(),
                exe: None,
                memory_bytes: 0,
                cpu_percent: None,
                parent: None,
                user: None,
            },
        ];

        let kernel = HashMap::from([
            (
                0,
                KernelProcessInfo {
                    name: String::new(),
                    working_set_bytes: 8192,
                    parent_pid: None,
                },
            ),
            (
                100,
                KernelProcessInfo {
                    name: "vmmemWSL".to_owned(),
                    working_set_bytes: 4 * 1024 * 1024 * 1024,
                    parent_pid: Some(4),
                },
            ),
            (
                200,
                KernelProcessInfo {
                    name: "chrome.exe".to_owned(),
                    working_set_bytes: 999,
                    parent_pid: None,
                },
            ),
            (
                400,
                KernelProcessInfo {
                    name: "Memory Compression".to_owned(),
                    working_set_bytes: 1024 * 1024 * 1024,
                    parent_pid: Some(4),
                },
            ),
        ]);

        apply_kernel_memory_fallback(&mut list, &kernel);

        let by_pid: HashMap<u32, &RawProcess> = list.iter().map(|p| (p.pid, p)).collect();
        assert_eq!(by_pid.len(), 3);
        assert_eq!(by_pid[&100].memory_bytes, 4 * 1024 * 1024 * 1024);
        assert_eq!(by_pid[&200].memory_bytes, 512 * 1024 * 1024);
        assert!(!by_pid.contains_key(&300));
        assert!(!by_pid.contains_key(&0));
        assert_eq!(by_pid[&400].name, "Memory Compression");
        assert_eq!(by_pid[&400].memory_bytes, 1024 * 1024 * 1024);
    }

    #[cfg(windows)]
    #[test]
    fn consulta_do_kernel_retorna_memoria_do_proprio_processo() {
        let kernel = super::windows_kernel_processes();
        let current_pid = std::process::id();
        let entry = kernel
            .get(&current_pid)
            .expect("processo atual deve constar em SystemProcessInformation");
        assert!(entry.working_set_bytes > 0);
        assert!(!entry.name.is_empty());
    }
}
