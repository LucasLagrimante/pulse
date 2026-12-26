- **2026-12-26 · O laço de foco do `tray-flyout` oculto: suspend aceito, resume fora de hora.**
  A instrumentação de `webview_memory` (1.16.4) respondeu a pergunta que a fez existir: o
  `TrySuspend` **não** é recusado. No boot de 12:39:20 BRT, com o app na bandeja, o `tray-flyout`
  alternou `webview_memory::resume` (motivo `focus`) e `webview_memory::hidden` a ~58 ciclos/s
  durante 3 min 24 s — 32.881 eventos (11.881 `hidden`, 11.881 `resume`, 9.118 `suspend`), 10 MB no
  `debug-2026-12-26.jsonl`, todos com `outcome=ok` ("WebView suspenso", `visivel=true resume=true`).
  `EnumWindows` por PID ao fim do laço: `Tauri Window "Pulse - Painel Rápido"` com
  `IsWindowVisible=false`; o `shell-trace.log` está ocioso no intervalo (nenhum hover do Shell).
  - Causa no código: o gancho `Focused(true)` de `lib.rs` retomava qualquer janela suspensa sem
    conferir visibilidade (o ramo `Resized` ao lado já exigia `is_visible()`), e o `Focused(false)`
    do `tray-flyout` escondia/suspendia mesmo com a janela já oculta. `SetIsVisible(true)` num
    WebView oculto devolve o foco ao topo e o par vira laço.
  - Correção: `should_resume_on_focus(suspended, visible)` puro (controle negativo: suspenso +
    oculto → não retoma) usado no `Focused(true)`, e o `Focused(false)` do flyout só age com a
    janela visível.
  - Regra que fica: **resume de WebView tem de ser condicionado à visibilidade da janela**, como o
    ramo `Resized` já fazia; retomar WebView oculto anula o suspend e realimenta o gancho de foco.
    O laço só aparece no log de debug (modo Debug ligado) e para quando o app é fechado — medir
    repouso sem contar `webview_memory::resume` por motivo esconde o defeito.
