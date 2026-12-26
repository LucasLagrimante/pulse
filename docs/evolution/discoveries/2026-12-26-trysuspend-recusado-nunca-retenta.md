- **2026-12-26 · `TrySuspend` recusado deixa a janela marcada como suspensa e nunca re-tenta.**
  `on_window_hidden` marca `mark_suspended` **antes** do `TrySuspend` assíncrono e a entrada
  retorna cedo quando `is_suspended` é verdadeiro. O callback de recusa só gravava
  `record_failure` — não liberava a marca nem re-tentava. Recusa é transitória por contrato do
  WebView2 (página ainda ocupada logo depois de um `show()`), e sem re-tentativa a janela oculta
  ficava viva (renderer + gpu pintando, o padrão medido na #136: 16–30% de um núcleo com o front
  parado) até o próximo `show()`, com o estado rastreado dizendo "suspensa".
  - Por que importa: o estado travado também contamina `should_resume_on_focus` e o ramo
    `Resized` — que passam a achar que há suspensão para retomar — e o trim de WorkingSet da
    `main`, que confere `is_suspended` 450 ms depois. Sem log de re-tentativa, a única linha no
    JSONL era `TrySuspend aceito mas a WebView não suspendeu`/`recusado`, indistinguível de queda
    de energia.
  - Correção: `register_suspend_failure` libera a marca, conta a recusa por label e devolve a
    espera até a próxima tentativa (`suspend_retry_delay`, linear, teto de 4 tentativas); o
    callback agenda `on_window_hidden` de novo na thread própria depois do `sleep` e só se a
    geração não mudou (um `show()` no meio cancela). Sucesso e `resume_with_reason` zeram o
    contador — o orçamento é do período oculto. Evento novo `webview_memory::suspend_retry` no log
    de debug.
  - Medição de hoje: o log de 1.16.4 tem **um** ciclo da `main` (12:39–12:42: `hidden` →
    `suspend` ok → `resume` por `focus`) e nada depois porque arquivo saturou às 12:42:44; o
    binário rodando desde 15:41 é 1.16.5 sem a rotação (o literal `debug-{day}.{rotation}.jsonl`
    não está no `pulse-windows.exe`) e por isso não grava desde o teto de 10 MiB. A leitura do
    ciclo pós-`show()` só existe depois de instalar 1.16.6: a linha `suspend_retry` responde
    "quantas recusas" e `suspend` com `ok` depois dela responde "a re-tentativa pegou".
