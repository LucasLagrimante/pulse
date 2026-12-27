- **2026-12-27 · Ditado deixa o host de voz com 1,2 GB privados residentes até o app fechar.**
  A amostra de repouso da v1.16.7 às 14:05 BRT (sessão de 10:09, janela `main` nunca exibida)
  deu 1648 MB privados com 1,2–1,4% de um núcleo — o `WorkingSet` de 128 MB escondia o problema
  porque o Windows já tinha pagado a memória para fora. A atribuição por PID mostrou onde ele
  mora: `pulse-assistant-host` com **1240 MB privados** (WS 3,9 MB), nascido às 11:57:10 com o
  primeiro `dictation_start` do dia; os WebView2 somavam ~180 MB.
  - Mecanismo: o estado `unloaded` do overlay nasce `true` (`Session` criado em `with()`) e só
    `reset_state` o zera. O ditado usa o mesmo processo de voz por outro caminho
    (`dictation::start` → `cancel_for_external`, que é `update()`, não `reset_state`) e os eventos
    do host nem chegam à sessão (`dictation::on_host_event` devolve `true`). A condição do tick
    (`!s.unloaded && phase == "idle" && idle > 90s`) fica falsa para sempre e o descarregamento
    automático não roda nunca; só `restart`/`shutdown` derrubam o host.
  - O log confirma o caminho sem depender de inferência: hoje só existem `dictation_hotkey_register`
    e `dictation_start` (nenhum evento de sessão), 4 ditados entre 11:57 e 12:22, e duas horas
    depois o host seguia vivo no mesmo PID. As 6 linhas `dictation_host_unloaded` de 12-25 eram
    erro (`host_exit` no meio do ditado), não descarregamento por ociosidade: esse caminho não
    registra nada.
  - Por que importa: o "salto para ~1,68 GB privados" que a decisão da issue #136 pediu para
    eliminar é este host mal marcado, não o `TrySuspend` da `main`. A meta revisada (≤ 450–500 MB
    privados) só fecha com o descarregamento funcionando no caminho do ditado.
  - Correção: `should_unload_voice(unloaded, phase, idle, dictation_active)` puro (com controle
    negativo: ditado ativo também segura o descarregamento, para não derrubar o host durante uma
    gravação) e `session::note_host_activity()` chamado em `dictation::set_state`, zerando
    `unloaded` e reiniciando os 90 s a partir da última transição do ditado.
  - Regra que fica: amostra de repouso precisa da atribuição por PID **sempre** — `WorkingSet`
    baixo com `privada` alta é memória paga, e o total não diz qual processo a segura.
