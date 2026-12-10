# Backlog de evolução — Pulse

Fila única do ciclo diário (skill `pulse-evolution`, worktree `~/projects/pulse-auto`).

**Regras**
- Só o Lucas reordena, promove ou remove itens.
- O ciclo pega o primeiro item aberto do topo, entrega **uma etapa** por dia se o item for grande,
  marca `[x]` com o hash do commit e registra novos achados em "Descobertas".
- Item não executável hoje (depende de decisão) → registrar motivo e passar ao próximo.
- Toda fatia fecha com gate verde e commit próprio na branch `auto/pulse-evolution`.

## P0 — dívida estrutural (maior retorno)

- [x] **P0-1 · App.tsx: 5.109 linhas → shell + views.** (78b953c, 97e3eb6)
  Extrair uma view por etapa (Visão geral, Atividade, Desempenho, Armazenamento, Inicialização,
  Debug), mantendo export público e testes verdes. Pronto quando: App.tsx < 1.500 linhas e
  `npm test` cobre as telas extraídas.
  Fechado em 2026-11-29: App.tsx 5.125 → 1.486 linhas. `TrayFlyout` (1.973 linhas) e os componentes de
  apresentação foram para módulos próprios (78b953c); as sete telas e o chrome do shell viraram
  `src/views/*.tsx` com props explícitas (97e3eb6). A superfície pública segue exportada por
  `App.tsx` (`export *`), então imports antigos continuam válidos; as 73 specs de shell em
  `App.test.tsx` exercitam as telas extraídas.
- [x] **P0-2 · Cores hardcoded fora do design system.** (b99d6ad, ee36926)
  `grep -rE '#[0-9a-fA-F]{3,8}' src --include=*.css --include=*.tsx` e substituir por tokens
  `--neu-*`/`--theme-*`. Violação direta do AGENTS.md §4.4. Pronto quando: zero hex em
  `background/color/border/stroke/fill` e os dois temas validados no QA visual.
  Fechado em 2026-11-28: `hex_hardcoded` 780 → 91, e os 91 que restam são **definições de token**
  em `identity.css` (83), comentários que citam cor (2) e um data-URI de ícone (2). Mapa de
  equivalência por papel (não por valor) descrito no commit b99d6ad; `App.css` ficou com 0 hex.

- [x] **P0-3 · App.css (6.034) + identity.css (4.917): separar por domínio.** (caaf460, 233e9cf, 9ef309e)
  Um arquivo por módulo (já existem `DataTable.css`, `PerformanceModule.css`, etc.);
  consolidar duplicatas e remover regras mortas. Pronto quando: nenhum CSS > 2.000 linhas e
  `npm run build` sem aviso de CSS novo.
  Fechado em 2026-11-30: `App.css` 6.211 → 10 partes e `identity.css` 5.297 → 10 partes em
  `src/styles/app/` e `src/styles/theme/`; o maior arquivo hoje é `theme-overlays.css` (1.802
  linhas) e as duas entradas só declaram a ordem de cascata via `@import`. A divisão é por
  **região contígua**, não por reagrupamento de seletor: o CSS é uma cascata única e mover uma
  regra de domínio inverte quem vence. Cada fronteira fica em profundidade 0 (fora de regra e de
  comentário) e a concatenação das partes reproduz o arquivo original byte a byte.
  Prova de não-regressão sem screenshot: o bundle de CSS do vite saiu idêntico (sha `7cbe0b1`,
  237.534 bytes) ao do `main` antes da divisão; depois de removidas as 9 regras duplicadas ele
  mantém as mesmas 1.923 regras e o mesmo tamanho, com uma única troca de ordem sem concorrente
  de mesma especificidade. Regras mortas: 0 candidatos (detector por token de classe contra todo
  `src/**/*.ts{,x}`). Trava: `src/styles/cssBudget.test.ts` falha se qualquer CSS voltar a passar
  de 2.000 linhas ou se as entradas voltarem a ter regra própria.
- [x] **P0-4 · FileExplorer.tsx (1.883 linhas) → split + testes.** (33fc508)
  Separar árvore, toolbar, preview e hooks; manter props públicas.
  Fechado em 2026-12-01: `FileExplorer.tsx` 1.883 → 354 linhas. `src/explorer/` recebeu
  `types.ts` e `model.ts` (formatadores/comparadores puros), `icons.tsx` e quatro hooks
  (`useExplorerTabs` abas/histórico/carga/busca, `useExplorerActions` abrir/terminal/copiar/fixar,
  `useFilePreview`, `useExplorerDialogs`) mais nove views (`ExplorerTabs`, `Toolbar`, `Sidebar`,
  `ActionBar`, `Banners`, `Entries`, `Preview`, `ContextMenu`, `Dialogs`). O JSX foi movido
  **verbatim** e os nomes de estado/handlers viraram props explícitas; `FileExplorer.tsx` mantém
  `export *` de `types`/`model`, então `./FileExplorer` continua servindo testes e `lazyModules`.
  Testes: `explorer/model.test.ts` (10) e `explorer/ExplorerEntries.test.tsx` (7) cobrem
  comparação de caminho Windows/UNC/POSIX, ordenação, estados vazios/erro e lista × grade.
  Nenhum arquivo de `src/` passa de 2.000 linhas de componente; o maior do front segue
  `App.test.tsx` (3.268, spec).
- [x] **P0-5 · Rust: módulos > 2.500 linhas.** (8c1aa80, 58c0063, 2d0e842)
  `subscription_usage.rs` (2.864), `custom_dock/dock_window.rs` (2.742),
  `peripheral_battery.rs` (2.668): extrair submódulos coesos, sem mudar comportamento.
  Fechado em 2026-12-02: `peripheral_battery.rs` 2.670 → 823 (protocolo HID em
  `peripheral_battery/hid_protocol.rs`, 1.403, e testes em
  `peripheral_battery/tests.rs`, 442); `subscription_usage.rs` 2.864 → 1.209
  (`paths.rs` 195, `codex.rs` 357, `providers.rs` 1.123) mantendo o pai com
  relatório/cache/preferências/scan/comandos e `openrouter_key` reexportado como
  `pub(crate)`; `dock_window.rs` 2.807 → 1.107 com a máquina de estado em
  `custom_dock/dock_window/state.rs` (1.707: DockState e toda a impl mais
  run_dock_thread/run_dock_loop, itens `pub(super)` para o pai). O corte é por
  bloco contíguo, sem `include!` e sem mudar nomes; a visibilidade é o único
  ajuste (`pub(super)` no que o pai consome, campos das structs movidas
  incluídos). Gate Rust em cada fatia: rustfmt + clippy `-D warnings` limpos e
  a suíte de testes verde (482 testes; os dois casos dependentes da máquina
  ficam de fora e são reportados como aviso). df06c06 marcou o teste de áudio
  como dependente da máquina: ele derruba o harness com STATUS_ACCESS_VIOLATION
  nesta máquina desde antes da rodada.
  **Complemento (2026-12-08):** a definição de pronto olha o **maior arquivo** do `src-tauri`, não a
  lista citada — e `custom_dock/topbar.rs` cresceu com a barra do Linux até 2.667 linhas. Dividido
  por bloco contíguo em `custom_dock/topbar/{mod,layout,render,input,menus,events,win32}.rs`:
  2.667 → **624** no pai e maior filho em **752** (`render.rs`, a função de layout/pintura). Só o
  que é consumido de fora virou `pub(crate)` (`resolve_host_exe_path`); métodos movidos ficaram
  `pub(super)`, e os `super::` de dentro dos blocos viraram `crate::custom_dock::` porque descer um
  nível muda o significado. Gate: rustfmt + clippy `-D warnings` + 523 testes.

