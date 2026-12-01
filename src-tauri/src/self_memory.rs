//! Consumo próprio de memória RAM do Pulse, detalhado por processo e camada.
//!
//! Mede via `sysinfo` apenas os processos pertencentes ao próprio Pulse
//! (executável principal, WebView2/WebKit descendentes, processo de voz local
//! `pulse-assistant-host` e auxiliares) para alimentar:
//! 1. A ticker bar empilhada em 100% no rodapé da interface;
//! 2. A tool `pulse_status` do Pulse Assistente (zero fake data).

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// Referência de pegada de memória (Working Set) em repouso documentada no projeto.
pub const MEMORY_BUDGET_OPTIMAL_MB: f64 = 120.0;
pub const MEMORY_BUDGET_MODERATE_MB: f64 = 260.0;
/// Evita coletas duplicadas em rajadas curtas (ex.: ticker + assistente juntos).
const CACHE_TTL: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PulseMemorySegment {
    /// `core` | `webview` | `assistant_host` | `helper`
    pub id: String,
    pub label: String,
    pub process_name: String,
    pub process_count: usize,
    pub memory_bytes: u64,
    pub memory_mb: f64,
    /// Percentual no stack de 100% (soma dos segmentos fecha em 100,0%).
    pub share_percent: f64,
    /// Token semântico de cor: `accent` | `secondary` | `warning` | `success` | `muted`.
    pub tone: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PulseOwnProcess {
    pub pid: u32,
    pub name: String,
    pub category: String,
    pub category_label: String,
    pub memory_bytes: u64,
    pub memory_mb: f64,
    pub share_percent: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PulseSelfMemory {
    pub total_bytes: u64,
    pub total_mb: f64,
    pub process_count: usize,
    /// `optimal` | `moderate` | `heavy` | `unavailable`
    pub status: String,
    pub budget_mb: f64,
    pub segments: Vec<PulseMemorySegment>,
    pub processes: Vec<PulseOwnProcess>,
    pub unavailable_reason: Option<String>,
    pub collected_at_unix_ms: u64,
}

#[derive(Debug, Clone)]
struct RawEntry {
    pid: u32,
    parent: Option<u32>,
    name: String,
    memory_bytes: u64,
}

static CACHE: Mutex<Option<(PulseSelfMemory, Instant)>> = Mutex::new(None);

/// Devolve páginas livres do Working Set do processo principal ao Windows
/// (chamado ao recolher para a bandeja ou após liberar caches pesados).
pub fn trim_working_set() {
    #[cfg(windows)]
    {
        use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
        use windows::Win32::System::Threading::GetCurrentProcess;
        unsafe {
            let _ = EmptyWorkingSet(GetCurrentProcess());
        }
    }
}

/// Devolve páginas livres do Working Set do processo principal e dos seus
/// processos `msedgewebview2.exe` descendentes (usado quando a janela `main`
/// entra em repouso na bandeja).
pub fn trim_working_set_tree() {
    trim_working_set();
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
        };

        let self_pid = std::process::id();
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        let parent_of: HashMap<u32, Option<u32>> = sys
            .processes()
            .iter()
            .map(|(pid, p)| (pid.as_u32(), p.parent().map(Pid::as_u32)))
            .collect();
        let is_desc = |mut pid: u32| -> bool {
            let mut hops = 0usize;
            while hops < 16 {
                let Some(Some(parent)) = parent_of.get(&pid) else {
                    return false;
                };
                if *parent == self_pid {
                    return true;
                }
                if *parent == pid {
                    return false;
                }
                pid = *parent;
                hops += 1;
            }
            false
        };
        for (pid, proc_) in sys.processes() {
            let raw_pid = pid.as_u32();
            if raw_pid == self_pid {
                continue;
            }
            let lower = proc_.name().to_string_lossy().to_ascii_lowercase();
            if is_webview_process(&lower) && is_desc(raw_pid) {
                unsafe {
                    if let Ok(handle) = OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
                        false,
                        raw_pid,
                    ) {
                        let _ = EmptyWorkingSet(handle);
                        let _ = CloseHandle(handle);
                    }
                }
            }
        }
        invalidate_cache();
    }
}

