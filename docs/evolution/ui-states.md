# Estados de UI — inventário e contrato (P1-4)

Fechado em 2026-12-05. Antes desta rodada cada módulo desenhava o próprio estado vazio:
`dt-empty`, `fe-empty-state`, `disk-empty-state`, `sh-unavailable`, `ns-banner`, `pb-empty`,
`quota-provider-empty`, `quota-history-empty`, `debug-empty`, `perf-empty-hint`, `storage-empty`,
`launcher-empty`, `flyout-*-empty`. Eram ~20 classes com a mesma intenção e três contratos de
anúncio diferentes (às vezes `role="status"` para erro, às vezes nada).

## Contrato

`src/ui/StatePanel.tsx` — um painel, cinco estados, um papel semântico cada:

| `kind` | quando usar | `role` |
| :-- | :-- | :-- |
| `loading` | coleta em andamento, sem dado anterior | `status` + `aria-busy="true"` |
| `empty` | consulta respondeu e não há item (sem filtro ou filtro sem resultado) | `status` |
| `unavailable` | a fonte não informou a métrica (motivo em `description`/`detail`) | `status` |
| `error` | a operação falhou (backend devolveu erro) | `alert` |
| `denied` | falta permissão/elevação para ler | `alert` |

Props: `title` (frase curta), `description` (explicação), `detail` (motivo técnico, monoespaçado),
`icon`, `actions` (botões), `className`, `live` e `role` (exceção documentada para preservar um
contrato de anúncio que já existia). `SkeletonText`/`SkeletonRows` cobrem o shimmer de carregamento.

Duas decisões que evitam regressão:

1. **O layout fica com o chamador.** `className` mantém a classe do módulo (`.dt-empty`,
   `.fe-empty-state`…) e as regras de `.state-panel` vivem em `:where()`, com especificidade zero.
   Nenhum chamador perde a cascata que já tinha; a padronização é de semântica e estrutura.
2. **O papel semântico é parte do contrato.** Converter um estado não pode trocar `status` por
   `alert` sem motivo: onde o texto já era anunciado como aviso local, passa-se `role="status"`.

Regra para código novo: estado de tela/tabela vai por `StatePanel`. Não crie classe `*-empty` nova;
se o layout exigir, passe a classe existente do módulo em `className`.

## Inventário (32 chamadas, 13 arquivos)

| Tela / bloco | arquivo | estados |
| :-- | :-- | :-- |
| Serviços (lista + atualizações) | `ServicesHub.tsx` | loading, empty ×3, denied, error |
| Inicialização | `views/StartupView.tsx` | loading, empty ×2, error |
| Processos (Atividade) | `ActivityProcessTable.tsx` | loading, empty |
| Explorador de arquivos | `explorer/ExplorerEntries.tsx` | loading, empty, error |
| Análise de disco | `DiskAnalyzer.tsx` | empty ×2 |
| Desinstalar programas | `UninstallHub.tsx` | loading, empty |
| Rede e segurança | `NetworkSecurity.tsx` | loading, empty, unavailable ×2, error |
| Segurança (acesso remoto) | `SecurityHub.tsx` | error |
| Cotas de IA | `SubscriptionUsage.tsx` | unavailable ×2, empty |
| Histórico de cotas | `QuotaHistory.tsx` | empty, error (anunciado como `status`) |
| Periféricos | `PeripheralBattery.tsx` | loading, empty |
| Desempenho | `PerformanceModule.tsx` | empty ×2 |
| Debug | `views/DebugView.tsx` | empty |

## Fora do painel, por decisão

- **Itens de lista** (`<li class="storage-empty">` em Desempenho, `<li class="empty-item">` nos
  modais de IA): o estado é do item dentro de um `<ul>`, não da tela. Trocar por `div` quebraria a
  lista; a mensagem continua no item.
- **Nota compacta em painel de 360px** (`flyout-resource-empty` no flyout do tray,
  `fe-side-empty` na sidebar do explorador, `pb-compact-note`): o painel tem altura fixa e a nota é
  uma linha; um painel com ícone, título e ações mudaria a densidade.
- **Skeleton de tabela do ServicesHub** (`sh-skeleton-list`): depende dos spans
  `sh-skeleton-icon/title/sub/badge/status/pid/btn` alinhados ao grid de `.dt-row`. `SkeletonRows`
  usa grid simples e perderia a silhueta da linha; fica para quando o skeleton de tabela virar
  componente próprio.
- **Card diagnóstico de ventoinhas** (Desempenho): estrutura própria (cabeçalho, lista de fontes
  verificadas, passo a passo) que já expõe `role="status"` e `aria-label`; achatar em `StatePanel`
  perderia conteúdo.
- **Banners inline de uma linha** (`sh-error`, `un-alert`, `sec-metric-hint`): são alerta/rodapé de
  um bloco, não o estado de uma tela.

## Verificação

- `src/ui/StatePanel.test.tsx` (9 casos): papel por estado, `aria-busy`, partes opcionais, ícone
  padrão só em falha, override de `role`, shimmer anunciado uma vez.
- Suíte: 452 testes (eram 443), 40 arquivos.
- QA headless (`shadow-clipping-audit.mjs`, fixture da branch): 0 sombras cortadas, 0 erros de
  console, nenhuma aba no `CrashBoundary`, `scrollWidth == innerWidth` em 1440×900 nos dois temas.
  O painel de "Nenhuma varredura realizada" foi conferido nos dois temas.
