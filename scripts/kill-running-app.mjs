// Encerra a instância do Pulse em execução antes do build.
// No Windows o executável em uso trava o relink (`Access is denied / os error 5`);
// no Linux/macOS encerrar evita conflito de instância única durante testes locais.
//
// ATENÇÃO (Windows / Pulse Shell):
// O Pulse Shell oculta a barra de tarefas nativa do Windows e mantém um processo
// sentinela (`pulse-windows.exe --dock-watchdog <pid>`) que aguarda o término do
// processo principal para restaurar a barra e a WorkArea. Um `taskkill /IM
// pulse-windows.exe /F` direto mata o principal e o sentinela juntos, deixando o
// Windows sem barra de tarefas. Por isso encerramos primeiro apenas os processos
// sem `--dock-watchdog`, aguardamos o sentinela restaurar a barra e encerrar
// sozinho, e só então aplicamos `taskkill /F` como fallback de garantia.
//
// Saída 0 sempre — nunca bloqueia o build.
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";

const TASKLIST_WSL = "/mnt/c/Windows/System32/tasklist.exe";
const TASKKILL_WSL = "/mnt/c/Windows/System32/taskkill.exe";
const POWERSHELL_WSL =
  "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe";
const IMAGE_NAME = "pulse-windows.exe";

const isWin = process.platform === "win32";
const isWsl = !isWin && existsSync(TASKKILL_WSL);

function isWindowsPulseRunning(tasklistBin) {
  try {
    const out = execFileSync(
      tasklistBin,
      ["/FI", `IMAGENAME eq ${IMAGE_NAME}`, "/FO", "CSV", "/NH"],
      { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] },
    );
    return out.toLowerCase().includes(IMAGE_NAME.toLowerCase());
  } catch {
    // Se tasklist falhar, assume que pode estar rodando para não pular o cleanup.
    return true;
  }
}

function stopMainAndWaitForWatchdog(powershellBin) {
  const psScript = [
    `$procs = @(Get-CimInstance Win32_Process -Filter "Name='${IMAGE_NAME}'" -ErrorAction SilentlyContinue)`,
    `if ($procs.Count -eq 0) { exit 0 }`,
    `$watchdogs = @($procs | Where-Object { $_.CommandLine -like '*--dock-watchdog*' })`,
    `$others = @($procs | Where-Object { $_.CommandLine -notlike '*--dock-watchdog*' })`,
    `foreach ($p in $others) { Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue }`,
    `if ($watchdogs.Count -gt 0) {`,
    `  $ids = @($watchdogs | ForEach-Object { $_.ProcessId })`,
    `  for ($i = 0; $i -lt 30; $i++) {`,
    `    Start-Sleep -Milliseconds 100`,
    `    $alive = @(Get-Process -Id $ids -ErrorAction SilentlyContinue)`,
    `    if ($alive.Count -eq 0) { break }`,
    `  }`,
    `}`,
  ].join("; ");

  try {
    execFileSync(
      powershellBin,
      ["-NoProfile", "-NonInteractive", "-Command", psScript],
      { stdio: "ignore", timeout: 10_000 },
    );
  } catch {
    // Fallback para taskkill abaixo.
  }
}

if (isWin || isWsl) {
  const tasklistBin = isWin ? "tasklist" : TASKLIST_WSL;
  const taskkillBin = isWin ? "taskkill" : TASKKILL_WSL;
  const powershellBin = isWin ? "powershell.exe" : POWERSHELL_WSL;

  if (isWindowsPulseRunning(tasklistBin)) {
    stopMainAndWaitForWatchdog(powershellBin);
    // Fallback de garantia: elimina qualquer processo remanescente que travaria o relink.
    try {
      execFileSync(taskkillBin, ["/IM", IMAGE_NAME, "/F"], { stdio: "ignore" });
    } catch {
      // Exit 128 = todos os processos já encerraram limpos (cenário esperado).
    }
    console.log(
      "[kill-running-app] Instância anterior do Pulse (Windows) encerrada.",
    );
  }
}

if (process.platform === "linux" || process.platform === "darwin") {
  try {
    execFileSync("pkill", ["-x", "pulse-windows"], { stdio: "ignore" });
    console.log("[kill-running-app] Instância anterior do Pulse encerrada.");
  } catch {
    // Exit 1 = nenhum processo encontrado: segue o build.
  }
}