- [x] **P0-6 · Profundidade cortada: sombra clipada por container com `overflow`.** (abda075)
  Regra em AGENTS.md §4.5. Runner já corrigido (janela opaca `680×520` recortada pelo DWM com
  bisel interno); flyout também. Falta varrer o resto: `.panel`/`.tall-panel` (App.css),
  `.fe-main`/`.fe-sidebar` (FileExplorer), `.dt-table` (DataTable), `.un-modal`,
  `.quota-modal-card`, `.disk-tree-section`, `.tray-flyout-container`.
  Pronto quando: nenhum filho com `--neu-shadow-raised*` estiver em container cujo padding seja
  menor que `|offset| + blur`, e as telas principais (Visão geral, Atividade, Armazenamento,
  Desempenho, Serviços) mostrarem a sombra terminando nos dois temas.
  Medido em 2026-11-30 (`shadow-clipping-audit.mjs`, DOM, não screenshot): **0 sombras cortadas**
  em 9 configurações — app 1440×900 nos dois temas (6 views cada), launcher 680×520 (2 temas),
  flyout 476×796 (2 temas) e as 4 larguras do Shell (áudio 360×380, periféricos 360×320, cotas
  360×350, relógio 340×420). Fundo de `html`/`body`/`#root` casa com a superfície em ambos os
  temas (`rgb(24, 27, 32)` no escuro, `rgb(230, 237, 245)` no claro). O ponto aberto era Serviços
  cair no error boundary sob o fixture, sem mock de IPC.
  Fechado em 2026-12-03: o fixture do browser (`scripts/browser-fixture.js`) ganhou os shapes reais de
  `list_windows_services`, `list_pending_updates`, `list_installed_apps`, `get_uninstall_capabilities`,
  `detect_ai_cli_providers`, `run_remote_access_audit`, `get_network_connections` e
  `get_security_posture` (abda075), e os três módulos que caíam no error boundary passaram a
  renderizar. Re-medido no DOM depois do rebase na main: **0 sombras cortadas** em 26 configurações
  — app 1440×900 nas 9 abas × 2 temas, launcher 680×520 (2 temas), flyout 476×796 (2 temas) e Shell
  em 360×380, 360×320, 360×350 e 340×420 — sem erro de console e com fundo de painel igual à
  superfície nos dois temas. O detector só registra `overflowing` (conteúdo maior que a janela do
  flyout), fora do total por não ser sombra cortada.
  **Critério fixado em código (2026-12-08):** a regra de reserva virou função pura testada em
  `scripts/lib/shadow-clipping.mjs`, com **controle negativo** (sombra `raised` de 26px em container
  sem padding é acusada; 24px cobre pela folga de 2px). Re-medido com o critério documentado — o
  limiar antigo de 12px mascarava cortes entre 12px e a reserva — deu **0 cortadas** em Visão geral,
  Atividade, Desempenho e flyout 476×796, com `invalid: []`. Números, tabela de reservas e as
  guardas contra falso limpo em `docs/evolution/shadow-clipping.md`.

## P1 — qualidade e robustez

- [x] **P1-1 · `unwrap()`/`expect()`/`panic!` em caminho de produção.** (1fcf5df)
  Inventariar por arquivo e converter comandos Tauri para `Result<_, String>` com erro real
  (`debug::record_failure`). Excluir testes e invariantes documentadas.
  Fechado em 2026-12-04: inventário em `docs/evolution/unwrap-audit.md`. A varredura bruta dava
  472 ocorrências, mas 437 estão em `#[cfg(test)]`/specs e só **23** ficavam em código de
  produção — nenhuma delas em comando Tauri (194 comandos, zero `unwrap`/`expect`/`panic!`) e
  nenhum `.lock().unwrap()` restante. Dez foram convertidas para erro propagado ou caminho sem
  pânico: `tray.rs` (parent da pasta de preferências), `assistant/usage_db.rs` (`with_conn`),
  `assistant/vault/chunk.rs` (`flush`, com teste de documento vazio),
  `custom_dock/linux_controls.rs` (`split_terse`), `custom_dock/linux_windows.rs`
  (`with_connection`), `uninstall/footprint.rs` (`measure_one_unix`, 3x) e `splash.rs` (lock do
  handle). As 13 restantes são invariantes documentadas: 12 regex compiladas de literais
  constantes (`assistant/secrets.rs` 11, `subscription_usage.rs` 1) e o `expect` do
  `Builder::run` no bootstrap. A regra para código novo ficou registrada no fim da auditoria.
- [x] **P1-2 · Cobertura de testes dos módulos críticos sem teste.** (b425010)
  Prioridade: `disk_analyzer`, `services`, `startup_inventory`, `quota_history`, `tray`.
  Meta: um teste de comportamento por módulo/etapa, não cobertura cosmética.
  Fechado em 2026-12-04: a premissa do item estava velha — os cinco módulos já somavam 77 testes
  de comportamento (disk 16, services 35, startup 10, quota 6, tray 10). A auditoria cruzou cada
  `fn` de produção com o bloco `#[cfg(test)]` e fechou as 7 lacunas restantes: `normalize_path` /
  `path_is_inside` (fronteira de segmento, caixa e separador — errar aqui rebaixa serviço suspeito
  para "system"), `parse_approved_entries` (nome do `StartupApproved` sem depender de caixa e
  cabeçalho do reg.exe ignorado), `sanitize_percent` / `sanitize_credits` (fora de 0–100 cortado no
  limite, NaN/infinito = ausência de leitura, nunca zero), `shorten_menu_path` (preserva o fim do
  caminho) e `compact_stream_snapshot` (orçamento de nós mantendo os maiores filhos, agregado sem
  perder bytes e item de pendência carregando os totais já medidos). Suíte Rust 508 → 515 testes,
  gate `rust-check fmt clippy test` verde.
- [x] **P1-3 · Payload IPC.** (6428dcc, b5615ec)
  Medir bytes de `get_system_overview` / `get_performance_details` / `start_disk_scan` e cortar
  campos não usados pelo frontend; memoizar seletores caros.
  Fechado em 2026-12-04 com medição real na máquina: `get_system_overview` devolvia **53.920
  bytes** para 25 processos (85% em ícones base64: 45.658 bytes), `get_performance_details`
  **367 bytes** (nada a cortar) e a reconciliação do disco reenviava a árvore inteira do cache
  (1.596.835 bytes numa árvore sintética de 7.381 nós; teto de 32 MB pelo limite do arquivo).
  Cortes: (1) `get_cached_disk_scan` aceita `includeTree` e o frontend só pede a árvore quando ela
  não está em memória — a reconciliação pós-varredura caiu para **92 bytes** de metadados;
  (2) `get_system_overview` aceita `topProcesses` e o flyout do tray, que faz polling a cada 2 s e
  exibe cinco linhas, passou de 53.920 para **11.253 bytes** (-79%). O cache do backend continua
  com o ranking completo e o recorte é só na cópia devolvida ao chamador. Testes: 2 em Rust
  (recorte da visão e metadados sem árvore) e 2 em Vitest (reconciliação com e sem árvore em
  memória). Suíte 515 → 517 Rust e 439 → 441 Vitest.
