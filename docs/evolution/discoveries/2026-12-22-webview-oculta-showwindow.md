- **2026-12-22 · WebView oculta por `ShowWindow` direto fica `IsVisible=true`: o Chromium segue pintando na bandeja.**
  O `hide()`/`show()` do Tauri chega ao WebView2 como `controller.SetIsVisible(...)` (wry,
  `webview2/mod.rs`), mas três janelas do Pulse escondem/mostram o HWND com `ShowWindow` direto:
  o overlay do assistente (`assistant::overlay::{show,hide}`), o alt-tab (`window_switcher::win_sys`)
  e o caminho sem foco do Runner (`launcher::show_launcher_without_activation`). Nessas janelas o
  controller seguia com a visibilidade antiga — normalmente `true` — mesmo com a janela fora da tela.
  - **Consequência:** `document.visibilityState` continua "visible", animações CSS infinitas
    (`AssistantOverlay.css`: `assistant-dot`, `assistant-shimmer`, `dictation-dot-pulse`) e rAF
    seguem sendo compostos, e `TrySuspend` é recusado (exige `IsVisible = false`). É coerente com a
    atribuição da amostra de repouso: `gpu-process` + um renderer sozinhos somam ~92% da CPU da
    árvore, sem nenhum IPC rodando no log de debug.
  - **Só a `main` suspendia.** `webview_memory::on_window_hidden` recebia `suspend=true` apenas para
    a `main`; flyout, launcher, overlay e alt-tab nem chamavam a função (ou chamavam com `false`).
  - **Correção (issue #136):** `on_window_hidden` sempre marca `SetIsVisible(false)` e chama
    `TrySuspend` (o parâmetro `suspend` saiu), `on_window_shown` marca `SetIsVisible(true)` e faz
    `Resume`; overlay, launcher e alt-tab notificam `webview_memory` nos dois sentidos. O trim de
    WorkingSet continua restrito à `main` (`trims_working_set_on_hide`): popup reabre em seguida e
    não paga o trim.
  - **Guardas:** teste de texto varre `assistant/overlay.rs`, `launcher.rs` e
    `window_switcher/win_sys.rs` exigindo as duas notificações; `only_the_tray_window_trims_working_set`
    trava a política do trim.
  - **Medição em aberto:** o aceite (≤ 2% de um núcleo e WS < 80 MB após 1 h na bandeja) exige o
    binário instalado; no ciclo o app estava em uso (log com `system_overview` a cada 5 s e
    `file_explorer_*` às 20h20–21h11), então a linha de base segue a amostra das 17:03.
