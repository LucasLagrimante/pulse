- **2026-12-26 · Teto de 10 MiB do log de debug cala o resto do dia; silêncio no arquivo parece estado limpo.**
  O laço de foco do `tray-flyout` (32.932 eventos em 3 min 24 s na sessão 1.16.4 de 12:39:20) encheu
  `debug-2026-12-26.jsonl` até 10.485.965 bytes (teto 10 MiB) às 12:42:44. A partir daí `persist_entry`
  cai no `metadata >= MAX_LOG_FILE_BYTES` e **retorna sem gravar** — nenhum evento novo pelo resto do
  dia, nem `peripheral_battery` (~17 s), com o app vivo (mesmos PIDs, `debug-mode`=1,
  `win-key-trace.log` escrevendo 2h depois). O arquivo do dia normal ocupa ~2 MB; o laço consumiu o
  teto sozinho.
  - Por que importa: a aceite da #136 lê `webview_memory::resume`/`hidden`/`suspend` no JSONL diário.
    Arquivo saturado não tem esses eventos e a ausência passa por "não houve resume" — é o mesmo
    falso limpo que a instrumentação da #144/#145 existe para evitar, agora na camada de persistência.
  - Correção (issue #148): rotacionar em vez de calar — `debug-AAAA-MM-DD.1.jsonl`…`.4.jsonl` depois
    do base cheio (disco limitado a 50 MB/dia), `next_log_file` escolhendo a primeira rotação abaixo
    do teto e devolvendo `None` quando todas encheram, `log_date_from_name` para a poda reconhecer
    base e rotações. Testes puros com controle negativo (cheio → próxima rotação; todas cheias →
    `None`; rotação com folga volta a aceitar; `notas.jsonl` e `debug-<x>.txt` não são log diário).
  - Regra que fica: **ao ler amostra de repouso, confira o tamanho do `debug-AAAA-MM-DD.jsonl` antes
    de concluir ausência de laço** — e log com teto de arquivo precisa rotacionar, não descartar.