- [x] **P1-4 · Estados de UI.** (3a054a1, 79cde09, 9ebfe64, 2780284, bc65697)
  Inventariar as telas: loading (skeleton), vazio, erro, indisponível (com motivo), permissão
  negada. Padronizar cabeçalho, tabela e empty state com os componentes existentes.
  Fechado em 2026-12-05: `src/ui/StatePanel.tsx` é o painel único (loading/empty/unavailable/error/
  denied, role por estado, `aria-busy` no loading, `detail` para motivo técnico) e
  `SkeletonText`/`SkeletonRows` o shimmer compartilhado. Adoção em **32 chamadas, 13 arquivos**
  (Serviços, Inicialização, Processos, Explorador, Disco, Desinstalar, Rede, Segurança, Cotas,
  Histórico de cotas, Periféricos, Desempenho, Debug); antes eram ~20 classes `*-empty` com três
  contratos de anúncio diferentes. O layout continua do chamador: a classe do módulo vai em
  `className` e as regras de `.state-panel` vivem em `:where()` (especificidade zero), então
  nenhuma tela perdeu cascata — a padronização é de semântica e estrutura, não reset visual.
  Inventário completo, decisões do que ficou fora (itens de `<li>`, notas de painel de 360px,
  skeleton de tabela, card diagnóstico de ventoinhas) e a regra para código novo em
  `docs/evolution/ui-states.md`. Testes: 9 casos novos em `StatePanel.test.tsx`, suíte 443 → 452.
- [x] **P1-5 · Acessibilidade e teclado.** (2a29c68, 1ba1208, a0224df, e95888c, d9f9055, f5e6675)
  Foco visível, `Esc` em modais, ordem de tab, `aria-label` em ícones, contraste nos dois temas.
  Fechado em 2026-12-05: `src/ui/dialogA11y.ts` concentra as três regras que estavam
  reimplementadas pela metade — `Esc` fecha (respeitando o estado ocupado), o foco entra no
  diálogo e volta ao gatilho, e `Tab` circula dentro do modal — adotado em 13 diálogos (IA do
  disco e dos serviços, cotas, histórico de cotas, confirmação de processo, shell, limpeza de
  disco, desinstalação, DiskFlow, explorador). Popover ancorado usa `trapFocus: false`, porque
  não é modal. Foco visível: a regra global passou a cobrir também link, `[role="button"]`,
  `[tabindex]` e `summary`; dos 22 `outline: none` auditados em 14 CSS, 9 ganharam indicador
  próprio e `src/styles/focusVisible.test.ts` impede `outline: none` sem `:focus-visible` no
  mesmo arquivo. Contraste: `--neu-text-muted` e `--neu-text-caption` estavam em 3,40/2,35
  (claro) e 3,63/2,28 (escuro) sobre as superfícies, abaixo de 4,5:1; os novos valores medem
  no DOM 5,83/4,93 (claro) e 6,05/5,11 (escuro) e `src/ui/themeContrast.test.ts` lê
  `theme-tokens.css` para travar a regra. Limite conhecido: o hook aplica foco no mount, então
  trocar de etapa dentro de um modal deixa o foco no `body` até o primeiro `Tab` (o trap o
  devolve ao primeiro focável). QA headless nos dois temas: `clipped: []` e 0 overflow nas 6 abas.

## P2 — performance e produto

- [ ] **P2-1 · Baseline de memória/CPU do app.** (_em andamento_)
  Medir WorkingSet e CPU em repouso (30 s) e com cada módulo aberto; registrar em
  `docs/evolution/metrics.jsonl`. Só medir com nenhuma instância aberta e sem elevação.
  **Bloqueio no ciclo (2026-12-05):** a medição exige o app rodando com cada módulo aberto, e a
  configuração beta atual tem `customDock` + `dockHideNativeTaskbar` — abrir o app a partir da
  sessão do cron substitui a barra de tarefas do Windows. Fica para sessão manual (ou para quando
  houver harness que suba a janela sem tocar no Shell).
  **Progresso (2026-12-08):** a parte de repouso não precisava esperar o app ser aberto pelo ciclo —
  `scripts/mem-baseline.mjs` amostra a **árvore** de processos do app **já em execução** (raízes por
  nome + descendentes pelo parent chain CIM) só lendo `Get-Process`: nada de janela, config ou IPC.
  Baseline de repouso medido: **13 processos** (4 `pulse-windows` + 9 `msedgewebview2`), WorkingSet
  765,3 MB, privada 545,5 MB, **0,63% de 24 núcleos** (15,0% de um núcleo) em 28,9 s; série em
  `docs/evolution/memory-baseline.jsonl`. Medir só o executável dava 198,4 MB e classificava o app
  como moderado, contra o `heavy` real (>260 MB em `self_memory.rs`). Falta a coluna por módulo, que
  exige dirigir a UI do app instalado — segue para sessão manual, agora com um comando por tela.
  Método, regras e ressalvas em `docs/evolution/memory-baseline.md`.
- [x] **P2-2 · Tempo até primeiro paint.** (b60fe25)
  Medir boot (instrumentação local, sem telemetria) e reduzir chamadas IPC escalonadas.
  Fechado em 2026-12-05: `src/bootTimeline.ts` cronometra o arranque só em memória
  (`performance.mark` + `window.__pulseBoot`) e `scripts/boot-benchmark.mjs` lê essa linha do
  tempo no browser headless. Medido em `dist` + IPC mockado (1440x900): shell monta em 66 ms,
  `boot_complete` em 1.313 ms, **26 → 23 invokes** e a última tarefa de boot cai de **1.065 ms
  para 593 ms** (−44%). Os cinco `setTimeout` fixos (150/300/550/800/950 ms) viraram uma fila em
  série, uma tarefa por janela ociosa (`requestIdleCallback` com teto de 120 ms), e a largada
  deixou de pedir GPU, dispositivos e térmica — payloads nativos que só a aba Desempenho consome
  e que ela carrega ao abrir (a telemetria expandida entrou no ramo da aba). `get_debug_mode`
  saiu de um IPC por navegação para uma leitura no arranque. `boot_complete` não muda porque é
  dominado pelo piso de splash de 1.200 ms (decisão de produto, não de performance). Detalhe e
  tabela antes/depois em `docs/evolution/boot-timeline.md`.

- [x] **P2-3 · Bundle do frontend.** (d4628ea, 16ccb7c)
  `du -sk dist` + análise de chunks; cortar imports pesados e código morto.
  **Medido (sourcemap do entry, bytes atribuídos por módulo):** react-dom 203 kB
  (45,1%, inevitável num único entry), `TrayFlyout` 39,3 kB (8,7%),
  `PerformanceModule` 31,4 kB (7,0%), `App` 21,8 kB. Os dois primeiros só
  deveriam carregar nas janelas/abas que os usam.
  **Feito:** `TrayFlyout` lazy (era `export {…} from` estático no App, que é
  import) e `PerformanceModule` lazy dentro da PerformanceView. Entry
  454,4 → 348,9 kB (gzip 135,2 → 105,8 kB, −23,2%); CSS do entry
  243,6 → 222,4 kB. Nenhum arquivo órfão em `src` (96 arquivos conferidos).
