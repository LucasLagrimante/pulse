//! CPU e memória por janela, somando a árvore de processos do PID dela.
//!
//! Navegadores e apps Electron desenham a janela num processo e gastam nos
//! filhos (abas, renderizadores): medir só o PID da janela mentiria para
//! baixo. No Linux lê só `/proc/<pid>/stat` (uma passada, sem `spawn`); no
//! Windows, a tabela do ToolHelp e, só para os membros das árvores,
//! `GetProcessTimes`/`GetProcessMemoryInfo`.

use serde::Serialize;
use std::collections::HashMap;
use std::time::Instant;

/// Linha da tabela completa de processos (Linux: `/proc/<pid>/stat`).
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcEntry {
    pub ppid: u32,
    /// Tempo de CPU (usuário + kernel) em ticks da plataforma.
    pub cpu_ticks: u64,
    pub memory_bytes: u64,
}

/// Soma de um PID e dos descendentes que `follow` aceitar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeTotals {
    pub cpu_ticks: u64,
    pub memory_bytes: u64,
    pub processes: u32,
}

/// PIDs da árvore de `root` (ele primeiro). `follow(filho)` decide se desce
/// por um filho; PIDs reaproveitados que formam ciclo são visitados uma vez.
pub fn tree_members(
    parents: &HashMap<u32, u32>,
    root: u32,
    follow: impl Fn(u32) -> bool,
) -> Vec<u32> {
    if !parents.contains_key(&root) {
        return Vec::new();
    }
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (pid, ppid) in parents {
        if pid != ppid {
            children.entry(*ppid).or_default().push(*pid);
        }
    }
    let mut members = Vec::new();
    let mut stack = vec![root];
    while let Some(pid) = stack.pop() {
        if members.contains(&pid) {
            continue;
        }
        members.push(pid);
        if let Some(kids) = children.get(&pid) {
            stack.extend(kids.iter().copied().filter(|k| follow(*k)));
        }
    }
    members
}

#[cfg(any(target_os = "linux", test))]
pub fn tree_totals(
    table: &HashMap<u32, ProcEntry>,
    root: u32,
    follow: impl Fn(u32) -> bool,
) -> Option<TreeTotals> {
    let parents: HashMap<u32, u32> = table.iter().map(|(pid, e)| (*pid, e.ppid)).collect();
    let members = tree_members(&parents, root, follow);
    if members.is_empty() {
        return None;
    }
    let mut totals = TreeTotals {
        cpu_ticks: 0,
        memory_bytes: 0,
        processes: 0,
    };
    for pid in members {
        if let Some(entry) = table.get(&pid) {
            totals.cpu_ticks += entry.cpu_ticks;
            totals.memory_bytes += entry.memory_bytes;
            totals.processes += 1;
        }
    }
    Some(totals)
}

/// Percentual da CPU total da máquina (0–100, como o Gerenciador de Tarefas).
pub fn cpu_percent(
    ticks_delta: u64,
    seconds: f64,
    ticks_per_second: f64,
    cpus: usize,
) -> Option<f64> {
    if seconds <= 0.0 || ticks_per_second <= 0.0 || cpus == 0 {
        return None;
    }
    let pct = ticks_delta as f64 / ticks_per_second / seconds / cpus as f64 * 100.0;
    pct.is_finite().then(|| pct.clamp(0.0, 100.0))
}

/// Métricas de uma janela para a interface (`None` = não medido, nunca 0 falso).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WindowMetrics {
    pub pid: u32,
    pub memory_bytes: Option<u64>,
    pub cpu_percent: Option<f64>,
    pub processes: u32,
}

/// Amostra das árvores dos PIDs pedidos.
pub struct Sample {
    at: Instant,
    totals: HashMap<u32, TreeTotals>,
}

