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
    use super::{owner_label, RawProcess};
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
}
