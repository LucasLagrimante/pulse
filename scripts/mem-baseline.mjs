#!/usr/bin/env node
/**
 * Bancada de memória e CPU do Pulse instalado (P2-1, sem telemetria).
 *
 * Amostra os processos do app rodando (WorkingSet, memória privada e tempo de
 * CPU acumulado) durante N segundos e resume o que foi medido. Serve para o
 * baseline de repouso (aba parada) e para o custo de cada módulo aberto: abre o
 * módulo na janela do app, roda a bancada com `--label <modulo>` e o número
 * entra na série.
 *
 * Uso:
 *   node scripts/mem-baseline.mjs --seconds 30 --label idle
 *   node scripts/mem-baseline.mjs --seconds 15 --label desempenho --append
 *
 * Regras (as mesmas do backlog):
 *   - medir com **uma** instância do app aberta e **sem elevação**;
 *   - repouso = app aberto, nenhum módulo recém-aberto, mouse parado;
 *   - janela de 30 s no repouso; 10–15 s por módulo basta para o delta.
 *
 * `--append` grava uma linha em docs/evolution/memory-baseline.jsonl.
 * Nada aqui abre janela, altera config ou fala com o app: só lê contadores do
 * sistema operacional (`Get-Process`).
 */
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "..");

const argv = process.argv.slice(2);
const has = (name) => argv.includes(`--${name}`);
const flag = (name, fallback) => {
  const index = argv.indexOf(`--${name}`);
  if (index < 0) return fallback;
  const value = argv[index + 1];
  return value && !value.startsWith("--") ? value : true;
};

const processName = String(flag("process", "pulse-windows"));
const seconds = Number(flag("seconds", "30"));
const intervalMs = Number(flag("interval", "1000"));
const label = String(flag("label", "idle"));
const note = String(flag("note", ""));
const json = has("json");
const append = has("append");

if (!/^[A-Za-z0-9_.-]+$/.test(processName)) {
  console.error("--process aceita só o nome do executável (letras, números, _ . -).");
  process.exit(2);
}

if (!Number.isFinite(seconds) || seconds <= 0 || !Number.isFinite(intervalMs) || intervalMs < 250) {
  console.error("Use --seconds > 0 e --interval >= 250 ms.");
  process.exit(2);
}

const samples = Math.max(2, Math.floor((seconds * 1000) / intervalMs) + 1);

function powershell() {
  if (process.platform === "win32") return "powershell.exe";
  for (const candidate of [
    "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe",
    "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/pwsh.exe",
  ]) {
    if (existsSync(candidate)) return candidate;
  }
  return null;
}

const shell = powershell();
if (!shell) {
  console.error("Esta bancada mede o app Windows instalado: rode no Windows ou no WSL com /mnt/c montado.");
  process.exit(2);
}

// Nome do processo entra por variável de ambiente para não interpolar nada no
// script PowerShell (evita escapar aspas em cima de -Command).
const script = `
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$name = '${processName}'
$count = ${samples}
$interval = ${intervalMs}
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$cores = [Environment]::ProcessorCount
for ($i = 0; $i -lt $count; $i++) {
  $procs = @(Get-Process -Name $name -ErrorAction SilentlyContinue)
  $ws = 0; $priv = 0; $cpu = 0.0
  foreach ($p in $procs) {
    $ws += $p.WorkingSet64
    $priv += $p.PrivateMemorySize64
    $cpu += $p.TotalProcessorTime.TotalSeconds
  }
  $line = [pscustomobject]@{
    t        = (Get-Date).ToUniversalTime().ToString('o')
    procs    = $procs.Count
    ws       = [math]::Round($ws / 1MB, 2)
    priv     = [math]::Round($priv / 1MB, 2)
    cpu      = [math]::Round($cpu, 2)
    elevated = $isAdmin
    cores    = $cores
  }
  ConvertTo-Json -InputObject $line -Compress
  if ($i -lt ($count - 1)) { Start-Sleep -Milliseconds $interval }
}
`;