- [x] **P2-4 · Densidade e despoluição visual.** (fechado em 2026-12-07; último commit 696bf13)
  Uma tela por rodada: remover ruído, agrupar ações, hierarquia tipográfica, alinhamento à grade.
  **Feitas:** Segurança (2026-12-05 — 1.842 → 1.766 caracteres, 97 → 95 nós de texto, mesmos 23
  controles); Desempenho (2026-12-06 — 1.400 → 1.163 caracteres, 104 → 93 nós, mesmos 28
  controles); Armazenamento (2026-12-06 — 1.146 → 945 caracteres, 77 → 69 nós, mesmos 33
  controles); Rede e segurança (2026-12-06 — 1.013 → 979 caracteres, 62 → 56 nós, plural real e
  dicas sem zero); Desinstalar programas (2026-12-06 — 963 → 751 caracteres, 63 → 60 nós, mesmos
  23 controles, metodologia no `title` e estatística de zero fora); Visão geral (2026-12-07 — 939 →
  819 caracteres, 72 → 66 nós, mesmos 24 controles, selos e eyebrows redundantes fora); Cotas de IA
  (2026-12-07 — 867 → 685 caracteres, 47 → 43 nós, mesmos 20 controles; eyebrow/h3 duplicados fora
  e três cópias da afirmação de privacidade reduzidas a uma); Serviços e atualizações (2026-12-07 —
  Atualizações 757 → 738 caracteres e 62 → 60 nós; Serviços 1.029 → 975 e 88 → 81; mesmos 22 e 32
  controles; `Total` do resumo, PID e caminho ausentes, `Em segundo plano` e o sufixo `NO TERMINAL`
  fora). Atividade (2026-12-07 — 757 → 685 caracteres, 64 → 63 nós, mesmos 21 controles; título
  do painel sem repetir o módulo, dica de hover no `title` e detalhe da linha sem repetir o nome
  do grupo). Inicialização e segurança (2026-12-07 — 1.349 → 920 caracteres, 85 → 73 nós, mesmos
  20 controles; `browser-fixture.js` passou a devolver itens, metodologia foi para o `title` de um
  ícone de ajuda e o comando completo da linha virou `title` + `sr-only`). Método, panorama por
  tela e resíduos conhecidos em `docs/evolution/visual-density.md`.
  **Resíduo fechado em 2026-12-08:** o texto que sobrava com `(s)`/`(ões)` vinha do backend, que
  entrega resumo de auditoria, aviso de progresso e diagnóstico já montados — 17 frases em 8
  arquivos passaram a usar `crate::plural::contar` e a varredura de `src/copyPlaceholders.test.ts`
  agora lê também os `.rs` de `src-tauri/src`.
- [x] **P2-5 · Paridade de plataforma.** (39450cf, 4c2d4d7)
  Auditar textos de `platformCopy()` e ações Windows-only (ocultar ou marcar indisponível).
  Fechado em 2026-12-05: auditoria do contrato em `docs/evolution/platform-parity.md` —
  **57 chaves**, todas com consumidor, paridade de chaves verificada por teste nos três SO.
  Cinco pontos ainda escreviam texto de Windows fixo: o relógio do Shell oferecia
  "Configurações de data e hora" (comando `open_windows_date_time_settings`, que só existe no
  Windows e sempre errava no Linux), as introduções de "Desinstalar programas" (registro) e
  "Segurança" (RDP/WSLg) e o título de "Arquivos" (Explorador) não passavam por
  `moduleCopyFor`, o hint de rede atribuía ao Windows a falta de bytes por app, o de ventoinha
  atribuía ao Windows a falta de RPM, e `telemetry` usava "Disco C:" como fallback. Novas
  chaves: `fileManagerTitle`, `filesTitle`, `uninstallIntro`, `securityIntro`,
  `activityNetworkHint`, `fanSensorHint`, `clockSettingsLabel`, `canOpenSystemDateTime`.
  Ações Windows-only ficaram documentadas com a guarda de cada uma (UAC, painel de áudio
  legado, `win_key_admin`, Pulse Shell); tela nova que dependa de comando só-Windows agora
  tem a regra explícita: ocultar ou marcar indisponível com motivo. No Windows cada valor
  novo é idêntico ao texto histórico, então nada muda para quem já usa o app instalado.

## Descobertas

- **2026-12-09 · `App.test.tsx` dividido por tela: 3.372 → maior spec de 2.030 linhas em seis arquivos.**
  O maior arquivo do front era o spec de shell herdado do P0-1 (76 testes em dois `describe` de topo:
  formatadores, `TrayFlyout` standalone, reconciliação e limpeza de disco, e o shell inteiro). O corte
  foi por bloco contíguo de `describe`, com cabeçalho repetido por arquivo — `vi.mock` é hoisted e não
  se compartilha por import: `appFormatters` (145), `TrayFlyout` (716), `DiskAnalyzer.scan` (238),
  `DiskCleanup.flow` (137), `App.shell` (2.030) e `uiComponents` (193). Dois detalhes custaram
  iteração: (1) o bloco "DiskAnalyzer (Tree Size View)" renderiza `<App />` e dependia do `beforeEach`
  do describe de shell (mock de `invoke` por comando); sem ele o app fica no overlay de boot e o teste
  falha por texto ausente, então esse bloco foi junto com o shell em vez de virar arquivo próprio;
  (2) `registeredEventListeners` precisa ser `let` só no arquivo que o reinicializa no `beforeEach` —
  nos outros o ESLint exige `const`. Contagem de testes preservada (76 `it`, nenhum `it.each`; 581 na
  suíte, 58 arquivos) e o entry do bundle não muda, porque spec não entra no build.
- **2026-12-09 · P1-5 (resíduo): `role="dialog"` deixou de depender de cada componente lembrar do hook.**
  Nove diálogos já usavam `useDialogA11y`, mas quatro não tinham contenção de `Tab` e/ou perdiam o foco
  ao fechar, e cada um tratava `Esc` no lugar errado: `ExplorerDialogs` no `onKeyDown` do input (tecla
  morta com o foco em "Cancelar"), `ExplorerNetworkLogin` no `<form>` mais um efeito de foco à mão,
  `PrivilegeIndicator` e `VoiceModelSelector` em listener de documento com `setOpen` solto. O adaptador
  sem DOM que dois arquivos reimplementavam virou `DialogA11y`, exportado por `ui/dialogA11y.ts`: monta
  o hook e devolve `null`, então serve a container que já existe no JSX sem mudar o DOM. A trava é
  varredura — `src/ui/dialogA11ySweep.test.ts` exige que todo arquivo com `role="dialog"` cite
  `DialogA11y|useDialogA11y` (allowlist: overlays HUD do `AssistantOverlay`, que nunca fecham) — porque
  teste por tela cobre só o modal que o fixture monta e o próximo nasce sem teclado. Detalhe de jsdom
  que custou iteração: `userEvent.tab()` move o foco por conta própria e ignora o `preventDefault` do
  hook; a contenção de `Tab` só é mensurável no `keydown` cru. 13 testes novos (594 no total), entry
  353,89 → 353,99 kB pelo custo de fronteira de módulo. Promover a item do backlog segue decisão do Lucas.
- **2026-12-09 · flyout: a seção de áudio (285 linhas) saiu do componente com o markup intacto.**
  Depois dos hooks, o que restava grande em `TrayFlyout.tsx` era o JSX: dispositivos padrão, mixer
  de volume e portas dev ocupavam um único `<section className="flyout-audio">` contíguo. Ele desceu
  verbatim para `src/FlyoutAudioSection.tsx` e o shell ficou com 33 props explícitas (estado, setters
  e handlers) mais o guard de aba. Dois detalhes de mecanismo: (1) `MixerSpeakerIcon` vivia no
  `TrayFlyout` e era exportado sem consumidor externo — foi junto para a view, evitando ciclo de
  import; (2) para não duplicar literais de tipo, `flyoutMedia.ts` passou a exportar
  `AudioDevicesApi`, `MixerPanelApi` e `DevPortsApi` como `ReturnType<typeof use…>`, e a view usa
  `Api["campo"]` em cada prop. 1.725 → 1.465 linhas, 285 linhas de JSX byte-idênticas (prova por
  `diff` contra `git show HEAD:src/TrayFlyout.tsx`), 581 testes e gate verde; entry do bundle
  inalterado (353,89 kB) e chunk lazy do flyout 63,28 → 64,40 kB (+1,12 kB de fronteira de módulo).
  A auditoria de sombra no mount flyout devolve o mesmo `chars` (502) e o mesmo overflow
  pré-existente do baseline — refactor sem mudança de DOM. Promover a item do backlog segue decisão
  do Lucas: é dívida residual do P0-1.

