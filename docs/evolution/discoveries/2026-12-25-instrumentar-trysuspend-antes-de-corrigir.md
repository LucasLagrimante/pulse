- **2026-12-25 · "TrySuspend não segura depois do show" só se resolve instrumentando dois pontos.**
  As duas pontas do ciclo esconder→retomar descartam o retorno: `on_window_hidden` chamava
  `TrySuspend` com handler `|_, _| Ok(())` e os ganchos `Focused(true)`/`Resized` de `lib.rs`
  retomavam o WebView2 sem deixar rastro. Com isso, uma amostra de repouso em 26–30% de um núcleo
  não separa **suspend recusado** (HRESULT do callback) de **resume fora de hora** (janela oculta
  retomada por foco/resize) — e os dois defeitos pedem correções opostas.
  - O que entrou: três eventos no log de debug (`webview_memory::hidden`, `::suspend`, `::resume`),
    com HRESULT e `isSuccessful` no callback do `TrySuspend` via `suspend_summary` (função pura,
    testada com controle negativo: 0x8007139F acusa "recusado", `isSuccessful=false` acusa "não
    suspendeu") e o motivo no resume (`show`/`focus`/`resize`) via `resume_with_reason`, que os
    ganchos de `lib.rs` usam direto; `on_window_shown` fica como wrapper para os outros chamadores.
  - Regra que fica: **quando o dado que separa duas hipóteses não é logado, instrumente antes de
    propor correção.** Um teste de varredura em `webview_memory.rs` trava os três nomes de evento —
    a instrumentação revertida por engano reprova no gate, não numa amostra de CPU dias depois.
    A varredura lê só a metade antes de `#[cfg(test)]` (`split` + guarda de que o recorte encurtou):
    ler o arquivo inteiro deixa o teste vacuamente verdadeiro, porque os literais procurados vivem
    no corpo do próprio teste.
  - Limite conhecido: `record_message` só grava com o modo Debug ligado (como o resto do log) e a
    instrumentação só chega ao binário com a release da `main`; a próxima amostra tem de ser no
    mesmo estado (app na bandeja **depois** de mostrar e esconder) e do mesmo boot das anteriores.
