/**
 * Lógica pura da bancada de memória/CPU (P2-1).
 *
 * Fica separada do script para poder ser testada sem PowerShell: parsing de
 * argumentos, contagem de amostras e o resumo da janela (estatística, delta de
 * CPU e detecção de reinício).
 */

/** AGENTS.md §3.3: nada de varrer processos abaixo do TTL do cache. */
export const MIN_INTERVAL_MS = 3500;

const PROCESS_NAME = /^[A-Za-z0-9_.-]+$/;

export class BenchError extends Error {
  constructor(message, exitCode = 2) {
    super(message);
    this.name = "BenchError";
    this.exitCode = exitCode;
  }
}

export function parseArgs(argv = []) {
  const has = (name) => argv.includes(`--${name}`);
  const flag = (name, fallback) => {
    const index = argv.indexOf(`--${name}`);
    if (index < 0) return fallback;
    const value = argv[index + 1];
    return value && !value.startsWith("--") ? value : true;
  };

  const processName = String(flag("process", "pulse-windows"));
  const seconds = Number(flag("seconds", "30"));
  const intervalMs = Math.round(Number(flag("interval", String(MIN_INTERVAL_MS))));

  if (!PROCESS_NAME.test(processName)) {
    throw new BenchError("--process aceita só o nome do executável (letras, números, _ . -).");
  }
  if (!Number.isFinite(seconds) || seconds <= 0) {
    throw new BenchError("Use --seconds > 0.");
  }
  if (!Number.isFinite(intervalMs) || intervalMs < MIN_INTERVAL_MS) {
    throw new BenchError(
      `Use --interval >= ${MIN_INTERVAL_MS} ms: varrer processos abaixo do TTL do cache viola o §3.3 do AGENTS.md.`,
    );
  }

  return {
    processName,
    seconds,
    intervalMs,
    label: String(flag("label", "idle")),
    note: String(flag("note", "")),
    json: has("json"),
    append: has("append"),
  };
}

/**
 * Executáveis que compõem a árvore medida. Não é "todo descendente": o
 * `pulse-windows` é pai também dos apps que o usuário abre pelo launcher/dock
 * (VS Code, Hermes, terminal), e a subárvore deles domina a soma — na medição
 * de 2026-12-17 a árvore crua tinha 68 processos / 8,2 GB privados, dos quais
 * VSCode+Hermes eram 6,4 GB e o Pulse de fato ~4,8 GB (3,9 GB do host de voz).
 * Medir a árvore crua transforma "quem o usuário abriu hoje" em baseline.
 */
const WEBVIEW2 = "msedgewebview2.exe";
const PULSE_HELPERS = ["pulse-assistant-host.exe"];

export function familyNames(processName = "pulse-windows") {
  if (!PROCESS_NAME.test(processName)) {
    throw new BenchError("--process aceita só o nome do executável (letras, números, _ . -).");
  }
  const names = [`${processName}.exe`.toLowerCase(), ...PULSE_HELPERS, WEBVIEW2];
  return [...new Set(names)];
}

export function sampleCount(seconds, intervalMs) {
  return Math.max(2, Math.floor((seconds * 1000) / intervalMs) + 1);
}

export function parseRows(raw) {
  return String(raw)
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.startsWith("{"))
    .map((line) => {
      try {
        return JSON.parse(line);
      } catch {
        return null;
      }
    })
    .filter(Boolean);
}

const round = (value, digits = 1) => Number(value.toFixed(digits));

function stat(rows, key) {
  const values = rows.map((row) => row[key]).filter((value) => Number.isFinite(value));
  const sum = values.reduce((acc, value) => acc + value, 0);
  return { min: Math.min(...values), avg: sum / values.length, max: Math.max(...values) };
}

/**
 * Resume as amostras do PowerShell. Mede a árvore inteira do app (o`procs` de
 * cada amostra já vem com raízes + descendentes), não só o executável.
 */
export function summarize(rows, { label = "idle", processName = "pulse-windows", note = "" } = {}) {
  if (!Array.isArray(rows) || rows.length < 2) {
    throw new BenchError(`Amostras insuficientes (${rows?.length ?? 0}). O app está aberto?`);
  }

  const withApp = rows.filter((row) => row.procs > 0);
  if (withApp.length === 0) {
    throw new BenchError(
      `Nenhum processo "${processName}" encontrado. Abra o Pulse (sem elevação) antes de medir.`,
    );
  }
  if (withApp[0].elevated) {
    throw new BenchError(
      "Sessão elevada: meça com o app aberto por um usuário comum (o backlog proíbe medir elevado).",
      3,
    );
  }

  const first = withApp[0];
  const last = withApp[withApp.length - 1];
  const elapsed = (Date.parse(last.t) - Date.parse(first.t)) / 1000;
  const cores = first.cores || 1;
  const cpuDelta = last.cpu - first.cpu;
  // Reinício no meio da janela zera o contador de CPU por processo: o delta
  // fica negativo e o percentual seria uma mentira numérica.
  const restarted = !(cpuDelta >= 0);

  const ws = stat(withApp, "ws");
  const priv = stat(withApp, "priv");
  const processes = Math.max(...withApp.map((row) => row.procs));
  const roots = Math.max(...withApp.map((row) => row.roots ?? row.procs));

  return {
    at: new Date().toISOString(),
    label,
    process: processName,
    window_s: round(elapsed, 1),
    samples: withApp.length,
    processes,
    roots,
    cores,
    ws_mb: { min: round(ws.min), avg: round(ws.avg), max: round(ws.max) },
    private_mb: { min: round(priv.min), avg: round(priv.avg), max: round(priv.max) },
    cpu_pct_all_cores: restarted || elapsed <= 0 ? null : round((cpuDelta / (elapsed * cores)) * 100, 2),
    cpu_pct_one_core: restarted || elapsed <= 0 ? null : round((cpuDelta / elapsed) * 100, 1),
    restarted: restarted || undefined,
    elevated: false,
    note: note || undefined,
  };
}

const pt = (value, digits = 1) => value.toFixed(digits).replace(".", ",");

export function describe(result) {
  const descendants = Math.max(0, result.processes - result.roots);
  const tree =
    descendants > 0
      ? `${result.processes} processos: ${result.roots} raiz + ${descendants} descendentes`
      : `${result.processes} processos`;
  const lines = [
    `Memória/CPU · ${result.process} · ${result.label} · ${pt(result.window_s, 1)} s (${result.samples} amostras, ${tree}, ${result.cores} núcleos)`,
    `WorkingSet  mín ${pt(result.ws_mb.min)}  méd ${pt(result.ws_mb.avg)}  máx ${pt(result.ws_mb.max)} MB`,
    `Privada     mín ${pt(result.private_mb.min)}  méd ${pt(result.private_mb.avg)}  máx ${pt(result.private_mb.max)} MB`,
  ];

  if (result.restarted) {
    lines.push("CPU         não medida: a árvore reiniciou no meio da janela");
  } else {
    lines.push(
      `CPU         ${pt(result.cpu_pct_all_cores, 2)}% de todos os núcleos (${pt(result.cpu_pct_one_core)}% de um núcleo) em ${pt(result.window_s, 1)} s`,
    );
    if (result.cpu_pct_all_cores > 5) {
      lines.push("Aviso: CPU alta para repouso — confira se há animação, varredura ou módulo carregando.");
    }
  }

  return lines;
}