- **2026-12-09 · P2-4 (resíduo): o mesmo processo aparecia em duas seções da tela Segurança.**
  `processes` e `connections` da auditoria de acesso remoto são fontes independentes: o backend
  classifica o processo uma vez e devolve uma linha por conexão. Renderizar as duas listas mostra
  `svchost.exe PID 1234` duas vezes (uma com contagem de conexões, outra por endpoint). Fundir não
  é só juntar JSX: a conexão pode vir de PID que a classificação não devolveu, e descartá-la
  esconderia justamente o listener desconhecido. `mergeProcessEvidence` agrupa por PID, cria linha
  sem selo para o PID não classificado e deixa a porta de escuta que não tem endpoint (`escuta: …`)
  na linha de metadados. Medido no `density-audit` (escuro 1440×900): **1.761 → 1.661 caracteres,
  93 → 84 nós, 7 → 6 cabeçalhos**, mesmos 23 controles, `duplicateTexts` sem `svchost.exe/PID/1234`,
  `overflowX` 0 e `clipped: []`/`errors: []` nos dois temas. O `reason` de cada endpoint, que
  descreve a direção, foi para `title` + `aria-label`: some da dobra, não some do leitor de tela.
- **2026-12-09 · flyout: três máquinas de estado saíram do componente sem tocar no JSX.**
  `TrayFlyout.tsx` (2.021 linhas) tinha dispositivos de áudio, mixer de volume e portas dev no meio
  do corpo, cada um com efeito, poll e limpeza próprios. O corte é o mesmo da extração de views
  (bloco verbatim, nomes intactos): os trechos desceram por faixa de linha para `src/flyoutMedia.ts`
  virando `useAudioDevices`, `useMixerPanel` e `useDevPortsPanel`, e o componente passou a receber
  estado e handlers pelos retornos. Três detalhes custaram iteração: (1) os painéis se alternam, então
  `open`/`setOpen` e o `setPortsOpen` cruzado entram como props — a regra de exclusão continua no
  componente, onde estava; (2) efeito que dependia de `flyoutMode` virou booleano `openOnAudioMode` e
  o lint passa a exigir `setOpen` nas deps, porque setter vindo de prop não é reconhecido como
  estável; (3) helper puro usado pelo JSX (`sanitizeMixerLevel`) precisa ser exportado do módulo,
  senão sobra `TS2304` no render. 2.021 → 1.721 linhas, 7 testes novos, entry do bundle inalterado
  (352,90 kB) e chunk lazy do flyout +1,15 kB (62,09 → 63,24) pelo custo de fronteira de módulo.
  Promover a item do backlog (ou não) segue decisão do Lucas — a rodada entregou dívida residual do
  P0-1 na maior tela do app.
- **2026-12-09 · P1-3 (resíduo): o ícone do processo é 85% do payload de polling — cache por caminho corta 88,6%.**
  `get_system_overview` mandava o PNG em base64 de cada processo em toda coleta (1,8 kB por executável). O comando
  passou a aceitar `includeIcons` (default `true`): o shell e o flyout mandam `false` e o backend zera o ícone dos
  processos com caminho **antes** de serializar; pseudo-processo sem caminho mantém o PNG, porque não há chave para
  reidratar e trocar por glifo genérico seria regressão visual. O front guarda `caminho → data URI` num módulo
  próprio e pede um único `get_process_icons` em lote para os executáveis novos; caminho inexistente devolve `null`
  (nunca ícone fictício) e o lote é limitado a 64 caminhos. Medido no crate (5 processos, ícone de 1,8 kB):
  **10.420 → 1.190 bytes por ciclo**. Gate: typecheck/lint/vitest 561/build + rust fmt/clippy/528 testes. Promover a
  item do backlog (ou não) segue decisão do Lucas — a rodada entregou o resíduo que o P1-3 deixou aberto.

- **2026-12-08 · P2-4 (resíduo): o `(s)` restante vinha do Rust — a trava do front não alcançava.**
  Oito arquivos do backend montavam resumo de auditoria, aviso de progresso e diagnóstico com
  `sessão(ões)`, `dia(s)`, `certificado(s)`, `pacote(s)`, `janela(s)` e `processo(s)`: 17 frases que
  a tela exibe prontas. Uma regra só no front não resolve — `crate::plural::contar(n, singular,
  plural)` escolhe a expressão inteira (substantivo e adjetivos concordando) e a varredura de
  `src/copyPlaceholders.test.ts` passou a ler os `.rs` de `src-tauri/src`. Dois filtros são
  obrigatórios no regex do Rust: exigir as aspas do literal na mesma linha (`foo(s)` é chamada de
  função) e descartar `http(s)` (esquema de URL). Sem eles a varredura acusa falso positivo e o
  impulso é consertar o detector em vez da copy.

- **2026-12-08 · P0-6: o detector de sombra aprovava "0 cortadas" sem provar que mede algo.**
  Três furos somados: (1) o limiar era `min(reserva, 12)`, então sombra de 26px cortada a 15px da
  borda passava como limpa — rodando com o critério documentado (`gap + margem < reserva − 2`) o
  resultado segue 0 nas abas medidas, ou seja, o zero é de implementação, não de critério frouxo;
  (2) o mount do flyout importava `TrayFlyout` do `App.tsx`, de onde ele saiu no P2-3 — o componente
  vinha `undefined`, o React estourava "Element type is invalid" e o medidor aprovava uma árvore que
  nunca montou (agora importa `/src/TrayFlyout.tsx`); (3) janela de painel não reportava `chars`, e
  tela sem texto é indistinguível de tela limpa. O script passou a expor `invalid` e a sair com
  código 1 quando há tela inválida, e a regra virou função pura testada com **controle negativo** em
  `scripts/lib/shadow-clipping.{mjs,test.mjs}`. Método, tabela de reservas e a medição de 2026-12-08
  em `docs/evolution/shadow-clipping.md`.

- **2026-12-08 · Poll de 5 s pedia dispositivos e térmica com qualquer aba aberta.**
  `get_performance_devices` e `get_hardware_telemetry` só alimentam a aba Desempenho (que já os
  busca ao abrir, junto de `get_performance_details`), mas o intervalo de 5 s os pedia em todas as
  abas: dois IPC nativos por amostra sem consumidor — 24 chamadas por minuto em repouso fora da
  aba. O poll passou a ler a aba ativa por ref (`activeAreaRef`, para não reiniciar o timer a cada
  navegação); o overview continua no intervalo, porque o shell e o flyout o consomem. Trava em
  `App.test.tsx` (`keeps devices and thermal telemetry out of the poll…`), com fake timers
  contando chamadas: zero fora da aba, mais de uma com ela aberta — e o teste reprova se o gate
  voltar.

- **2026-12-08 · P0-5: `impl` enorme se divide por bloco contíguo, mas o glob do pai acusa import morto.**
  `topbar.rs` (2.667) foi cortado em sete arquivos por faixa de método, com `use super::*;` em cada
  filho. O que custou iteração: (1) o `use self::<filho>::*;` no **pai** para um filho que só tem
  métodos gera `unused_imports` e derruba o clippy `-D warnings` — importe só os filhos com funções
  livres; (2) doc comment acima da `fn` fazia o prefixo de visibilidade cair na linha errada, então
  o corte precisa inserir `pub(super) ` na linha da `fn`, não na primeira do bloco; (3) depois da
  divisão, `git diff --name-only HEAD` ainda lista o arquivo apagado e o passo `fmt` do
  `rust-check.sh` falha com "fora do rustfmt" — passe `--files` com a lista nova.
