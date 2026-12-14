- **2026-12-11 · image_path: os wrappers restantes saem do launcher, áudio e reunião.**
  O item #72 fechou o proxy da bandeja, mas a nota do QA no PR #77 apontou cinco cópias
  sobreviventes de `OpenProcess` + `QueryFullProcessImageNameW` fora do `process_identity`
  (`launcher::focus`, `launcher::win_key` em duas funções, `audio::process_exe_path` e
  `assistant::meeting::detect::process_binary_name`) — três com buffer de 512 u16, o mesmo
  `ERROR_INSUFFICIENT_BUFFER` silencioso em instalação de caminho fundo. A rodada consolidou os
  cinco em `process_identity::image_path(pid)` (wrapper público que delega ao nativo e concentra
  o critério "sem pasta → `None`"), sem tocar nos arquivos do PR #77 para o merge não conflitar:
  `git diff --stat` = 5 arquivos, +47/−126.
  Pitfalls que a extração custou: (1) `OpenProcess` no módulo `platform` do `win_key` não servia
  só ao `is_pulse_process` — também abria o processo pai com `PROCESS_SYNCHRONIZE`, então remover
  o símbolo do import derrubou o clippy com `E0425` e a correção foi recolocá-lo, não trocar a
  chamada; (2) a assinatura original recebia `HANDLE` (`is_start_menu_host(process)`), mas o
  wrapper compartilhado é por PID — o call site já tinha o `pid` e passou a receber o dele,
  mantendo o `OpenProcess` só para o teste de elevação que vem depois; (3) os imports de
  `Threading` em `audio.rs` e `detect.rs` existiam apenas por causa da cópia local, e o
  `HANDLE`/`PWSTR`/`CloseHandle` viraram mortos junto. Depois de #72 e #77 mergeados, a varredura
  `rg -n "QueryFullProcessImageNameW" src-tauri/src` deve mostrar só `process_identity.rs` —
  quando mostrar, vale travar o invariante com teste de varredura de fonte.
