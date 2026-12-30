//! Enumeração nativa dos processos do Windows para o resumo do sistema.
//!
//! Substitui o script PowerShell (`Get-Process` + `Get-CimInstance Win32_Process`):
//! só o arranque do `powershell.exe` custava ~1 s em cada coleta fria (#136).
//! Toolhelp32 entrega pid, pai e nome; `GetProcessMemoryInfo` entrega o working
//! set; caminho e metadados do executável continuam em `process_identity`, dono
//! único da resolução do caminho do processo e do recurso de versão.

use std::collections::{HashMap, HashSet};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

use super::TopProcess;
use crate::process_identity;

/// Mesmo teto do script antigo (`Select-Object -First 25`).
pub const MAX_TOP_PROCESSES: usize = 25;

/// Nome do runtime WebView2 sem extensão, em caixa baixa.
const WEBVIEW2: &str = "msedgewebview2";

/// Um processo como o Toolhelp32 o entrega, com o working set medido à parte.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessEntry {
    pub pid: u32,
    pub parent_pid: u32,
    /// Nome do executável como o Windows devolve (`chrome.exe`), caixa original.
    pub exe_name: String,
    pub working_set_bytes: u64,
}

/// Nome do executável sem a extensão `.exe`, preservando a caixa original —
/// é o `ProcessName` que o PowerShell expunha em `name`.
fn exe_stem(exe_name: &str) -> String {
    let trimmed = exe_name.trim();
    if trimmed.to_ascii_lowercase().ends_with(".exe") {
        trimmed[..trimmed.len() - 4].to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Chave de agrupamento: nome do executável em caixa baixa. WebView2 é runtime
/// compartilhado, então sobe pela cadeia de pais até o primeiro processo que
/// não seja outro WebView2 e usa o nome dele como dono.
fn group_key(entry: &ProcessEntry, by_pid: &HashMap<u32, &ProcessEntry>) -> String {
    let stem = exe_stem(&entry.exe_name).to_ascii_lowercase();
    if stem != WEBVIEW2 {
        return stem;
    }
    let mut owner = entry.parent_pid;
    let mut seen: HashSet<u32> = HashSet::from([entry.pid]);
    while owner != 0 && seen.insert(owner) {
        let Some(parent) = by_pid.get(&owner) else {
            break;
        };
        let parent_stem = exe_stem(&parent.exe_name).to_ascii_lowercase();
        if parent_stem != WEBVIEW2 {
            return parent_stem;
        }
        owner = parent.parent_pid;
    }
    stem
}

fn round_mb(bytes: u64) -> f64 {
    (bytes as f64 / (1024.0 * 1024.0) * 10.0).round() / 10.0
}

/// Agrupa por nome (WebView2 pelo dono), soma o working set do grupo, escolhe
/// como representante o maior processo que não seja WebView2 (ou o maior do
/// grupo, quando só há WebView2) e devolve os maiores por memória.
pub fn group_entries(entries: &[ProcessEntry]) -> Vec<TopProcess> {
    let by_pid: HashMap<u32, &ProcessEntry> =
        entries.iter().map(|entry| (entry.pid, entry)).collect();
    let mut groups: HashMap<String, Vec<&ProcessEntry>> = HashMap::new();
    for entry in entries {
        groups
            .entry(group_key(entry, &by_pid))
            .or_default()
            .push(entry);
    }
    let mut processes: Vec<TopProcess> = groups
        .into_values()
        .map(|mut members| {
            members.sort_by(|a, b| {
                b.working_set_bytes
                    .cmp(&a.working_set_bytes)
                    .then(a.pid.cmp(&b.pid))
            });
            let representative = members
                .iter()
                .find(|member| exe_stem(&member.exe_name).to_ascii_lowercase() != WEBVIEW2)
                .copied()
                .unwrap_or(members[0]);
            let total: u64 = members.iter().map(|member| member.working_set_bytes).sum();
            TopProcess {
                name: exe_stem(&representative.exe_name),
                id: representative.pid,
                memory_mb: round_mb(total),
                process_ids: members.iter().map(|member| member.pid).collect(),
                process_count: members.len(),
                display_name: None,
                publisher: None,
                cpu_percent: None,
                gpu_percent: None,
                icon: None,
                path: None,
                system_kind: None,
                user: None,
            }
        })
        .collect();
    processes.sort_by(|a, b| b.memory_mb.total_cmp(&a.memory_mb).then(a.id.cmp(&b.id)));
    processes.truncate(MAX_TOP_PROCESSES);
    processes
}

/// Working set em bytes; `None` para processo protegido, encerrado ou PID 0.
fn working_set_bytes(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    // SAFETY: handle próprio, fechado antes de sair; saída zerada com `cb`.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        let ok = GetProcessMemoryInfo(handle, &mut counters, counters.cb).is_ok();
        let _ = CloseHandle(handle);
        ok.then_some(counters.WorkingSetSize as u64)
    }
}

/// Fotografia do Toolhelp32 com o working set de cada processo. Processo
/// protegido ou já encerrado entra com `0` — o PowerShell também mostrava 0.
fn snapshot_entries() -> Vec<ProcessEntry> {
    let mut entries = Vec::new();
    // SAFETY: snapshot próprio, fechado no fim; `entry` com dwSize preenchido.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return entries;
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
            let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            entries.push(ProcessEntry {
                pid: entry.th32ProcessID,
                parent_pid: entry.th32ParentProcessID,
                exe_name,
                working_set_bytes: working_set_bytes(entry.th32ProcessID).unwrap_or(0),
            });
            ok = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    entries
}

/// Processos do resumo com caminho, nome de exibição e editor preenchidos —
/// o mesmo contrato que o script PowerShell devolvia em `topProcesses`.
pub fn collect_top_processes() -> Vec<TopProcess> {
    let mut processes = group_entries(&snapshot_entries());
    for process in processes.iter_mut() {
        let path = process_identity::image_path(process.id);
        let (description, company) = match path.as_deref() {
            Some(path) => process_identity::version_strings(path),
            None => (None, None),
        };
        process.display_name = Some(description.unwrap_or_else(|| process.name.clone()));
        process.publisher = company;
        process.path = path;
    }
    processes
}

#[cfg(test)]
mod tests {
    use super::{collect_top_processes, group_entries, ProcessEntry, MAX_TOP_PROCESSES};

    fn entry(pid: u32, parent_pid: u32, exe_name: &str, mb: f64) -> ProcessEntry {
        ProcessEntry {
            pid,
            parent_pid,
            exe_name: exe_name.to_owned(),
            working_set_bytes: (mb * 1024.0 * 1024.0) as u64,
        }
    }

    #[test]
    fn agrupa_webview2_pelo_processo_dono() {
        let entries = vec![
            entry(10, 0, "pulse-windows.exe", 120.0),
            entry(11, 10, "msedgewebview2.exe", 300.0),
            entry(12, 11, "msedgewebview2.exe", 40.0),
            entry(20, 0, "chrome.exe", 500.0),
        ];
        let groups = group_entries(&entries);
        let pulse = groups
            .iter()
            .find(|process| process.name == "pulse-windows")
            .expect("grupo do dono");
        assert_eq!(pulse.id, 10);
        assert_eq!(pulse.process_count, 3);
        // Membros em ordem de working set (o maior primeiro), como no script antigo.
        assert_eq!(pulse.process_ids, vec![11, 10, 12]);
        // 120 + 300 + 40 = 460 MB, e o grupo do WebView2 sozinho não aparece.
        assert_eq!(pulse.memory_mb, 460.0);
        assert!(!groups
            .iter()
            .any(|process| process.name == "msedgewebview2"));
    }

    #[test]
    fn webview2_sem_dono_conhecido_fica_no_proprio_grupo() {
        let entries = vec![
            entry(11, 999, "msedgewebview2.exe", 50.0),
            entry(12, 0, "msedgewebview2.exe", 70.0),
        ];
        let groups = group_entries(&entries);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].name, "msedgewebview2");
        assert_eq!(groups[0].process_count, 2);
        assert_eq!(groups[0].id, 12);
    }

    #[test]
    fn cadeia_de_pais_em_ciclo_nao_trava() {
        // Dois WebView2 que apontam um para o outro: a subida termina na
        // primeira repetição em vez de girar para sempre.
        let entries = vec![
            entry(11, 12, "msedgewebview2.exe", 50.0),
            entry(12, 11, "msedgewebview2.exe", 70.0),
        ];
        let groups = group_entries(&entries);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].name, "msedgewebview2");
        assert_eq!(groups[0].memory_mb, 120.0);
    }

    #[test]
    fn representante_e_o_maior_processo_que_nao_e_webview2() {
        let entries = vec![
            entry(10, 0, "Teams.exe", 40.0),
            entry(11, 10, "msedgewebview2.exe", 900.0),
        ];
        let groups = group_entries(&entries);
        let teams = groups
            .iter()
            .find(|process| process.name == "Teams")
            .expect("grupo do Teams");
        assert_eq!(teams.id, 10);
        assert_eq!(teams.memory_mb, 940.0);
    }

    #[test]
    fn soma_working_set_e_arredonda_em_decimos_de_mb() {
        let entries = vec![entry(1, 0, "app.exe", 1.26), entry(2, 0, "app.exe", 1.26)];
        let groups = group_entries(&entries);
        assert_eq!(groups[0].memory_mb, 2.5);
    }

    #[test]
    fn lista_e_cortada_nos_maiores_por_memoria() {
        let entries: Vec<ProcessEntry> = (0..30)
            .map(|i| entry(i + 1, 0, &format!("app{i}.exe"), (i + 1) as f64))
            .collect();
        let groups = group_entries(&entries);
        assert_eq!(groups.len(), MAX_TOP_PROCESSES);
        assert_eq!(groups[0].name, "app29");
        assert_eq!(groups[24].name, "app5");
    }

    #[test]
    fn coleta_real_mede_o_working_set_do_proprio_processo() {
        let entries = super::snapshot_entries();
        assert!(
            entries.len() > 20,
            "enumeração devolveu {} processos",
            entries.len()
        );
        let own_pid = std::process::id();
        let own = entries
            .iter()
            .find(|entry| entry.pid == own_pid)
            .expect("o processo de teste tem que estar na enumeração");
        // Working set medido de verdade: o binário de teste não tem 0 bytes.
        assert!(
            own.working_set_bytes > 0,
            "working set do próprio processo zerado"
        );
        // O agrupamento real nunca passa do teto e todo membro pertence a um grupo.
        let processes = collect_top_processes();
        assert!(!processes.is_empty() && processes.len() <= MAX_TOP_PROCESSES);
        for process in &processes {
            assert_eq!(process.process_ids.len(), process.process_count);
            assert!(process.process_count >= 1);
        }
    }

    #[test]
    fn coleta_real_preenche_caminho_e_nome_dos_processos_visiveis() {
        let processes = collect_top_processes();
        assert!(
            processes.iter().any(|process| process.path.is_some()),
            "nenhum processo com caminho legível"
        );
        for process in processes.iter().filter(|process| process.path.is_some()) {
            assert!(process.display_name.is_some());
        }
    }
}