/// Métricas: memória da amostra mais nova e CPU pela diferença entre as duas
/// (sem a primeira, a CPU fica `None` — "medindo", nunca 0%).
pub fn metrics(first: Option<&Sample>, latest: &Sample) -> Vec<WindowMetrics> {
    let tps = platform::ticks_per_second();
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
    latest
        .totals
        .iter()
        .map(|(pid, now)| {
            let cpu = first.and_then(|before| {
                let prev = before.totals.get(pid)?;
                let seconds = latest.at.duration_since(before.at).as_secs_f64();
                cpu_percent(
                    now.cpu_ticks.saturating_sub(prev.cpu_ticks),
                    seconds,
                    tps,
                    cpus,
                )
            });
            WindowMetrics {
                pid: *pid,
                memory_bytes: Some(now.memory_bytes),
                cpu_percent: cpu,
                processes: now.processes,
            }
        })
        .collect()
}

pub fn sample(pids: &[u32]) -> Sample {
    Sample {
        at: Instant::now(),
        totals: platform::tree_totals_for(pids),
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{tree_totals, ProcEntry, TreeTotals};
    use std::collections::HashMap;

    /// Campos de `/proc/<pid>/stat` depois do nome entre parênteses (o nome pode
    /// ter espaços e parênteses: corta no último `)`).
    pub fn parse_stat(text: &str, page_size: u64) -> Option<ProcEntry> {
        let rest = &text[text.rfind(')')? + 1..];
        let fields: Vec<&str> = rest.split_whitespace().collect();
        // Depois do `)`: [0]=state [1]=ppid ... [11]=utime [12]=stime ... [21]=rss.
        let ppid = fields.get(1)?.parse().ok()?;
        let utime: u64 = fields.get(11)?.parse().ok()?;
        let stime: u64 = fields.get(12)?.parse().ok()?;
        let rss: i64 = fields.get(21)?.parse().ok()?;
        Some(ProcEntry {
            ppid,
            cpu_ticks: utime + stime,
            memory_bytes: u64::try_from(rss).unwrap_or(0) * page_size,
        })
    }

    fn page_size() -> u64 {
        // SAFETY: sysconf só lê uma constante do sistema.
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        u64::try_from(size).ok().filter(|s| *s > 0).unwrap_or(4096)
    }

    pub fn ticks_per_second() -> f64 {
        // SAFETY: idem.
        let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        if ticks > 0 {
            ticks as f64
        } else {
            100.0
        }
    }

    fn read_table() -> HashMap<u32, ProcEntry> {
        let page = page_size();
        let mut table = HashMap::new();
        let Ok(dir) = std::fs::read_dir("/proc") else {
            return table;
        };
        for entry in dir.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            if let Some(parsed) = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .ok()
                .and_then(|text| parse_stat(&text, page))
            {
                table.insert(pid, parsed);
            }
        }
        table
    }

    pub fn tree_totals_for(pids: &[u32]) -> HashMap<u32, TreeTotals> {
        let table = read_table();
        pids.iter()
            .filter_map(|pid| tree_totals(&table, *pid, |_| true).map(|t| (*pid, t)))
            .collect()
    }
}

#[cfg(windows)]
mod platform {
    use super::{tree_members, TreeTotals};
    use std::collections::HashMap;
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    /// `FILETIME` conta em unidades de 100 ns.
    pub fn ticks_per_second() -> f64 {
        10_000_000.0
    }

    /// Processos auxiliares que pertencem ao app mesmo com outro executável
    /// (Teams, Outlook novo, apps WebView2).
    const HELPERS: &[&str] = &["msedgewebview2.exe"];

    fn process_table() -> HashMap<u32, (u32, String)> {
        let mut table = HashMap::new();
        // SAFETY: snapshot próprio, fechado abaixo; `entry` com dwSize preenchido.
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return table;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut ok = Process32FirstW(snapshot, &mut entry).is_ok();
            while ok {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
                table.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
                ok = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        table
    }

    fn filetime(ft: FILETIME) -> u64 {
        (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
    }

    /// `(tempo de CPU em 100 ns, working set em bytes)`; `None` sem acesso
    /// (processo protegido ou de outro usuário).
    fn usage(pid: u32) -> Option<(u64, u64)> {
        // SAFETY: handle próprio, fechado antes de sair; saídas zeradas.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let (mut created, mut exited, mut kernel, mut user) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            let times =
                GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user).is_ok();
            let mut counters = PROCESS_MEMORY_COUNTERS {
                cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                ..Default::default()
            };
            let memory = GetProcessMemoryInfo(handle, &mut counters, counters.cb).is_ok();
            let _ = CloseHandle(handle);
            (times && memory).then(|| {
                (
                    filetime(kernel) + filetime(user),
                    counters.WorkingSetSize as u64,
                )
            })
        }
    }

