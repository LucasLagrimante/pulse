#!/usr/bin/env node
/**
 * Bancada de memória e CPU do Pulse instalado (P2-1, sem telemetria).
 *
 * Amostra a FAMÍLIA de processos do app (o executável principal, o
 * `pulse-assistant-host` e o WebView2 descendente — não os apps que o usuário
 * abre pelo launcher, que também ficam filhos do processo principal) e resume
 * WorkingSet, memória privada e tempo de CPU acumulado durante N segundos. O
 * WebView2 é dono de boa parte da memória: somar só `pulse-windows` subestima
 * o consumo pela metade ou mais, e é isso que classifica o app como
 * leve/moderado/pesado. A regra de quais nomes entram em `familyNames`.
 *
 * Uso:
 *   node scripts/mem-baseline.mjs --seconds 30 --label idle
 *   node scripts/mem-baseline.mjs --seconds 15 --label desempenho --append
 *   node scripts/mem-baseline.mjs --seconds 30 --per-pid   # quem gastou a CPU
 *   node scripts/mem-baseline.mjs --seconds 30 --per-thread # e dentro de qual thread
 *
 * Regras (as mesmas do backlog):
 *   - medir com **uma** instância do app aberta e **sem elevação**;
 *   - repouso = app aberto, nenhum módulo recém-aberto, mouse parado;
 *   - janela de 30 s no repouso; 10–15 s por módulo basta para o delta;
 *   - intervalo mínimo de 3500 ms (AGENTS.md §3.3: nada de varrer processos
 *     abaixo do TTL do cache).
 *
 * `--append` grava uma linha em docs/evolution/memory-baseline.jsonl.
 * Nada aqui abre janela, altera config ou fala com o app: só lê contadores do
 * sistema operacional (`Get-Process`/`Get-CimInstance`).
 */
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  BenchError,
  describe,
  familyNames,
  parseArgs,
  parseRows,
  sampleCount,
  summarize,
} from "./lib/mem-baseline-summary.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "..");

let options;
try {
  options = parseArgs(process.argv.slice(2));
} catch (error) {
  if (error instanceof BenchError) {
    console.error(error.message);
    process.exit(error.exitCode);
  }
  throw error;
}

const { processName, seconds, intervalMs, label, note, json, append, perPid, perThread } = options;
const samples = sampleCount(seconds, intervalMs);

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