- **2026-12-05 · P2-5: revisar texto por SO é barato; ação só-Windows não é.**
  O contrato de `platformCopy` estava completo (49 chaves, todas consumidas), mas
  auditoria por chave não encontra texto que nunca passou por ele: "Explorador de
  Arquivos" no `aria-label`, "Disco C:" no fallback de telemetria e o botão de data e hora
  só aparecem se você procurar o **literal** no `src`. A varredura útil foi: para cada valor
  do ramo `windows` do `platformCopy`, procurar o literal fora de `platform.ts`; e para cada
  comando `#[cfg(windows)]` do backend, procurar o `invoke` e a guarda. O caso grave era o
  relógio: comando que devolve erro em todo clique fora do Windows.
- **2026-12-08 · P2-4: o placeholder `(s)` sobreviveu em telas fora do corte — a trava é varredura, não teste por tela.**
  Cinco contagens montadas no front ainda traziam `(s)`/`(ns)`/`(ões)`: rodapé do Explorador
  (`item(ns) exibido(s)`), dois contadores do Beta (`cota(s) fixada(s)`, `selecionado(s)`), o
  resumo de reindexação do vault (`alterada(s)`/`removida(s)`) e o aviso de custo desconhecido da
  IA (`requisição(ões)`). Todas passaram a usar `quantia()`. Teste por tela só cobre o estado que
  o fixture monta, então a trava virou varredura: `src/copyPlaceholders.test.ts` lê
  `src/**/*.ts(x)` do disco e exige a palavra colada no parêntese, ignorando chamada de membro
  (`Math.abs(s)`, `.then(s)`) e linha de comentário — sem isso a varredura acusa 4 falsos positivos.
- **2026-12-05 · P2-5: teste de paridade de chaves vale mais que teste de texto.**
  Um caso que compara as três variantes de `platformCopy` (mesmas chaves, sem string vazia)
  pega a chave que alguém esqueceu de preencher em um ramo, que é a falha real do
  `switch` — o texto errado em si é revisão humana.

(itens novos entram aqui com data, evidência e impacto estimado; não promova sozinho)

- **2026-12-08 · cabeçalho do módulo: o nome da tela saiu da dobra.**
  O `ShellHeading` repetia o nome três vezes na mesma dobra (nav + eyebrow em caixa alta +
  prefixo do `h2`). Entregue: `ModuleCopy` deixou de ter `eyebrow` (o nome não existe mais na
  copy, então não pode voltar por descuido), o eyebrow mostra a posição (`MÓDULO 03`; `INFO` e
  `BETA` nas duas telas fora da numeração) e quatro títulos perderam o prefixo que repetia a
  aba. Medido no `density-audit` (escuro 1440×900, 10 abas): **9.393 → 9.226 chars (−167)** e
  −2 nós por tela (a eyebrow era três nós de texto: nome, barra e índice); `overflowX` 0 em
  claro/escuro e em 1180×780, `clipped: []` e `invalid: []` nas 10 abas. Promover a item do
  backlog (ou não) segue decisão do Lucas — a rodada só entregou a descoberta.
- **2026-12-06 · P2-4: o detector mede o estado vazio, e isso decide o corte.** O fixture de IPC
  não devolve sensores, adaptadores nem discos, então o que ele mede são os *fallbacks* de cada
  card ("Adaptadores de rede do sistema", "Nenhum disco físico reportado"). Daí o corte mais
  rendoso do Desempenho ter sido justamente os rótulos que só existem para preencher slot vazio
  — com dado real eles dão lugar a temperatura/modelo/motivo. Números de densidade de uma tela
  com estado vazio não são comparáveis com os de uma tela que carrega lista de verdade.
- **2026-12-06 · P2-4: o cabeçalho do shell repete o nome da tela em todas as abas.**
  `ShellHeading.tsx` renderiza `eyebrow` ("DESEMPENHO / 03") e logo abaixo o `h2`
  ("Desempenho — recursos em uso"): em toda tela o nome aparece três vezes na mesma dobra
  (nav + eyebrow + título). Vale ~11 caracteres e 1 nó por tela, mas é chrome compartilhado —
  cortar no `ShellHeading` muda as dez abas de uma vez, então é item próprio, não fatia de tela.

- **2026-12-05 · P2-2: o teto do `requestIdleCallback` é o ritmo da fila, não uma folga.**
  Com `{ timeout: 400 }` cada tarefa de boot caía exatamente 400 ms depois da anterior no Chrome
  headless — a página nunca reporta idle, então o timeout vira piso. Com 120 ms o mesmo ciclo
  fechou em 120 ms por tarefa e a cauda do arranque caiu de 1.065 para 593 ms. Em janela visível o
  callback resolve no primeiro idle (antes que o teto), mas o teto precisa ser curto para não ser
  ele a definir a duração.
- **2026-12-05 · P2-2: `boot_complete` é dominado pelo piso de splash, não pelas cargas.**
  A coleta inicial resolve em ~5 ms e o front espera `INITIAL_BOOT_MINIMUM_MS` (1.200 ms) de
  propósito antes de pedir `boot_complete`; medir "tempo de boot" por esse número e concluir que a
  largada está lenta engana. O que dá para cortar é o que roda em volta do piso — IPC duplicado,
  payload nativo de aba fechada —, e foi isso que a fatia cortou (26 → 23 invokes).
- **2026-12-05 · P2-2: o poll de 5 s busca a aba Desempenho mesmo com ela fechada.** Com a janela
  em primeiro plano, o intervalo pede overview, dispositivos e térmica a cada 5 s; dispositivos e
  térmica só alimentam a aba Desempenho. Candidato a item próprio: condicionar o trio ao
  `activeArea` (o overview continua de pé, é o que o shell usa). Não entrou no P2-2 porque muda
  semântica de poll e merece teste próprio.

- **2026-12-05 · P2-3: `export { X } from "./X"` estático é import — mata qualquer lazy.**
  O `TrayFlyout` já era candidato a chunk próprio, mas o `App.tsx` o reexportava para os
  testes; a reexportação é um import estático e mantinha os 39,3 kB no entry de **todas** as
  janelas. Para tirar um módulo do chunk de entrada é preciso remover a reexportação e apontar
  os consumidores (inclusive `.test.tsx`) para o módulo.
- **2026-12-05 · P2-3: atribua bytes por módulo decodificando o sourcemap, não pelo tamanho da
  fonte.** `vite build --sourcemap` + decodificar `mappings` (VLQ) dá os bytes minificados de
  cada arquivo; `sourcesContent` só mede a fonte e erra o alvo (react-dom: 625 kB de fonte →
  203 kB gerados). O vite **não** emite sourcemap de CSS: o CSS do entry (222 kB) só se mede
  por arquivo importado.
- **2026-12-05 · P2-3: chunk lazy custa um round-trip local, não uma pintura.** O entry caiu
  105 kB e o flyout ganhou um chunk próprio; em WebView2 sobre arquivo local o `lazy` resolve
  sem rede e o `<Suspense fallback={null}>` não chega a pintar. Em janelas compactas mantenha
  `fallback={null}`: um spinner maior que o painel pisca mais que o atraso.
- **2026-12-05 · P2-1 exige o app fechado e sem elevação.** Com uma instância aberta (mesmo em
  repouso) não há baseline válido, e o ciclo não pode fechar/abrir o app do Lucas: o item fica
  para uma sessão manual ou uma rodada em que ele já esteja encerrado.

- **2026-12-05 · P1-4: padronizar estado de UI sem resetar CSS é o único caminho barato.**
  Vinte classes `*-empty` espalhadas por treze módulos não pediam um redesign: pediam um
  componente com o mesmo contrato semântico (role por estado) e a mesma cascata. A solução foi
  deixar o layout no chamador (`className` com a classe do módulo) e escrever as regras do painel
  em `:where()`, especificidade zero — assim nenhuma tela perdeu `display`, `gap` ou tipografia e
  a rodada fechou sem screenshot de regressão. O `role` é parte do contrato, não detalhe: onde o
  texto já era anunciado como aviso local, `role="status"` é passado explícito em vez de herdar
  `alert` do `kind`.
