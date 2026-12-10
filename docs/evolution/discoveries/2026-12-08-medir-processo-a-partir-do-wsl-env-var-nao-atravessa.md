- **2026-12-08 · medir processo a partir do WSL: env var não atravessa.** `powershell.exe` chamado
  do WSL não herda variável exportada no bash (só o que está em `WSLENV`), e o parâmetro chegou
  vazio em `Get-Process`. Passe valores interpolados no script (validando o formato antes) ou use
  `-EncodedCommand`, que também resolve o inferno de aspas em cima de `-Command`.
