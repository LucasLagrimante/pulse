; Hooks do instalador NSIS do Pulse.
; Motivo: o Pulse fica residente na bandeja. Numa atualização, o NSIS
; executa o desinstalador antigo, que não consegue apagar o Pulse.exe
; travado — e o setup novo aborta com erros em cascata. Estes hooks
; encerram o processo antes de instalar e antes de desinstalar.
; Referência: installerHooks em tauri.conf.json (docs Tauri v2 NSIS).
;
; nsExec::Exec (e não ExecWait): taskkill é app de console e ExecWait abre
; uma janela de terminal por chamada. nsExec roda oculto e empilha o código
; de saída, descartado aqui preservando $0 (o template do Tauri usa $0).
; taskkill retorna nonzero se não houver processo — sem abortar.

!macro PULSE_KILL_HIDDEN IMAGE
  Push $0
  ; Encerra primeiro os processos sem `--dock-watchdog`, preservando o sentinela
  ; do Pulse Shell para que ele restaure a barra de tarefas nativa e a WorkArea
  ; ao detectar a saída do processo principal. Só depois o taskkill /F limpa
  ; eventuais sobras.
  nsExec::Exec `"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$p = @(Get-CimInstance Win32_Process -Filter ('Name=' + [char]39 + '${IMAGE}' + [char]39) -ErrorAction SilentlyContinue); if ($$p.Count -gt 0) { $$w = @($$p | Where-Object { $$_.CommandLine -like '*--dock-watchdog*' }); $$o = @($$p | Where-Object { $$_.CommandLine -notlike '*--dock-watchdog*' }); foreach ($$x in $$o) { Stop-Process -Id $$x.ProcessId -Force -ErrorAction SilentlyContinue }; if ($$w.Count -gt 0) { $$ids = @($$w | ForEach-Object { $$_.ProcessId }); for ($$i = 0; $$i -lt 30; $$i++) { Start-Sleep -Milliseconds 100; if (@(Get-Process -Id $$ids -ErrorAction SilentlyContinue).Count -eq 0) { break } } } }"`
  Pop $0 ; código de saída do PowerShell (ignorado)
  nsExec::Exec '"$SYSDIR\taskkill.exe" /F /IM ${IMAGE} /T'
  Pop $0 ; código de saída do taskkill (ignorado)
  Pop $0 ; restaura $0
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; Encerra instância antiga antes de copiar os arquivos novos.
  !insertmacro PULSE_KILL_HIDDEN "pulse-windows.exe"
  !insertmacro PULSE_KILL_HIDDEN "Pulse.exe"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Garante que o exe não esteja travado ao remover os arquivos.
  !insertmacro PULSE_KILL_HIDDEN "pulse-windows.exe"
  !insertmacro PULSE_KILL_HIDDEN "Pulse.exe"
  ; Desinstalação de verdade (não atualização): remove o modo administrador da
  ; tecla Windows — tarefa agendada PulseWinKeyHook e a cópia protegida em
  ; Arquivos de Programas. Fica fora da pasta do Pulse e exige administrador
  ; (um aviso do UAC, só se o modo estiver instalado).
  ${If} $UpdateMode <> 1
  ${AndIf} ${FileExists} "$PROGRAMFILES64\Pulse WinKey\pulse-windows.exe"
    ExecShellWait "runas" "$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" "-NoProfile -NonInteractive -ExecutionPolicy Bypass -Command $\"Get-ScheduledTask -TaskName 'PulseWinKeyHook' -ErrorAction SilentlyContinue | Stop-ScheduledTask -ErrorAction SilentlyContinue; Get-Process -Name 'pulse-windows' -ErrorAction SilentlyContinue | Where-Object { $$_.Path -like '*\Pulse WinKey\*' } | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 300; Unregister-ScheduledTask -TaskName 'PulseWinKeyHook' -Confirm:$$false -ErrorAction SilentlyContinue; Remove-Item -LiteralPath '$PROGRAMFILES64\Pulse WinKey' -Recurse -Force -ErrorAction SilentlyContinue$\"" SW_HIDE
  ${EndIf}
!macroend