- **2026-12-05 · P1-4: nem todo "vazio" é estado de painel.** Item de `<li>` ("nenhum resíduo
  detectado"), nota de uma linha em painel de 360px e card diagnóstico com passo a passo continuam
  no markup do módulo: transformá-los em painel muda densidade e quebra a lista. A fronteira útil é
  "o bloco substitui a tela/tabela?" — só aí vale o componente.

- **2026-12-04 · P1-3: 85% do payload do overview são ícones.** `get_system_overview` devolve
  53.920 bytes para 25 processos, dos quais 45.658 são data URIs PNG dos ícones (1.826 bytes por
  processo, 32x32). Nenhum campo sobra para cortar: `path` alimenta o tooltip da tabela e os
  demais são lidos por alguma tela. O corte barato já foi feito (recorte por chamador). O próximo
  passo, se valer um ciclo próprio, é um canal de ícones por caminho cacheado no WebView: o
  overview ficaria perto de 8 KB por ciclo e os ícones só trafegariam quando um executável novo
  entrar no ranking. Exige hidratação assíncrona em ActivityProcessTable, TrayFlyout e
  ResourceProcessPanel, por isso não entrou junto.
- **2026-12-04 · P1-2: "módulo sem teste" não é "lógica sem teste".** Os cinco módulos da fila já
  tinham testes de comportamento; faltava cobrir as funções puras que decidem classificação e
  compactação — limite de 0–100 de cota, fronteira de segmento de caminho, orçamento de nós do
  snapshot parcial. Auditoria barata: cruzar cada `fn` de produção com o texto do bloco
  `#[cfg(test)]`; nome ausente ali é o mapa das lacunas. Funções de IO/registro do Windows aparecem
  como falso positivo (não são testáveis sem a máquina) e devem ser descartadas por inspeção, não
  por `cfg`.

- **2026-12-04 · Contagem de `unwrap` por `grep` superestima a dívida em ~20x.** Em
  `src-tauri/src` a varredura bruta dava 472 ocorrências e o código de produção tinha 23: o resto
  estava em `#[cfg(test)]` — inclusive blocos `#[cfg(all(test, target_os = ...))]`, que uma busca
  por `#[cfg(test)]` literal não remove. Para medir dívida de pânico, apague primeiro os itens de
  teste por contagem de chaves, não por linha, senão o número assusta e esconde o que importa.
- **2026-12-04 · `scripts/rust-check.sh` precisa de `node` no PATH mesmo em etapa só de Rust.** O
  script chama `node` (hook do build) antes de invocar o cargo; sem o export do nvm ele morre em
  `node: command not found` e não chega ao espelho. Sempre
  `export PATH="$HOME/.nvm/versions/node/v24.18.0/bin:..."` antes do gate.
- **2026-12-03 · `clipped: []` em módulo que caiu no `CrashBoundary` é falso limpo — o fixture era a causa.**
  Serviços, Segurança e Rede e segurança recebiam `[]` do `mockIPC` e liam campos de um array
  (`.services`, `.sessions`, `.processes`), caíam no error boundary e a tela ficava sem sombras — o
  detector devolvia zero. Com os shapes reais no fixture (abda075) os três módulos renderizam e o audit
  mede a tela de verdade. Ao fechar fatia de UI, conferir `chars`/screenshot por aba além de
  `clipped: []`.
- **2026-12-02 · P0-5 fechado (8c1aa80, 58c0063, 2d0e842) — limite de 2.500 ainda estourado por `topbar.rs`.**
  Depois dos três splits o maior Rust é `custom_dock/topbar.rs` com 2.634 linhas — ele cresceu com a
  barra superior do Linux, depois de o P0-5 ser escrito, e não estava na lista do item. Os demais
  componentes ficam abaixo de 2.200. Candidato a item novo (decisão do Lucas), mesmo padrão que
  funcionou aqui: separar por bloco contíguo (`topbar/{windows,linux,paint}.rs`) e promover para
  `pub(super)` só o que o pai consome.
- **2026-12-02 · Extração de módulo Rust: `super::` muda de significado ao descer um nível.**
  Trecho recortado de `dock_window.rs` (filho de `custom_dock`) chamava `super::open_main_module()` —
  em `dock_window/state.rs` esse `super::` é `dock_window`, não `custom_dock`, e as cinco funções
  deixam de resolver. Importe-as explicitamente (`use crate::custom_dock::{...}`) e reescreva as
  chamadas; o compilador acusa cada uma como `E0425`. Campos de struct movida usados pelo pai
  exigem `pub(super)` no campo, não só na struct (`E0616`).

- **2026-12-01 · P0-4 fechado (33fc508) — extração de componente monolítico em 3 camadas.**
  Ordem que fez o split ser barato: (1) tipos + helpers puros + ícones (sem React/IPC), (2) views
  com o JSX **verbatim** e props nomeadas como as variáveis do shell, (3) hooks por assunto
  (abas/navegação, ações de entrada, pré-visualização, diálogos). O shell ficou com a composição
  e o wiring; `export *` de `types`/`model` preservou a superfície pública usada por testes e
  `lazyModules`. Duas armadilhas: um `return ( {cond && ...} )` com **irmãos JSX** não compila
  (o bloco precisa virar fragmento — vale para banners, menu de contexto, diálogos e preview);
  e passar setters direto para a view mantém o JSX intacto, mas handlers com
  efeito colateral extra (fechar edição de caminho/menu ao navegar) precisam ficar no shell, senão
  a view vira depósito de regra de navegação. Ganho medido: 1.883 → 354 linhas no shell, com os
  mesmos 5 testes de comportamento do explorador passando antes e depois.

- **2026-11-30 · P0-6 medido: nenhuma sombra cortada no que o fixture renderiza.** O detector
  (`--theme dark|light`, `--mount launcher|flyout`, `--shell audio|peripherals|quotas|clock`)
  devolve `clipped: []` em todas as configurações; o único `overflowing` é o botão
  `flyout-process-close` passando do fim da lista de processos — conteúdo maior que a área de
  rolagem, que o script classifica fora do total e é esperado.
  Armadilha registrada: `clipped: []` de Serviços é **falso limpo** — a tela cai no
  `CrashBoundary` (`Cannot read properties of undefined (reading 'length')` em
  `ServicesHub.tsx`) porque o fixture não mocka aquele IPC. Antes de declarar um módulo auditado,
  confira o screenshot: um módulo que não renderiza também não reporta sombra cortada.

- **2026-11-30 · P0-3 fechado — divisão de CSS só vale por bloco contíguo.** Os dois arquivos
  gigantes já estavam agrupados por domínio em blocos, mas intercalados: um analisador por
  seletor contou 115 trocas de domínio em `App.css` e 74 em `identity.css`. Reagrupar por seletor
  exigiria reordenar a cascata; dividir em fronteiras contíguas mantém o resultado idêntico. O
  aceite barato é comparar o SHA do CSS empacotado, não screenshot: o `vite` inlina os `@import`
  na ordem declarada, então qualquer inversão aparece no hash.
- **2026-11-30 · O minificador de CSS do vite já colapsa regras idênticas adjacentes.** Na base
  anterior, remover os 9 pares do fonte não mudou um byte do bundle; agora mudou só a posição de
  uma regra. Duplicata no fonte é problema de legibilidade, não de peso.
- **2026-11-30 · O maior arquivo do front agora é `src/App.test.tsx` (3.268 linhas).** Com
  `App.tsx` em 1.486 e o CSS dividido, as 73 specs de shell herdadas do P0-1 viraram o maior
  bloco do frontend. Candidato a um arquivo de spec por tela, reusando os mocks de IPC que já
  existem; não é P0 — nada aqui bloqueia feature.
- **2026-11-30 · `main` andou durante a rodada e invalidou as fronteiras.** O PR #17 mexeu em
  `identity.css` (+109 linhas), então os números de linha do split ficaram obsoletos e o rebase
  conflitou. Regenerar a divisão a partir de **âncoras de seção** (comentário de banner), em vez
  de números fixos, refaz o split em um comando e elimina o conflito estrutural: só o arquivo
  novo precisa ser reescrito, nunca mesclado à mão.

- **2026-11-28 · P0-2 fechado (b99d6ad, ee36926).** Tokenização feita por **papel**, não por
  valor: 372 valores distintos de `App.css` colapsaram em 21 tokens porque o mapa usou o bloco de
  regra (texto/superfície/borda/preenchimento) e a escala de luminância, não o hex. Regras que
  ficaram no código para a próxima rodada: (1) preenchimento claro (L > 0,55) é cor de status ou
  `--neu-accent`, e o `color` do mesmo bloco vira `--neu-on-accent` — o par preenchimento/ink não
  pode ser fixo, senão o tema claro fica escuro sobre escuro; (2) cinza com tinta de status
  (C > 0,06) vira `color-mix(status N%, var(--neu-surface))`; (3) cinza azulado dessaturado
  (C < 0,06) é neutro, mesmo que pareça "azul". Efeito colateral aceito e visível: botões
  primários legados (azul-aço) passaram a usar o âmbar da identidade.
- **2026-11-28 · Tokens novos no design system.** `--neu-surface-raised`, `--neu-line`,
  `--neu-line-strong`, `--provider-*` (6 marcas, com variante escura no tema claro) e
  `--viz-depth-0..6` (treemap, fixo nos dois temas). Antes disso, `--neu-divider` era usado 184
  vezes em `identity.css` e só definido 1.000 linhas depois — funciona, mas indica que a ordem do
  arquivo não é fonte de verdade: sempre conferir o bloco de tema, não a posição.
- **2026-11-28 · QA headless tem ponto cego em três módulos.** Com o `browser-fixture.js` atual,
  Serviços, Segurança e Desinstalar caem no error boundary (`Cannot read properties of undefined
  (reading 'length')` em `ServicesHub.tsx`): faltam mocks de IPC. Os screenshots desses módulos
  mostram a tela de recuperação, não a UI — não use-os como prova visual sem completar o fixture.
- **2026-11-28 · Baseline de contraste para P1-5.** Auditoria WCAG no DOM (1440×900, 6 módulos):
  tema escuro 85 violações de 193 textos; tema claro 102 de 193. Depois do P0-2: escuro 85, claro
  102 (partiu de 84/107). As violações concentram-se em texto mono de 9–10 px
  (`.quota-*`, `.dt-*`, cabeçalhos de tabela) — é contraste e tipografia de P1-5, não cor solta.

- **2026-11-26 · P0-2 etapa 1 (4740bb0).** App.css linhas 1–208 (shell, sidebar, brand, nav,
  sidebar-foot, about-nav): 25 hex → tokens `--neu-*`. Contador `hex_hardcoded` 821 → 796.
  Achado: `identity.css` já sobrescreve `.app-shell`/`.sidebar`/`.brand`/`.nav-item`, mas
  `.nav-label`, `.nav-index`, `.brand-mark` e `.about-nav` ficavam só com a cor escura legada —
  eram ilegíveis no tema claro. Restam 632 hex em App.css (maioria em blocos de comando/shell);
  cada bloco de ~50 linhas fecha numa fatia.
- **2026-11-26 · QA visual.** `scripts/browser-fixture.js` não inclui `get_launcher_state`; a tela
  inicial "Continuar para o painel" precisa ser clicada para medir o shell real no headless.
- **2026-11-26 · Contraste no tema claro (reforça P1-5).** Sidebar light 1440: itens principais
  legíveis, mas subtítulo da marca, rótulo "MÓDULOS" e rodapé ("SEM NUVEM"/"SEM CONTA")
  ficaram com contraste abaixo de 4.5:1. Evidência: captura light-1440 do run smoke.
  Candidato: token de texto secundário mais escuro no tema claro + teste de contraste.

- **2026-11-29 · P0-1 fechado (78b953c, 97e3eb6).** A extração só é segura porque os blocos de
  JSX usam os mesmos nomes das variáveis do shell: extrair sem renomear mantém DOM e handlers
  idênticos, e as props são o contrato explícito do que a view consome. Ordem que funcionou:
  tipos/formatadores → componentes puros → flyout → views → chrome do shell. Ficaram no shell
  só as oito hubs lazy pequenas (Desinstalar, Segurança, Rede, Serviços, Arquivos, Cotas,
  Assistente, Beta), que são `<Suspense>` de uma linha. Próximo alvo natural de LOC: P0-3
  (CSS) e P0-4 (FileExplorer), já que nenhum arquivo TSX passa de 2.000 linhas agora.

- **2026-12-05 · P2-4: densidade se mede no DOM, não no screenshot.** Screenshot mostra que está
  "cheio", mas não diz o que cortar. `scripts/density-audit.mjs` devolve, por aba, caracteres e nós
  de texto visíveis, botões, cabeçalhos, badges, classes de hint/meta e os textos repetidos — é o
  que aponta o rótulo duplicado e o placeholder `(s)` sem julgamento estético. A tela Segurança
  (maior densidade medida: 1.842 chars, 7 cabeçalhos) rendeu cinco cortes sem perder um controle.
- **2026-12-05 · P2-4: parte do ruído de texto nasce no Rust.** As frases de
  `checks[].summary` do módulo Segurança chegam prontas do backend com `(s)`
  (`1 componente(s) interno(s) do WSLg`), então limpar a copy da tela não limpa a do cartão de
  verificação. `NetworkSecurity.tsx` tem o mesmo padrão no próprio front (`N porta(s) em escuta`).
  Candidato a item quando o P2-4 chegar nessas telas: padronizar contagem com plural real nos dois
  lados, com teste de texto.
- **2026-12-05 · P2-1: medir memória/CPU não cabe no ciclo com o Pulse Shell ativo.** O item pede
  WorkingSet e CPU com cada módulo aberto, e isso exige o app rodando. Com `customDock` +
  `dockHideNativeTaskbar` ligados, subir o app pela sessão do cron substitui a barra de tarefas do
  Windows — o custo de errar é a sessão do Lucas, não o cron. Medição fica para sessão manual.

- **2026-12-08 · P2-1: metade do item não exige abrir o app — só ler os processos dele.** O bloqueio
  valia para *subir* o app no ciclo; amostrar o app que **já está aberto** é leitura pura de
  `Get-Process` (WorkingSet, privada, `TotalProcessorTime`) e não toca em janela, config ou IPC.
  `scripts/mem-baseline.mjs` faz isso em 30 s e já entregou o repouso: 198,4 MB de WorkingSet e
  0,05% de 24 núcleos. Lição geral: antes de aceitar "precisa do app rodando" como bloqueio,
  separe *executar* o app de *observar* o app.
- **2026-12-08 · P2-1: CPU do Pulse precisa de dois denominadores.** 0,05% "de todos os núcleos"
  parece grátis e 1,1% "de um núcleo" parece caro — mesmo número. O script reporta os dois e a
  contagem de núcleos, senão o baseline não é comparável entre máquinas.
- **2026-12-08 · medir processo a partir do WSL: env var não atravessa.** `powershell.exe` chamado
  do WSL não herda variável exportada no bash (só o que está em `WSLENV`), e o parâmetro chegou
  vazio em `Get-Process`. Passe valores interpolados no script (validando o formato antes) ou use
  `-EncodedCommand`, que também resolve o inferno de aspas em cima de `-Command`.