/// Lê o Private Working Set real de um processo no Windows — a mesma métrica
/// exibida na coluna "Memória" do Gerenciador de Tarefas. Evita multiplicar
/// páginas compartilhadas (como `msedge.dll` entre vários `msedgewebview2.exe`).
#[cfg(windows)]
fn private_working_set_bytes(pid: u32) -> Option<u64> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        counters.cb = size;
        let ok = K32GetProcessMemoryInfo(
            handle,
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX2).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        )
        .as_bool();
        let _ = CloseHandle(handle);
        if ok && counters.PrivateWorkingSetSize > 0 {
            Some(counters.PrivateWorkingSetSize as u64)
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
fn private_working_set_bytes(_pid: u32) -> Option<u64> {
    None
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn bytes_to_mb(bytes: u64) -> f64 {
    ((bytes as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn is_webview_process(name_lower: &str) -> bool {
    name_lower == "msedgewebview2.exe"
        || name_lower == "msedgewebview2"
        || name_lower.starts_with("webkitwebprocess")
        || name_lower.starts_with("webkitnetworkprocess")
        || name_lower.starts_with("webkitgpuprocess")
}

fn is_assistant_host_process(name_lower: &str) -> bool {
    name_lower == "pulse-assistant-host.exe" || name_lower == "pulse-assistant-host"
}

fn is_pulse_helper_name(name_lower: &str) -> bool {
    name_lower.starts_with("pulse-") && !is_assistant_host_process(name_lower)
}

/// Subprocessos auxiliares legítimos do Pulse/WebView2. Evita contabilizar
/// aplicativos externos abertos pelo usuário via Runner/Dock quando o Pulse
/// não está elevado (que herdam `parent == self_pid`).
fn is_internal_descendant_helper(name_lower: &str) -> bool {
    is_pulse_helper_name(name_lower)
        || name_lower.starts_with("crashpad")
        || matches!(
            name_lower,
            "conhost.exe"
                | "conhost"
                | "powershell.exe"
                | "pwsh.exe"
                | "cmd.exe"
                | "nvidia-smi.exe"
                | "winget.exe"
                | "elevation_service.exe"
        )
}

fn classify(pid: u32, self_pid: u32, name: &str) -> (&'static str, &'static str, &'static str) {
    if pid == self_pid {
        return ("core", "Núcleo Pulse", "accent");
    }
    let lower = name.to_ascii_lowercase();
    if is_assistant_host_process(&lower) {
        return ("assistant_host", "Voz local", "warning");
    }
    if is_webview_process(&lower) {
        return ("webview", "Interface WebView", "secondary");
    }
    ("helper", "Auxiliares", "success")
}

/// Constrói o snapshot estruturado (função pura para testes unitários).
fn build_report(entries: &[RawEntry], self_pid: u32, collected_at_unix_ms: u64) -> PulseSelfMemory {
    if entries.is_empty() {
        return PulseSelfMemory {
            total_bytes: 0,
            total_mb: 0.0,
            process_count: 0,
            status: "unavailable".into(),
            budget_mb: MEMORY_BUDGET_OPTIMAL_MB,
            segments: Vec::new(),
            processes: Vec::new(),
            unavailable_reason: Some(
                "Não foi possível consultar a tabela de processos do sistema.".into(),
            ),
            collected_at_unix_ms,
        };
    }

    let parent_of: HashMap<u32, Option<u32>> = entries.iter().map(|e| (e.pid, e.parent)).collect();
    let is_descendant_of_self = |mut pid: u32| -> bool {
        let mut hops = 0usize;
        while hops < 16 {
            let Some(Some(parent)) = parent_of.get(&pid) else {
                return false;
            };
            if *parent == self_pid {
                return true;
            }
            if *parent == pid {
                return false;
            }
            pid = *parent;
            hops += 1;
        }
        false
    };

    let mut owned: Vec<&RawEntry> = Vec::new();
    let mut seen_pids: HashSet<u32> = HashSet::new();
    for entry in entries {
        let lower = entry.name.to_ascii_lowercase();
        let descendant = is_descendant_of_self(entry.pid);
        let belongs = entry.pid == self_pid
            || is_assistant_host_process(&lower)
            || is_pulse_helper_name(&lower)
            || (descendant
                && (is_webview_process(&lower) || is_internal_descendant_helper(&lower)));
        if belongs && seen_pids.insert(entry.pid) {
            owned.push(entry);
        }
    }

    if owned.is_empty() {
        return PulseSelfMemory {
            total_bytes: 0,
            total_mb: 0.0,
            process_count: 0,
            status: "unavailable".into(),
            budget_mb: MEMORY_BUDGET_OPTIMAL_MB,
            segments: Vec::new(),
            processes: Vec::new(),
            unavailable_reason: Some(
                "Processo principal do Pulse não localizado na amostra.".into(),
            ),
            collected_at_unix_ms,
        };
    }

    let total_bytes: u64 = owned.iter().map(|e| e.memory_bytes).sum();
    let total_mb = bytes_to_mb(total_bytes);

    // Agrupa por camada para a barra empilhada em 100%.
    struct Acc {
        id: &'static str,
        label: &'static str,
        tone: &'static str,
        process_name: String,
        process_count: usize,
        memory_bytes: u64,
    }
    let mut by_cat: HashMap<&'static str, Acc> = HashMap::new();
    let mut processes: Vec<PulseOwnProcess> = Vec::with_capacity(owned.len());

    for entry in &owned {
        let (cat_id, cat_label, tone) = classify(entry.pid, self_pid, &entry.name);
        let share = if total_bytes > 0 {
            round1((entry.memory_bytes as f64 / total_bytes as f64) * 100.0)
        } else {
            0.0
        };
        processes.push(PulseOwnProcess {
            pid: entry.pid,
            name: entry.name.clone(),
            category: cat_id.into(),
            category_label: cat_label.into(),
            memory_bytes: entry.memory_bytes,
            memory_mb: bytes_to_mb(entry.memory_bytes),
            share_percent: share,
        });

        let slot = by_cat.entry(cat_id).or_insert_with(|| Acc {
            id: cat_id,
            label: cat_label,
            tone,
            process_name: entry.name.clone(),
            process_count: 0,
            memory_bytes: 0,
        });
        slot.process_count += 1;
        slot.memory_bytes = slot.memory_bytes.saturating_add(entry.memory_bytes);
    }

    processes.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes).then(a.pid.cmp(&b.pid)));

    let mut segments: Vec<PulseMemorySegment> = by_cat
        .into_values()
        .map(|acc| {
            let share = if total_bytes > 0 {
                round1((acc.memory_bytes as f64 / total_bytes as f64) * 100.0)
            } else {
                0.0
            };
            PulseMemorySegment {
                id: acc.id.into(),
                label: acc.label.into(),
                process_name: acc.process_name,
                process_count: acc.process_count,
                memory_bytes: acc.memory_bytes,
                memory_mb: bytes_to_mb(acc.memory_bytes),
                share_percent: share,
                tone: acc.tone.into(),
            }
        })
        .collect();

    // Maior consumidor primeiro; ajusta o maior segmento para que a soma feche em 100,0%.
    segments.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes).then(a.id.cmp(&b.id)));
    if total_bytes > 0 && !segments.is_empty() {
        let sum: f64 = segments.iter().map(|s| s.share_percent).sum();
        let diff = round1(100.0 - sum);
        if diff.abs() <= 1.0 {
            segments[0].share_percent = round1((segments[0].share_percent + diff).max(0.0));
        }
    }

    let status = if total_mb <= MEMORY_BUDGET_OPTIMAL_MB {
        "optimal"
    } else if total_mb <= MEMORY_BUDGET_MODERATE_MB {
        "moderate"
    } else {
        "heavy"
    };

    PulseSelfMemory {
        total_bytes,
        total_mb,
        process_count: owned.len(),
        status: status.into(),
        budget_mb: MEMORY_BUDGET_OPTIMAL_MB,
        segments,
        processes,
        unavailable_reason: None,
        collected_at_unix_ms,
    }
}

/// Coleta síncrona do consumo real de RAM dos processos do Pulse (com cache curto).
pub fn collect() -> PulseSelfMemory {
    if let Ok(guard) = CACHE.lock() {
        if let Some((cached, at)) = guard.as_ref() {
            if at.elapsed() < CACHE_TTL {
                return cached.clone();
            }
        }
    }

    let self_pid = std::process::id();
    // Instância local descartada ao fim da coleta: evita reter em RAM a tabela
    // completa de processos do sistema entre amostras.
    let mut entries: Vec<RawEntry> = {
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        sys.processes()
            .iter()
            // No Linux cada thread aparece como processo com o RSS do pai:
            // contá-las multiplicaria a RAM (ex.: 51 × 1,3 GB).
            .filter(|(_, proc_)| proc_.thread_kind().is_none())
            .map(|(pid, proc_)| RawEntry {
                pid: pid.as_u32(),
                parent: proc_.parent().map(Pid::as_u32),
                name: proc_.name().to_string_lossy().into_owned(),
                memory_bytes: proc_.memory(),
            })
            .collect()
    };

    // Refina a leitura para Private Working Set (Windows) apenas nos processos
    // que pertencem ao Pulse, evitando `OpenProcess` em todos os PIDs do SO.
    #[cfg(windows)]
    {
        let parent_of: HashMap<u32, Option<u32>> =
            entries.iter().map(|e| (e.pid, e.parent)).collect();
        let is_desc = |mut pid: u32| -> bool {
            let mut hops = 0usize;
            while hops < 16 {
                let Some(Some(parent)) = parent_of.get(&pid) else {
                    return false;
                };
                if *parent == self_pid {
                    return true;
                }
                if *parent == pid {
                    return false;
                }
                pid = *parent;
                hops += 1;
            }
            false
        };
        for entry in &mut entries {
            let lower = entry.name.to_ascii_lowercase();
            let belongs = entry.pid == self_pid
                || is_assistant_host_process(&lower)
                || is_pulse_helper_name(&lower)
                || (is_desc(entry.pid)
                    && (is_webview_process(&lower) || is_internal_descendant_helper(&lower)));
            if belongs {
                if let Some(pws) = private_working_set_bytes(entry.pid) {
                    entry.memory_bytes = pws;
                }
            }
        }
    }

    let report = build_report(&entries, self_pid, now_unix_ms());
    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((report.clone(), Instant::now()));
    }
    report
}

