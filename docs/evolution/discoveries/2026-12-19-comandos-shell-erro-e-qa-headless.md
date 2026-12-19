- **2026-12-19 · Comando `#[cfg]` de plataforma e painel do Shell só provam erro em jsdom; QA headless não monta o Shell webview.**
  A issue #116 fechou os 8 comandos (9 call sites) que faziam
  `spawn_blocking(...).await.unwrap_or_default()`: panic no worker virava `[]`/default e a tela
  lia como sucesso vazio. O que vale reusar:
  - **Parse do erro no `Result` e registro só na falha nos comandos pollados.** Os 5 comandos da
    Barra/Dock webview são pollados a cada 0,5–8 s; `debug::record_result` grava `Ok` também e o
    log de depuração tem 500 entradas — em modo debug um `Ok` a cada 2 s gira o buffer. Nesses,
    registre só quando `result.is_err()`; nos comandos de ação (lista da Dock, medição de apps
    instalados) use o padrão cheio (`record_result` antes de devolver).
  - **O ramo `#[cfg(not(target_os = "linux"))]` tem de devolver `Ok(default)`.** Trocar o retorno
    para `Result<_, String>` mantém o tipo idêntico nos dois ramos; só o Windows é compilado neste
    host, então `cargo check` não valida o braço Linux — a assinatura igual é o que garante.
  - **Painel do Shell webview não existe no QA headless:** `ShellTopBar`, `ShellDock`,
    `ShellDockWidgets` e `ShellSystemPanels` só montam no Linux; `shadow-clipping-audit`/
    `density-audit` com o `browser-fixture.js` (Windows) nunca os renderizam. A prova de erro nesses
    caminhos é teste jsdom que rejeita `invoke` e afirma `role="alert"` + texto (e o `title` com o
    motivo quando o espaço é um chip). O caminho de sucesso não muda de DOM.
  - **Placeholder desenhado não é estado vazio:** `get_shell_dock_icons` (bloco de letra para ícone
    ausente) e `get_shell_dock_widgets` (`—` por leitura) mantêm o fallback; o erro explícito ficou
    nos 6 comandos cujo vazio escondia a falha (lista da Dock, medição de apps, snapshot da
    Barra/Dock, bandeja, rede).