// `$name` e os números já passaram por validação (regex do executável e
// Number), então dá para interpolar sem escapar nada na string do PowerShell.
const family = familyNames(processName);
const familyList = family.map((name) => `'${name}'`).join(",");
const script = `
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$name = '${processName}'
$exe = $name + '.exe'
$family = @(${familyList})
$count = ${samples}
$interval = ${intervalMs}
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$cores = [Environment]::ProcessorCount
$withThreads = ${perThread ? "$true" : "$false"}
if ($withThreads) {
  Add-Type -Namespace PulseBench -Name Win -MemberDefinition @'
public delegate bool EnumProc(IntPtr h, IntPtr l);
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, System.Text.StringBuilder sb, int n);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder sb, int n);
[DllImport("kernel32.dll", SetLastError=true)] public static extern IntPtr OpenThread(uint access, bool inherit, uint tid);
[DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern int GetThreadDescription(IntPtr h, out string desc);
[DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
'@
}
# As threads do Rust têm nome (pulse-custom-dock, pulse-top-bar, main): o
# GetThreadDescription é o único rótulo que identifica o laço sem janela dona.
# THREAD_QUERY_LIMITED_INFORMATION (0x1000) é recusado por essa API nesta
# máquina; THREAD_ALL_ACCESS (0x1F03FF) devolve o nome.
function Get-ThreadName([int]$tid) {
  $h = [PulseBench.Win]::OpenThread(0x1F03FF, $false, [uint32]$tid)
  if ($h -eq [IntPtr]::Zero) { return '' }
  try {
    $name = ''
    [void][PulseBench.Win]::GetThreadDescription($h, [ref]$name)
    return [string]$name
  } finally { [void][PulseBench.Win]::CloseHandle($h) }
}
function Get-AppTree([string]$exeName) {
  $all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name, CommandLine -ErrorAction SilentlyContinue)
  $seen = New-Object System.Collections.Generic.HashSet[int]
  $queue = New-Object System.Collections.Generic.Queue[int]
  $meta = @{}
  $roots = 0
  foreach ($item in $all) {
    $meta[[int]$item.ProcessId] = $item
    if ([string]::Equals($item.Name, $exeName, [StringComparison]::OrdinalIgnoreCase) -and $seen.Add([int]$item.ProcessId)) {
      $roots++
      $queue.Enqueue([int]$item.ProcessId)
    }
  }
  while ($queue.Count -gt 0) {
    $current = $queue.Dequeue()
    foreach ($item in $all) {
      $childName = ([string]$item.Name).ToLowerInvariant()
      if ([int]$item.ParentProcessId -ne $current) { continue }
      if (-not $family.Contains($childName)) { continue }
      if ($seen.Add([int]$item.ProcessId)) {
        $queue.Enqueue([int]$item.ProcessId)
      }
    }
  }
  $kinds = @{}
  foreach ($procId in $seen) {
    $info = $meta[[int]$procId]
    $kind = 'app'
    if ($null -ne $info) {
      $cmd = [string]$info.CommandLine
      if ([string]::Equals($info.Name, 'msedgewebview2.exe', [StringComparison]::OrdinalIgnoreCase)) {
        if ($cmd -match '--type=([a-z-]+)') { $kind = $Matches[1] } else { $kind = 'browser' }
      } elseif ([string]::Equals($info.Name, 'pulse-assistant-host.exe', [StringComparison]::OrdinalIgnoreCase)) {
        $kind = 'voice-host'
      } elseif ($cmd -match '--(win-key-hook|hotkey-hook|dock-watchdog)') {
        $kind = $Matches[1]
      }
    }
    $kinds[[int]$procId] = $kind
  }
  return @{ Ids = @($seen); Roots = $roots; Kinds = $kinds }
}
for ($i = 0; $i -lt $count; $i++) {
  $tree = Get-AppTree $exe
  $ws = 0; $priv = 0; $cpu = 0.0; $alive = 0
  $detail = @()
  foreach ($procId in $tree.Ids) {
    $p = Get-Process -Id $procId -ErrorAction SilentlyContinue
    if ($null -eq $p) { continue }
    $alive++
    $ws += $p.WorkingSet64
    $priv += $p.PrivateMemorySize64
    $cpu += $p.TotalProcessorTime.TotalSeconds
    $detail += [pscustomobject]@{
      pid  = [int]$procId
      name = [string]$p.ProcessName
      kind = [string]$tree.Kinds[[int]$procId]
      cpu  = [math]::Round($p.TotalProcessorTime.TotalSeconds, 2)
      ws   = [math]::Round($p.WorkingSet64 / 1MB, 1)
    }
  }
  $line = [pscustomobject]@{
    t        = (Get-Date).ToUniversalTime().ToString('o')
    procs    = $alive
    roots    = $tree.Roots
    ws       = [math]::Round($ws / 1MB, 2)
    priv     = [math]::Round($priv / 1MB, 2)
    cpu      = [math]::Round($cpu, 2)
    elevated = $isAdmin
    cores    = $cores
    detail   = $detail
  }
  if ($withThreads) {
    $threads = @()
    foreach ($d in $detail) {
      if ($d.kind -ne 'app') { continue }
      $tp = Get-Process -Id $d.pid -ErrorAction SilentlyContinue
      if ($null -eq $tp) { continue }
      foreach ($th in $tp.Threads) {
        $threads += [pscustomobject]@{
          pid = [int]$d.pid
          tid = [int]$th.Id
          cpu = [math]::Round($th.TotalProcessorTime.TotalSeconds, 3)
        }
      }
    }
    $line | Add-Member -NotePropertyName threads -NotePropertyValue $threads
    if ($i -eq ($count - 1)) {
      $names = @()
      foreach ($th in $threads) {
        $tn = Get-ThreadName ([int]$th.tid)
        if ($tn) { $names += [pscustomobject]@{ tid = [int]$th.tid; name = $tn } }
      }
      $line | Add-Member -NotePropertyName thread_names -NotePropertyValue @($names)
      $wins = New-Object System.Collections.ArrayList
      $ids = @($tree.Ids)
      $cb = [PulseBench.Win+EnumProc]{
        param($h, $l)
        $p = 0
        $tid = [PulseBench.Win]::GetWindowThreadProcessId($h, [ref]$p)
        if ($ids -contains [int]$p) {
          $c = New-Object System.Text.StringBuilder 128
          [void][PulseBench.Win]::GetClassName($h, $c, 128)
          $t = New-Object System.Text.StringBuilder 128
          [void][PulseBench.Win]::GetWindowText($h, $t, 128)
          [void]$wins.Add([pscustomobject]@{ tid = [int]$tid; cls = $c.ToString(); title = $t.ToString() })
        }
        return $true
      }
      [void][PulseBench.Win]::EnumWindows($cb, [IntPtr]::Zero)
      $line | Add-Member -NotePropertyName windows -NotePropertyValue @($wins)
    }
  }
  ConvertTo-Json -InputObject $line -Compress -Depth 4
  if ($i -lt ($count - 1)) { Start-Sleep -Milliseconds $interval }
}
`;

let raw;
try {
  raw = execFileSync(
    shell,
    [
      "-NoProfile",
      "-NonInteractive",
      "-ExecutionPolicy",
      "Bypass",
      "-EncodedCommand",
      Buffer.from(script, "utf16le").toString("base64"),
    ],
    {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      timeout: (seconds + 60) * 1000,
    },
  );
} catch (error) {
  console.error(`Falha ao amostrar processos: ${error.message}`);
  process.exit(2);
}

let result;
try {
  result = summarize(parseRows(raw), { label, processName, note, perPid, perThread });
} catch (error) {
  if (error instanceof BenchError) {
    console.error(error.message);
    process.exit(error.exitCode);
  }
  throw error;
}

if (json) {
  console.log(JSON.stringify(result));
} else {
  for (const line of describe(result)) console.log(line);
}

if (append) {
  const out = join(root, "docs", "evolution", "memory-baseline.jsonl");
  mkdirSync(dirname(out), { recursive: true });
  appendFileSync(out, `${JSON.stringify(result)}\n`, "utf8");
  if (!json) console.log(`Registrado em ${out.replace(/\\/g, "/")}`);
}