/// Invalida o cache (útil logo após descarregar modelos ou desligar funções).
pub fn invalidate_cache() {
    if let Ok(mut guard) = CACHE.lock() {
        *guard = None;
    }
}

#[tauri::command]
pub async fn get_pulse_self_memory() -> PulseSelfMemory {
    tauri::async_runtime::spawn_blocking(collect)
        .await
        .unwrap_or_else(|_| PulseSelfMemory {
            total_bytes: 0,
            total_mb: 0.0,
            process_count: 0,
            status: "unavailable".into(),
            budget_mb: MEMORY_BUDGET_OPTIMAL_MB,
            segments: Vec::new(),
            processes: Vec::new(),
            unavailable_reason: Some("Falha interna ao coletar memória do Pulse.".into()),
            collected_at_unix_ms: now_unix_ms(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mb(n: u64) -> u64 {
        n * 1024 * 1024
    }

    #[test]
    fn groups_pulse_tree_and_sums_shares_to_100() {
        let entries = vec![
            RawEntry {
                pid: 100,
                parent: Some(1),
                name: "pulse-windows.exe".into(),
                memory_bytes: mb(30),
            },
            RawEntry {
                pid: 200,
                parent: Some(100),
                name: "msedgewebview2.exe".into(),
                memory_bytes: mb(45),
            },
            RawEntry {
                pid: 201,
                parent: Some(200),
                name: "msedgewebview2.exe".into(),
                memory_bytes: mb(25),
            },
            RawEntry {
                pid: 300,
                parent: Some(100),
                name: "pulse-assistant-host.exe".into(),
                memory_bytes: mb(100),
            },
            // Processo externo que não deve entrar.
            RawEntry {
                pid: 999,
                parent: Some(1),
                name: "chrome.exe".into(),
                memory_bytes: mb(800),
            },
            // App externo aberto pelo usuário via Runner/Dock (herda parent == self_pid):
            // também NÃO deve entrar como auxiliar do Pulse.
            RawEntry {
                pid: 400,
                parent: Some(100),
                name: "code.exe".into(),
                memory_bytes: mb(600),
            },
        ];

        let report = build_report(&entries, 100, 1_700_000_000_000);
        assert_eq!(report.process_count, 4);
        assert_eq!(report.total_mb, 200.0);
        assert_eq!(report.status, "moderate");
        assert!(report.unavailable_reason.is_none());
        assert_eq!(report.segments.len(), 3);
        assert_eq!(report.segments[0].id, "assistant_host");
        assert_eq!(report.segments[0].share_percent, 50.0);
        assert_eq!(report.segments[1].id, "webview");
        assert_eq!(report.segments[1].process_count, 2);
        assert_eq!(report.segments[1].share_percent, 35.0);
        assert_eq!(report.segments[2].id, "core");
        assert_eq!(report.segments[2].share_percent, 15.0);

        let sum: f64 = report.segments.iter().map(|s| s.share_percent).sum();
        assert!((sum - 100.0).abs() < 0.01);
    }

    #[test]
    fn empty_sample_reports_unavailable_without_fake_zero_status() {
        let report = build_report(&[], 100, 0);
        assert_eq!(report.status, "unavailable");
        assert!(report.unavailable_reason.is_some());
        assert!(report.segments.is_empty());
    }
}
