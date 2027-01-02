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
    perPid: has("per-pid"),
    perThread: has("per-thread"),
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

/** Limiar de ruído da atribuição: abaixo de meio por cento de um núcleo o
 * delta de CPU é ruído de amostragem (o counter tem resolução de 15,6 ms). */
const PER_PID_MIN = 0.5;
const PER_PID_LIMIT = 4;

/** Mesma ideia por thread, com limiar menor: numa thread o delta de 15,6 ms
 * num minuto já é 0,26% de um núcleo, e é isso que se quer ver. */
const PER_THREAD_MIN = 0.1;
const PER_THREAD_LIMIT = 6;

/** Rótulo legível da thread: a janela que ela possui (classe + título), quando
 * existe. O dono da janela identifica o laço de UI (ex.: `PulseMacDockLayeredClass`
 * é a thread da Dock); as demais threads do app só têm o nome que o Rust deu
 * (`pulse-custom-dock`, `pulse-top-bar`), lido por `GetThreadDescription`. */
function threadLabels(windows) {
  const labels = new Map();
  if (!Array.isArray(windows)) return labels;
  for (const win of windows) {
    if (!Number.isFinite(win?.tid) || !win.cls) continue;
    const titulo = win.title ? ` · ${win.title}` : "";
    const anterior = labels.get(win.tid);
    // A thread da Barra possui também o tooltip do sistema (`tooltips_class32`)
    // e a janela IME; a janela do próprio app é o rótulo que identifica o laço.
    const proprio = win.cls.startsWith("Pulse");
    if (!anterior || (proprio && !anterior.cls.startsWith("Pulse"))) {
      labels.set(win.tid, { cls: win.cls, text: `${win.cls}${titulo}` });
    }
  }
  return new Map([...labels].map(([tid, item]) => [tid, item.text]));
}

/** Nome que o Rust deu à thread (`Get-ThreadDescription`): `pulse-custom-dock`,
 * `pulse-top-bar`, `pulse-shell-telemetry`. Vem só na última amostra, como as
 * janelas — o nome não muda durante a janela medida. */
function threadNames(names) {
  const out = new Map();
  if (!Array.isArray(names)) return out;
  for (const item of names) {
    if (!Number.isFinite(item?.tid) || !item.name) continue;
    out.set(item.tid, String(item.name));
  }
  return out;
}

/**
 * Quem gastou a CPU dentro do processo do app, por thread.
 *
 * `--per-pid` separa processo (renderer, gpu-process, app); dentro do
 * `pulse-windows` a CPU é de 3–5 threads e medir só o processo não diz qual
 * laço está rodando (timer da Dock, hook de eventos, feed da Barra, hooks de
 * teclado/mouse). A thread sai com o nome que o Rust deu (`thread`) e, quando
 * possui janela, também com a janela dona (`window`); sem nenhum dos dois, só
 * com o tid.
 *
 * Thread que nasceu **durante** a janela fica fora (mesmo critério de
 * `cpuByProcess`): o delta dela é a vida inteira, não consumo da janela.
 */
export function cpuByThread(first, last, elapsed, limit = PER_THREAD_LIMIT) {
  const antes = new Map(
    (Array.isArray(first?.threads) ? first.threads : []).map((item) => [
      `${item.pid}:${item.tid}`,
      item.cpu,
    ]),
  );
  if (!Array.isArray(last?.threads) || !(elapsed > 0)) return [];
  const labels = threadLabels(last.windows);
  const names = threadNames(last.thread_names);

  const out = [];
  for (const item of last.threads) {
    if (!Number.isFinite(item?.tid) || !Number.isFinite(item.cpu)) continue;
    const prev = antes.get(`${item.pid}:${item.tid}`);
    if (!Number.isFinite(prev)) continue;
    const delta = item.cpu - prev;
    if (!(delta > 0)) continue;
    const pct = round((delta / elapsed) * 100, 2);
    if (pct < PER_THREAD_MIN) continue;
    out.push({
      pid: item.pid,
      tid: item.tid,
      cpu_pct_one_core: pct,
      thread: names.get(item.tid),
      window: labels.get(item.tid),
    });
  }
  return out.sort((a, b) => b.cpu_pct_one_core - a.cpu_pct_one_core).slice(0, limit);
}

/**
 * Quem gastou a CPU dentro da família entre a primeira e a última amostra.
 *
 * A soma da árvore (`cpu_pct_one_core`) não diz qual janela/processo puxa o
 * custo: numa amostra de repouso o problema pode ser o renderer de uma janela
 * específica, o `gpu-process` compartilhado ou o próprio `pulse-windows`. Sem
 * isso cada rodada reescreve uma sonda ad hoc para responder "quem gasta".
 *
 * Processo que nasceu **durante** a janela fica fora: o delta dele é tempo de
 * vida inteiro, não consumo da janela (comparar com o `cpu` da amostra
 * anterior daria percentual absurdo).
 */
export function cpuByProcess(first, last, elapsed, limit = PER_PID_LIMIT) {
  const antes = new Map(
    (Array.isArray(first?.detail) ? first.detail : []).map((item) => [item.pid, item]),
  );
  if (!Array.isArray(last?.detail) || !(elapsed > 0)) return [];

  const out = [];
  for (const item of last.detail) {
    const prev = antes.get(item.pid);
    if (!prev) continue;
    const delta = item.cpu - prev.cpu;
    if (!(delta > 0)) continue;
    out.push({
      pid: item.pid,
      name: item.name,
      kind: item.kind,
      cpu_pct_one_core: round((delta / elapsed) * 100, 1),
      ws_mb: round(item.ws ?? 0, 1),
    });
  }
  return out
    .filter((item) => item.cpu_pct_one_core >= PER_PID_MIN)
    .sort((a, b) => b.cpu_pct_one_core - a.cpu_pct_one_core)
    .slice(0, limit);
}

/**
 * Resume as amostras do PowerShell. Mede a árvore inteira do app (o`procs` de
 * cada amostra já vem com raízes + descendentes), não só o executável.
 */
export function summarize(
  rows,
  { label = "idle", processName = "pulse-windows", note = "", perPid = false, perThread = false } = {},
) {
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
    cpu_by_process: perPid && !restarted ? cpuByProcess(first, last, elapsed) : undefined,
    cpu_by_thread: perThread && !restarted ? cpuByThread(first, last, elapsed) : undefined,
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

  if (result.cpu_by_process?.length) {
    lines.push("Por processo (delta da janela):");
    for (const item of result.cpu_by_process) {
      lines.push(
        `  ${pt(item.cpu_pct_one_core)}% de 1 núcleo · pid ${item.pid} · ${item.kind} · ${pt(item.ws_mb)} MB`,
      );
    }
  }

  if (result.cpu_by_thread?.length) {
    lines.push("Por thread (delta da janela):");
    for (const item of result.cpu_by_thread) {
      const rotulo = [item.thread, item.window].filter(Boolean).join(" · ");
      const nome = rotulo ? ` · ${rotulo}` : "";
      lines.push(
        `  ${pt(item.cpu_pct_one_core, 2)}% de 1 núcleo · tid ${item.tid} · pid ${item.pid}${nome}`,
      );
    }
  }

  return lines;
}