let raw;
try {
  raw = execFileSync(shell, ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand",
    Buffer.from(script, "utf16le").toString("base64")], {
    encoding: "utf8",
    env: { ...process.env, PULSE_MEM_PROCESS: processName },
    stdio: ["ignore", "pipe", "pipe"],
    timeout: (seconds + 60) * 1000,
  });
} catch (error) {
  console.error(`Falha ao amostrar processos: ${error.message}`);
  process.exit(2);
}

const rows = raw
  .split(/\r?\n/)
  .map((line) => line.trim())
  .filter((line) => line.startsWith("{"))
  .map((line) => {
    try { return JSON.parse(line); } catch { return null; }
  })
  .filter(Boolean);

if (rows.length < 2) {
  console.error(`Amostras insuficientes (${rows.length}). O app está aberto?`);
  process.exit(2);
}

const withApp = rows.filter((row) => row.procs > 0);
if (withApp.length === 0) {
  console.error(`Nenhum processo "${processName}" encontrado. Abra o Pulse (sem elevação) antes de medir.`);
  process.exit(2);
}

if (withApp[0].elevated) {
  console.error("Sessão elevada: meça com o app aberto por um usuário comum (o backlog proíbe medir elevado).");
  process.exit(3);
}

const first = withApp[0];
const last = withApp[withApp.length - 1];
const elapsed = (Date.parse(last.t) - Date.parse(first.t)) / 1000;
const cpuDelta = last.cpu - first.cpu;
const cores = first.cores || 1;

const stat = (key) => {
  const values = withApp.map((row) => row[key]).filter((value) => Number.isFinite(value));
  const sum = values.reduce((acc, value) => acc + value, 0);
  return { min: Math.min(...values), avg: sum / values.length, max: Math.max(...values) };
};

const ws = stat("ws");
const priv = stat("priv");
const procs = Math.max(...withApp.map((row) => row.procs));
const cpuAll = elapsed > 0 ? (cpuDelta / (elapsed * cores)) * 100 : 0;
const cpuOne = elapsed > 0 ? (cpuDelta / elapsed) * 100 : 0;

const round = (value, digits = 1) => Number(value.toFixed(digits));
const pt = (value, digits = 1) => value.toFixed(digits).replace(".", ",");

const result = {
  at: new Date().toISOString(),
  label,
  process: processName,
  window_s: round(elapsed, 1),
  samples: withApp.length,
  processes: procs,
  cores,
  ws_mb: { min: round(ws.min), avg: round(ws.avg), max: round(ws.max) },
  private_mb: { min: round(priv.min), avg: round(priv.avg), max: round(priv.max) },
  cpu_pct_all_cores: round(cpuAll, 2),
  cpu_pct_one_core: round(cpuOne, 1),
  elevated: false,
  note: note || undefined,
};

if (json) {
  console.log(JSON.stringify(result));
} else {
  console.log(`Memória/CPU · ${processName} · ${label} · ${pt(elapsed, 1)} s (${withApp.length} amostras, ${procs} processos, ${cores} núcleos)`);
  console.log(`WorkingSet  mín ${pt(ws.min)}  méd ${pt(ws.avg)}  máx ${pt(ws.max)} MB`);
  console.log(`Privada     mín ${pt(priv.min)}  méd ${pt(priv.avg)}  máx ${pt(priv.max)} MB`);
  console.log(`CPU         ${pt(cpuAll, 2)}% de todos os núcleos (${pt(cpuOne)}% de um núcleo) em ${pt(elapsed, 1)} s`);
  if (cpuAll > 5) console.log("Aviso: CPU alta para repouso — confira se há animação, varredura ou módulo carregando.");
}

if (append) {
  const out = join(root, "docs", "evolution", "memory-baseline.jsonl");
  mkdirSync(dirname(out), { recursive: true });
  appendFileSync(out, `${JSON.stringify(result)}\n`, "utf8");
  if (!json) console.log(`Registrado em ${out.replace(/\\/g, "/")}`);
}
