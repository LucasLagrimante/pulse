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
  **Progresso (2026-12-21):** amostra nova em v1.13.8 (auto-update de v1.13.7, relançado com
  `--minimized-to-tray` ~10 min antes, máquina recém-ligada): 11 processos (4 raízes + 7, sem host
  de voz), WorkingSet 382,6 MB (378,5–387,4), privada 507,3 MB, CPU 3,75% de 24 núcleos (90,1% de
  um núcleo) — 2,1x a amostra da v1.13.7 no mesmo estado de tela. Duas sondas aos 7–8 min após o
  relançamento deram 181,6% e 190,2% de um núcleo e a taxa caiu para ~90% aos 10 min: o CPU de
  repouso depende dos minutos desde o arranque (registrar no `note`). 98% da CPU segue no WebView2
  (`gpu-process` e dois renderers) e só a barra superior nativa está visível. Coluna por módulo
  segue pendente: exige UI dirigida, sessão manual.
  **Progresso (2026-12-23, v1.16.1, aceite da issue #136):** o auto-update 1.16.0 → 1.16.1 (09:19 BRT)
  aplicou a correção de `IsVisible(false)` + `TrySuspend` em toda janela oculta. Três amostras com o
  app só na bandeja (apenas `PulseTopBarClass` visível, mesmos PIDs): **11,3% de um núcleo aos ~7 min
  → 1,7% aos ~10 min → 1,7% aos ~62 min**, WorkingSet 285,0 / 286,3 / 196,8 MB e privada 351,6 / 379,9
  / 383,6 MB. Contra a v1.16.0 (89,9% aos ~8 min, 13,3% aos 4h47), o piso de CPU caiu de ~13–18% para
  1,7% de um núcleo: o critério de CPU (≤ 2%) fecha. O de WorkingSet (< 80 MB) não fecha e é
  estrutural (13 processos, 9 WebView2) — meta em decisão do Lucas na issue #136. Coluna por módulo
  segue pendente: exige UI dirigida, sessão manual.
  **Progresso (2026-12-21, 3h20 de arranque):** repetição no **mesmo boot** da amostra das ~10 min
  (app iniciado 09:40, sem auto-update nem relançamento): 11 processos, WorkingSet 340,3 MB
  (339,4–341,6), privada 507,2 MB, CPU 2,67% de 24 núcleos (64,2% de um núcleo). De 10 min para
  3h20 a taxa caiu de 90,1% para 64,2% — o resíduo **não** é cauda de arranque: o piso de repouso
  com as webviews ocultas fica em ~dois terços de um núcleo. Atribuição nos mesmos PIDs:
  `gpu-process` 11,52 s em 30 s (38,4%), renderers 3,97 s e 3,69 s, `pulse-windows` 0,36 s — 98%
  WebView2. WorkingSet devolveu 42 MB com a privada plana. Coluna por módulo segue pendente:
  exige UI dirigida, sessão manual.
  **Progresso (2026-12-20):** amostra nova em v1.13.7, o estado que o auto-update deixa (app
  relançado com `--minimized-to-tray`): 14 processos, WorkingSet 400,1 MB (faixa 350,6–450,4 — a
  maior oscilação da série), privada 1.815,4 MB, CPU 1,82% de 24 núcleos (43,7% de um núcleo). Por
  PID, o `gpu-process` do WebView2 (6,76 s de 11,67 s) e o renderer (4,06 s) somam 93% da CPU de
  repouso com a janela minimizada, e o host de voz retém 1.237,5 MB privados com 6,4 MB de
  WorkingSet (outro modelo ASR, não confirmado qual). Coluna por módulo segue pendente: exige UI
  dirigida, sessão manual.
  **Progresso (2026-12-22, v1.16.0, quatro amostras com relançamento no meio):** o app subiu com o boot
  da máquina às 09:26:30 e foi relançado às 12:16:13 (`shell-recovery.json` regravado, sem auto-update);
  mesma tela em todas (só `PulseTopBarClass` visível, `Shell_TrayWnd` oculta). CPU de um núcleo:
  **89,9% aos ~8 min → 86,7% aos ~29 min → 18,1% aos 156 min (boot das 09:26) → 13,3% aos 4h47 do boot
  novo**; WorkingSet 252,4 / 305,3 / 416,5 / 221,5 MB e privada 532,7 / 540,9 / 531,7 / 625,4 MB. A
  queda concentra-se entre a meia hora e as 2h30; o piso das webviews ocultas na v1.16.0 é ~13–18% de
  um núcleo. Na última amostra (13 processos, um `crashpad-handler` a mais) a privada é 2,8x o
  WorkingSet e 44% dela (277,8 MB) vive no `gpu-process`, com 34,3 MB de WorkingSet e 1,81 s de CPU em
  30 s contra 2,27 s do renderer grande. Coluna por módulo segue pendente: exige UI dirigida, sessão
  manual.
  **Progresso (2026-12-17):** amostra nova em v1.12.4 (app em uso, host de voz carregado): 15
  processos, WorkingSet 511,6 MB, privada 4.827,1 MB, CPU 1,70% de 24 núcleos (40,8% de um núcleo).
  A bancada foi corrigida no mesmo dia: a BFS somava os apps abertos pelo launcher (68 processos /
  8,2 GB na primeira leitura) e agora só desce pela família do Pulse (`familyNames`). Coluna por
  módulo segue pendente: exige UI dirigida, sessão manual.
  **Progresso (2026-12-12):** amostra nova em v1.11.6 com o host de voz carregado — 13 processos,
  WorkingSet 496,5 MB, privada **3.540,3 MB**, CPU 1,67% de 24 núcleos (40,0% de um núcleo). A
  privada 6,5x maior que a de 2026-12-08 não é regressão: 2.828 MB são do `pulse-assistant-host`
  (ASR `parakeet-ultra-fp32`, 2,4 GB em commit; WorkingSet 24,8 MB porque o `Unload` já rodou e o
  alocador do ONNX mantém as arenas) e a CPU do repouso está em dois renderers do WebView2, com o
  processo principal em 0,23 s de 30 s. Baseline agora só se compara com o conjunto de processos
  anotado no `note`. Coluna por módulo segue pendente: exige UI dirigida, sessão manual.
  **Progresso (2026-12-21, v1.14.0):** o auto-update 1.13.8 → 1.14.0 relançou o app às 15:43 BRT
  (`--updated-relaunch`) e a amostra às 17:04 BRT (~80 min depois) deu **12 processos** (4
  `pulse-windows` — principal + hooks/watchdog — e 8 WebView2, sem host de voz), WorkingSet
  310,4 MB (309,2–311,5), privada 477,9 MB (456,0–495,3), CPU **0,46% de 24 núcleos (11,0% de um
  núcleo)** — 6x abaixo dos 64,2% de um núcleo da v1.13.8. **O estado da janela não era o mesmo:**
  `EnumWindows` por PID mostrou a janela principal (`Tauri Window` 1851×1198) **visível**, com
  dock, flyout e tray ocultos, enquanto as amostras da 1.13.8 tinham só a barra superior visível.
  O CPU acumulado da família desde o arranque (443 s em 80 min ≈ 9,2% de um núcleo) mostra taxa
  baixa desde o início, não um pico já decaído. Coluna por módulo segue pendente: exige UI
  dirigida, sessão manual.
  **Progresso (2026-12-21, v1.14.0, 5h20 de arranque):** repetição no mesmo boot da amostra das 17:04
  (app iniciado às 15:43, sem auto-update nem relançamento; a 1.14.1 lançada às 20:25 ainda não
  aplicada): 12 processos (4 raízes `pulse-windows` + 8 WebView2, sem host de voz), WorkingSet
  **195,8 MB** (195,0–196,7), privada 465,4 MB (464,3–466,4), CPU **0,33% de 24 núcleos (7,8% de um
  núcleo)**. A janela principal (`Tauri Window` 1851×1198) segue visível, mas desta vez a barra
  superior (`PulseTopBarClass`) e a taskbar (`Shell_TrayWnd`) estão ocultas. Com a janela visível o
  CPU **não** decaiu como no estado oculto (90,1% → 64,2%): ficou em ~8–11% de um núcleo e o
  WorkingSet caiu 37% (310,4 → 195,8 MB) com a privada plana. O estado mudou em parte junto com a
  memória (barra superior oculta), então uma amostra não separa estado de tempo. Coluna por módulo
  segue pendente: exige UI dirigida, sessão manual.
  **Progresso (2026-12-22, v1.16.0, pós-boot):** primeira amostra da v1.16.0, instalada como release
  e aberta pelo arranque automático 64 s depois do boot da máquina (boot 09:25:26, app 09:26:30
  BRT). Duas janelas de 30 s no mesmo boot: aos ~8 min, 12 processos (4 raízes `pulse-windows` + 8
  WebView2, sem host de voz), WorkingSet 252,4 MB (248,2–260,2), privada 532,7 MB (530,7–535,5),
  CPU **3,74% de 24 núcleos (89,9% de um núcleo)**; aos ~29 min, WorkingSet 305,3 MB (303,8–306,2),
  privada 540,9 MB (539,3–542,2), CPU **3,61% (86,7% de um núcleo)**. Estado nas duas: só
  `PulseTopBarClass` visível, `Shell_TrayWnd` oculta (`dockHideNativeTaskbar`), janela principal,
  dock, flyout e tray ocultos. Atribuição aos 29 min (30 s, 24,38 s): `gpu-process` 13,69 s, dois
  renderers 5,22 s e 5,06 s, `pulse-windows` 0,41 s — ~98% WebView2. O arranque frio reproduz os
  ~90% de um núcleo da v1.13.8 aos 10 min e a queda é lenta (−3,2 pontos em 21 min), coerente com
  os 64,2% de 3h20. Coluna por módulo segue pendente: exige UI dirigida, sessão manual.
  **Progresso (2026-12-22, v1.16.0, ~2h36 pós-boot):** terceira amostra do mesmo boot das 09:26:30
  BRT e mesmo estado de tela (só `PulseTopBarClass` 3440x32 visível, `Shell_TrayWnd` oculta), 12
  processos (4 `pulse-windows` + 8 WebView2): WorkingSet 416,5 MB (300,5-448,1 — oscila 148 MB
  dentro da janela de 30 s), privada 531,7 MB (413,4-564,9), CPU **0,75% de 24 núcleos (18,1% de
  um núcleo)** — 4,8x abaixo dos 86,7% dos 29 min. A queda do repouso oculto **não é linear**:
  a extrapolação de -3,2 pontos/21 min previa ~65-70%; o gasto migrou do `gpu-process` (56% aos
  29 min) para um renderer (57%, 3,64 s de 6,41 s). A v1.13.8 às 3h20 deu 64,2% no mesmo estado,
  mas release e boot são outros — piso de repouso só se compara na mesma faixa de minutos.
  Coluna por módulo segue pendente: exige UI dirigida, sessão manual.

  **Progresso (2026-12-24, v1.16.2, repouso depois de abrir e fechar para a bandeja):** primeira amostra
  de repouso da v1.16.2 e a primeira da série feita **depois de a janela ter sido mostrada**: app subiu
  às 12:59:57 BRT (sessão de front 12:59:59), janela usada até ~13:08 e escondida; aos ~2h06, com apenas
  `PulseTopBarClass` visível e `Shell_TrayWnd` oculta, 14 processos (4 `pulse-windows` +
  `pulse-assistant-host` + 9 WebView2): WorkingSet 325,6 MB (269,7–356,6), privada 1.684,9 MB
  (1.626,6–1.722,1), **CPU 16,7% de um núcleo** (0,70% de 24) — 9,8x os 1,7% de um núcleo da v1.16.1 aos
  ~10 e ~62 min. Atribuição (30 s): `gpu-process` 11,5% de um núcleo, um renderer 6,6%,
  `pulse-windows` 1,5%, host de voz 0% — ~98% WebView2, o piso de ~13–18% da v1.16.0. O front não
  consulta o backend desde 13:09 (log de debug só com `peripheral_battery` a cada ~17 s e
  `github_activity` a cada ~5 min, `rust-backend`), então o `TrySuspend` não segurou. Três variáveis
  mudaram juntas — 1.16.2 com os ganchos de `Resume` do #141, host de voz carregado e o ciclo
  mostrar→esconder —, então a amostra não isola a causa: o critério de CPU (≤2%) da issue #136 só está
  provado no estado "relançado pelo update e nunca mostrado". Descoberta em
  `discoveries/2026-12-24-repouso-volta-apos-mostrar-janela.md`.

  **Progresso (2026-12-24, v1.16.2, ~4h07 do mesmo boot):** repetição da amostra anterior no mesmo estado de tela
  (só `PulseTopBarClass` visível) e 13 processos (3 `pulse-windows` + host de voz + 9 WebView2): WorkingSet
  340,8 MB (244,6–371,4), privada 2.009,3 MB, **CPU 29,8% de um núcleo** (26,2% na bancada de 2 min antes) contra
  16,7% aos ~2h06 — não é cauda de arranque nem de pós-show. Atribuição (30 s): renderer da sessão de 12:59:59
  14,9% de um núcleo, `gpu-process` 7,2%, `pulse-windows` 4,8%; os outros 7 WebView2 da família em 0% (flyout,
  launcher e Alt+Tab nunca mostrados seguem suspensos). O debug log mostra a janela mostrada de 16:17:10 a
  16:33:00 (58 `system_overview`) e nenhuma operação de front depois: não é JS, é compositor — o `TrySuspend` não
  segura depois de um `show()`. Como o retorno de `TrySuspend` e os chamadores de `on_window_shown` não são
  logados, separar "suspend recusado" de "resume fora de hora" exige instrumentar antes de corrigir. Descoberta em
  `discoveries/2026-12-24-repouso-continua-4h-renderer-unico.md`.

  **Progresso (2026-12-25, instrumentação):** o passo declarado na issue #136 entrou — `webview_memory`
  grava no log de debug `webview_memory::hidden`, `webview_memory::suspend` (HRESULT e `isSuccessful` do
  callback do `TrySuspend`, por `suspend_summary`, pura e testada com controle negativo) e
  `webview_memory::resume` (motivo `show`/`focus`/`resize` + se `SetIsVisible(true)`/`Resume` retornaram
  ok); os dois ganchos de `lib.rs` passam o motivo por `resume_with_reason`. A instrumentação só existe no
  binário depois do merge (release automática) e só grava com o modo Debug ligado, como o resto do log —
  a próxima amostra de repouso no estado "mostrou e escondeu" lê a sequência e separa recusa de resume
  fora de hora. Coluna por módulo segue pendente: exige UI dirigida, sessão manual.

  **Progresso (2026-12-26, primeira leitura da instrumentação, v1.16.4):** o log de debug respondeu
  a pergunta que a instrumentação abriu — o `TrySuspend` **não** é recusado. No boot de 12:39:20 BRT
  (app na bandeja), o `tray-flyout` oculto (`IsWindowVisible=false`) alternou `webview_memory::resume`
  (motivo `focus`) e `webview_memory::hidden` a ~58 ciclos/s por 3 min 24 s: 32.881 eventos e 10 MB
  no `debug-2026-12-26.jsonl`, todos `ok`, com o `shell-trace.log` ocioso. O gancho `Focused(true)` de
  `lib.rs` retomava sem conferir visibilidade (o ramo `Resized` já conferia) e o `Focused(false)` do
  flyout escondia/suspendia janela já oculta. Corrigido na issue #146 (`should_resume_on_focus` puro
  + guarda de visibilidade nos dois ramos). Descoberta em
  `discoveries/2026-12-26-laco-foco-tray-flyout.md`. Coluna por módulo segue pendente: exige UI
  dirigida, sessão manual.

  **Progresso (2026-12-26, log de debug saturado, issue #148):** o mesmo laço de 12:39:20 encheu o
  teto de 10 MiB do `debug-2026-12-26.jsonl` (10.485.965 bytes) às 12:42:44 e, a partir daí,
  `persist_entry` parou de gravar pelo resto do dia — o app seguiu rodando (mesmos PIDs,
  `debug-mode`=1, `win-key-trace.log` escrevendo às 14:57) sem um único evento novo, nem
  `peripheral_battery` (~17 s). Sem rotação, um laço (ou qualquer defeito de tarde) deixa a
  aceite da #136 cega: a ausência de `webview_memory::resume` no arquivo pareceria estado limpo.
  Correção na issue #148: rotação `debug-AAAA-MM-DD.1..4.jsonl` quando o arquivo base enche (teto de
  50 MB/dia), poda por retenção reconhecendo as rotações, `next_log_file` e `log_date_from_name`
  puros e testados (rotaciona, para no limite das rotações, aceita rotação com folga). Descoberta em
  `discoveries/2026-12-26-log-debug-satura-e-cala-o-dia.md`. Coluna por módulo segue pendente: exige
  UI dirigida, sessão manual.

  **Progresso (2026-12-26, decisão do Lucas na #136 + re-tentativa do `TrySuspend`):** o Lucas
  destravou a #136 — meta de memória passa a WS ≤ 250 MB + privada ≤ 450–500 MB sem crescimento
  contínuo (o texto do `AGENTS.md §performance` fica para sessão manual: editar `AGENTS.md` é
  proibido no ciclo) e o escopo restante é a janela `main` pós-`show()` com meta ≤ 2% de CPU em 1h+.
  Leitura do log disponível: um ciclo da `main` em 1.16.4 (12:39–12:42) suspendeu ok e foi retomado
  por `focus`; depois disso o arquivo saturou às 12:42:44, e o binário em uso desde 15:41 (1.16.5 sem
  a rotação — o literal `debug-{day}.{rotation}.jsonl` não está no `.exe`) não grava desde o teto.
  Defeito corrigido no caminho de recusa do `TrySuspend`: a recusa mantinha `is_suspended` verdadeiro
  (as ocultações seguintes retornavam cedo) e não re-tentava — recusa é transitória por contrato do
  WebView2, então a janela oculta seguia viva até o próximo `show()`. Agora recusa libera a marca,
  conta por label e agenda nova tentativa (linear, teto de 4, cancelada se a geração mudou); sucesso
  e `resume_with_reason` zeram o contador; linha `webview_memory::suspend_retry` no log. Descoberta em
  `discoveries/2026-12-26-trysuspend-recusado-nunca-retenta.md`. Coluna por módulo segue pendente:
  exige UI dirigida, sessão manual.
  **Progresso (2026-12-27, v1.16.7, bandeja pós-arranque):** amostra aos ~26 min do boot em bandeja
  (auto-update 1.16.5 → 1.16.7 às 07:39 BRT; `webview_memory::hidden` + `suspend` ok em `main` e
  `tray-flyout`, janela principal nunca exibida): 12 processos, WorkingSet 160,7 MB, privada
  267,4 MB, **0,9% de um núcleo**. Fica dentro da meta revisada (WS ≤ 250 MB, privada ≤ 450–500 MB)
  e é o menor WS/privada da série na bandeja (196,8/383,6 MB na 1.16.1) — é o piso do arranque
  oculto, não o critério da issue: o ciclo pós-`show()` da `main` em 1.16.7 segue sem dados (o log
  de debug de hoje não tem `main_window_show` nem `system_overview`). Coluna por módulo segue
  pendente: exige UI dirigida, sessão manual.
  **Progresso (2026-12-27, o salto de 1,68 GB privados é o host do ditado):** amostra nova às 14:05
  BRT (sessão de 10:09, `main` nunca exibida; o log só tem `dictation_start`): 15 processos, WorkingSet
  127 MB, **privada 1648 MB**, 1,2% de um núcleo. A atribuição por PID achou o que o WorkingSet
  escondia: `pulse-assistant-host` com 1240 MB privados (WS 3,9 MB), nascido às 11:57:10 com o primeiro
  ditado do dia e vivo duas horas depois. Causa: o `unloaded` do overlay nasce verdadeiro e só
  `reset_state` o zera; o ditado usa o mesmo processo de voz sem passar por `reset_state`, então o
  descarregamento por ociosidade nunca mais roda. Corrigido com
  `should_unload_voice(unloaded, phase, idle, dictation_active)` puro (ditado ativo também segura o
  descarregamento) e `session::note_host_activity()` em `dictation::set_state`. Descoberta em
  `discoveries/2026-12-27-ditado-carrega-host-de-voz-sem-marca-de-carregado.md`. Coluna por módulo
  segue pendente: exige UI dirigida, sessão manual.
  **Progresso (2026-12-29, v1.16.15):** o loop da barra (`pulse-shell-telemetry`, 2 s) montava o
  snapshot completo de hardware só para ler `gpu.usage_percent` — 2,29 s de parede na primeira
  passada (PDH, DXGI, WMI, sensores externos) e 60–74 ms a cada 2 s depois, medidos com sonda no
  espelho NTFS (`GetProcessTimes`). `gpu_usage_percent_only()` lê só a fonte de GPU: 12 iterações
  de 2,05 s caem de 2,65 s para 0,46 s de trabalho e a primeira passada de 2,29 s para 82 ms. O que
  sobra nos picos é o `nvidia-smi` a cada 4 s. CPU do loop segue abaixo do tick de 15,6 ms — o
  repouso de ~1,7% de um núcleo não vem dele. Descoberta em
  `discoveries/2026-12-29-loop-da-barra-montava-o-snapshot-completo-por-um-numero.md`.
  **Progresso (2026-12-31, Dock oculta deixa de varrer janelas):** amostra do boot de 09:51
  (v1.16.22, `main` nunca exibida, ~4h): 12 processos (8 WebView2 suspensos), WS 181,9 MB, privada
  265,0 MB, **0,7 / 1,9 / 1,3% de um núcleo** (29 s, 29 s, 92 s), tudo no processo app — dentro da
  meta revisada (≤ 2%), mas ainda sem a mostra pós-`show()` (o log de 31/12 não tem
  `main: retomado por`). O timer de reconciliação da Dock (1,1 s) reconstruía os itens mesmo com a
  Dock oculta por auto-hide/tela cheia: `enumerate_top_windows` mede **0,51 ms por chamada**
  (5 janelas, sonda no espelho) e `render` já saía cedo. Agora
  `reconcile_tick_deve_reconstruir(hidden_by_autohide)` guarda o braço e a revelação
  (`else if was_hidden`) reconstrói antes de posicionar. Descoberta em
  `discoveries/2026-12-31-dock-reconcilia-oculta-varre-janelas.md`. Coluna por módulo segue
  pendente: exige UI dirigida, sessão manual.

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