    pub fn tree_totals_for(pids: &[u32]) -> HashMap<u32, TreeTotals> {
        let table = process_table();
        let parents: HashMap<u32, u32> =
            table.iter().map(|(pid, (ppid, _))| (*pid, *ppid)).collect();
        let mut measured: HashMap<u32, Option<(u64, u64)>> = HashMap::new();
        let mut out = HashMap::new();
        for root in pids {
            let Some((_, root_name)) = table.get(root) else {
                continue;
            };
            // Só filhos do mesmo executável (abas, renderizadores) ou auxiliares
            // conhecidos: o Explorer é pai de tudo que o Iniciar abre.
            let members = tree_members(&parents, *root, |child| {
                table
                    .get(&child)
                    .is_some_and(|(_, name)| name == root_name || HELPERS.contains(&name.as_str()))
            });
            let mut totals = TreeTotals {
                cpu_ticks: 0,
                memory_bytes: 0,
                processes: 0,
            };
            for pid in members {
                if let Some((cpu, mem)) = *measured.entry(pid).or_insert_with(|| usage(pid)) {
                    totals.cpu_ticks += cpu;
                    totals.memory_bytes += mem;
                    totals.processes += 1;
                }
            }
            if totals.processes > 0 {
                out.insert(*root, totals);
            }
        }
        out
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use super::TreeTotals;
    use std::collections::HashMap;

    pub fn ticks_per_second() -> f64 {
        0.0
    }

    pub fn tree_totals_for(_pids: &[u32]) -> HashMap<u32, TreeTotals> {
        HashMap::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_stat_with_spaces_in_name() {
        let line = "1234 (Web Content (x)) S 1000 1234 1234 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 30 0 5000 900000000 2048 18446744073709551615";
        let entry = platform::parse_stat(line, 4096).expect("stat válido");
        assert_eq!(entry.ppid, 1000);
        assert_eq!(entry.cpu_ticks, 300);
        assert_eq!(entry.memory_bytes, 2048 * 4096);
        assert!(platform::parse_stat("lixo", 4096).is_none());
    }

    #[test]
    fn tree_sums_descendants_only() {
        let mut table = HashMap::new();
        let e = |ppid, cpu, mem| ProcEntry {
            ppid,
            cpu_ticks: cpu,
            memory_bytes: mem,
        };
        table.insert(1, e(0, 1000, 1000));
        table.insert(10, e(1, 10, 100));
        table.insert(11, e(10, 5, 50));
        table.insert(12, e(10, 5, 50));
        table.insert(20, e(1, 99, 999));
        let totals = tree_totals(&table, 10, |_| true).expect("raiz existe");
        assert_eq!(totals.cpu_ticks, 20);
        assert_eq!(totals.memory_bytes, 200);
        assert_eq!(totals.processes, 3);
        assert!(tree_totals(&table, 77, |_| true).is_none());
        // Filtro (Windows: só o mesmo executável): 12 e quem vem dele ficam de fora.
        let only_11 = tree_totals(&table, 10, |pid| pid != 12).expect("raiz existe");
        assert_eq!(only_11.processes, 2);
        assert_eq!(only_11.memory_bytes, 150);
    }

    #[test]
    fn tree_survives_pid_cycles() {
        // PIDs reaproveitados no Windows podem apontar um para o outro.
        let parents: HashMap<u32, u32> = [(1, 2), (2, 1)].into_iter().collect();
        assert_eq!(tree_members(&parents, 1, |_| true).len(), 2);
    }

    #[test]
    fn cpu_percent_is_normalized_and_honest() {
        // 50 ticks em 0,5 s a 100 Hz = 1 núcleo inteiro; em 4 núcleos = 25%.
        assert_eq!(cpu_percent(50, 0.5, 100.0, 4), Some(25.0));
        assert_eq!(cpu_percent(10, 0.0, 100.0, 4), None);
        assert_eq!(cpu_percent(10, 1.0, 100.0, 0), None);
    }
}
