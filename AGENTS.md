# AGENTS.md — Diretrizes e Arquitetura do Pulse

Este documento define os padrões técnicos, restrições arquiteturais e diretrizes de desenvolvimento para agentes autônomos e desenvolvedores que atuam no repositório **Pulse**.

---

## 1. Visão do Produto e Identidade Unificada

O **Pulse** é uma central nativa Windows-first para observabilidade, diagnóstico e controle local do sistema operacional Windows 11, com port para **Linux** (deb/AppImage) e macOS experimental. O objetivo do Pulse é substituir a fragmentação de ferramentas isoladas (Gerenciador de Tarefas, Monitor de Recursos, TreeSize, Sysinternals Autoruns e Visualizador de Eventos) por uma **experiência fluida, unificada, contextualizada e orientada a explicar o sistema**.

### Princípios Fundamentais (Invioláveis)
1. **Dados 100% Locais e Privados**: Sem telemetria para nuvem, sem criação de conta e sem dependência de servidores externos.
2. **Honestidade em Métricas (Zero Fake Data)**:
   - Se uma métrica ou sensor não for suportado pelo hardware/driver, o valor deve ser explicitamente marcado como **Indisponível** acompanhado de justificativa técnica (`unavailableReason`).
   - **É estritamente proibido exibir zero (`0`, `0%`, `0°C`) como fallback fictício.**
3. **Evidência Transparente sem Falso Alarme**:
   - Módulos de segurança e inspeção apontam evidências técnicas e anomalias verificadas, **nunca** rotulam executáveis arbitrariamente como malware.
4. **Segurança Operacional e Ações Não Destrutivas**:
   - Operações potencialmente destrutivas (exclusão forçada de arquivos, `reg delete` de chaves de boot) são proibidas.

---

## 2. Mapa Arquitetural do Sistema

O Pulse combina um backend nativo em **Rust com Tauri v2** e um frontend reativo em **React 19, TypeScript e Vite**.

```mermaid
graph TD
    subgraph Frontend["Frontend (React 19 + TypeScript + Vite)"]
        Shell["App Shell & Navigation"]
        Crash["CrashBoundary & Resiliência"]

        subgraph Modulos["Módulos de Interface"]
            M_Overview["Visão Geral (Dashboard)"]
            M_Activity["Atividade (Processos)"]
            M_Perf["Desempenho (Hardware Gauges + SVG)"]
            M_Storage["Armazenamento (TreeSize + Recent Files)"]
            M_Startup["Inicialização & Segurança (Boot Impact)"]
            M_Debug["Debug Local (Eventos)"]
            M_Tray["Tray Flyout (Mini Dashboard)"]
        end
    end

    subgraph TauriBridge["Tauri v2 IPC (Async Commands & Events)"]
        IPC_Invoke["tauri::invoke"]
        IPC_Events["window.emit / window.listen"]
    end

    subgraph Backend["Backend Nativo (Rust / MSVC)"]
        Mod_Overview["system_overview.rs (Cache TTL 3.5s)"]
        Mod_Perf["performance.rs (PDH / Hardware Sensors)"]
        Mod_Storage["disk_analyzer.rs & recent_files.rs"]
        Mod_Startup["startup_inventory.rs & startup.rs"]
        Mod_Tray["tray.rs & single_instance.rs"]
        Mod_Debug["debug.rs (Diagnóstico Estruturado)"]
    end

    Shell --> Modulos
    Modulos --> IPC_Invoke
    TauriBridge --> Backend
    Backend --> IPC_Events
```

---

## 3. Diretrizes de Desempenho e Eficiência Extrema

O Pulse roda continuamente em segundo plano e deve manter pegada mínima de memória (< 80 MB de Working Set) e uso próximo a 0% de CPU em repouso.

### 3.1. Proteção de I/O e DPC no Windows (Scanner de Arquivos)
- **Problema**: Varreduras recursivas em disco disparam o filtro de antivírus do Windows (`WdFilter.sys`), enfileiram DPCs e provocam micro-travamentos no cursor do mouse.
- **Regras Obrigatórias**:
  - Toda operação de filesystem recursiva deve rodar em `tauri::async_runtime::spawn_blocking`.
  - Impor limites rígidos de varredura: profundidade máxima `MAX_DEPTH = 3`, cota de arquivos `MAX_FILES_TOTAL = 2500` e timeout de 1.5s por raiz.
  - Ignorar links simbólicos e junctions (`symlinks`).
  - Chamar explicitamente `std::thread::yield_now()` a cada 15 arquivos processados para liberar filas de I/O do kernel.

### 3.2. Análise de Disco TreeSize (Agregação e Podas de Árvore)
- **Problema**: Diretórios com centenas de milhares de nós saturam a ponte IPC e travam a árvore DOM.
- **Regras Obrigatórias**:
  - No Rust, ordenar filhos por tamanho decrescente e agrupar nós além do limite em nós sintéticos (`"Outros arquivos"` / `"Demais itens"`).
  - No React, não usar `setInterval` para dimensionamento de gráficos treemap; utilizar exclusivamente `ResizeObserver`.
  - Diferenciar claramente visualmente pastas pesadas de arquivos isolados gigantes.

### 3.3. Caching e Staggered Startup
- **Rust Cache**: Métricas de visão geral utilizam mutex com TTL curto (`CACHE_TTL = Duration::from_millis(3500)`). Não execute scripts PowerShell ou varreduras de processos em intervalos menores que o TTL.
- **Invalidação Reativa**: A alteração de pastas personalizadas em `%LOCALAPPDATA%\Pulse\custom-scan-folders.json` deve invalidar imediatamente o cache do backend (`CACHE`).
- **Inicialização Escalonada**: No carregamento do frontend, escalonar requisições iniciais e fornecer feedback imediato com skeletons e toasts de loading.

### 3.4. Renderização de Gráficos e SVG Leve
- Telemetria de 1s de intervalo exige isolamento de layout para prevenir layout thrashing:
  - Tags SVG devem usar `shape-rendering: geometricPrecision`.
  - Contêineres de gráficos devem utilizar CSS `contain: content; will-change: transform;`.
  - Gráficos devem ser encapsulados em `React.memo` customizado, comparando tamanho de histórico e último valor.
  - Buffers circulares de histórico devem ser retidos em `useRef` para não invalidar callbacks do ciclo de renderização.

---

## 4. Design System e Interface Moderna e Intuitiva

A interface do Pulse segue as diretrizes do **Windows 11 Fluent Design**: foco em clareza, superfícies escuras refinadas, tipografia limpa, hierarquia visual imediata e micro-interações responsivas.

### 4.1. Layout Fluido e Responsivo (Anti-padrão de Altura Fixa)
- **Proibido**: Alturas fixas em pixels (`height: 500px`, `height: 800px`) em containers principais, módulos ou listas de itens.
- **Padrão Obrigatório**:
  ```css
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  height: 100%;
  ```
- Garanta que listas extensas (`.process-list`, `.recent-list`, `.tree-pane`) usem `overflow-y: auto` e `min-height: 0` para scroll independente sem romper o shell da aplicação.

### 4.2. Integração com a Bandeja do Sistema (Tray Flyout)
- A janela `tray-flyout` exibe um resumo compacto e deve se comportar como um flyout nativo do Windows:
  - Monitorar `WindowEvent::Focused(false)` no Tauri para ocultar a janela imediatamente quando o usuário clicar fora.
  - No fechamento da janela principal (`WindowEvent::CloseRequested`), interceptar o evento e consultar preferências do usuário ou exibir confirmação para minimizar na bandeja.

### 4.3. Resiliência e Tratamento Defensivo de Dados
- **TypeScript vs Rust Option**: Rust `Option::None` serializa como `null` no JSON.
  - Tratar ausência sempre com `value != null` (cobre tanto `null` quanto `undefined`).
  - Na formatação de métricas, validar defensivamente:
    ```typescript
    if (v == null || typeof v !== "number" || Number.isNaN(v)) {
      return "Indisponível";
    }
    ```
- **Error Boundaries**: Todas as visões principais devem estar sob o `CrashBoundary`. Se um módulo falhar, exiba fallback contextual com botão para restabelecer a "Visão geral", sem derrubar o shell da aplicação.

### 4.4. Conformidade Estrita com o Sistema de Temas (Claro e Escuro)
- **Proibição Absoluta de Cores Hardcoded**:
  - É estritamente proibido definir cores hexadecimais ou RGB fixas (`#141619`, `#191c20`, `#2b3138`, `#ffffff`, etc.) em propriedades de cor, fundo ou borda (`background`, `color`, `border`, `stroke`, `fill`) de componentes, telas ou arquivos CSS adicionais.
  - Cores fixas quebram imediatamente o tema claro (Porcelain), gerando cards escuros com texto ilegível.
- **Uso Obrigatório de Tokens Semânticos (`identity.css`)**:
  - Todo e qualquer elemento visual deve consumir exclusivamente as variáveis do Design System:
    - **Superfícies**: `var(--neu-surface)`, `var(--neu-surface-sunken)`, `var(--neu-surface-hover)`, `var(--neu-surface-active)`, `var(--neu-bg)`
    - **Bordas e Divisores**: `var(--neu-divider)`, `var(--neu-border-subtle)`
    - **Tipografia**: `var(--neu-text-title)`, `var(--neu-text-primary)`, `var(--neu-text-secondary)`, `var(--neu-text-muted)`
    - **Acentos e Status**: `var(--neu-accent)`, `var(--neu-accent-hover)`, `var(--neu-signal-secondary)`, `var(--neu-success)`, `var(--neu-warning)`, `var(--neu-danger)`
    - **Sombras Neumórficas**: `var(--neu-shadow-raised-xs)`, `var(--neu-shadow-raised-sm)`, `var(--neu-shadow-raised-lg)`, `var(--neu-shadow-inset-sm)`
    - **Trilhos e Barras**: `var(--neu-track-bg)`
- **Modais, Popups, Diálogos e Inputs**:
  - Backdrops, containers de diálogo (`.modal-card`, `.quota-modal-card`, `.cleanup-dialog`), formulários e inputs devem responder dinamicamente a `[data-theme]`, sem herdar fundos escuros do skin legado.
- **SVGs Inline e Gráficos**:
  - Elementos vetoriais devem utilizar `currentColor`, `var(--neu-divider)`, `var(--neu-surface)` ou variáveis dedicadas com fallbacks semânticos em vez de valores estáticos em `stroke` e `fill`.

### 4.5. Profundidade sem Clipping (sombras cortadas)

O neumorfismo depende de sombra difusa **fora** da caixa. Todo container com `overflow` corta a
sombra dos filhos na borda — o resultado parece "mal encaixado", sem profundidade, e é o defeito
visual mais recorrente do produto.

- **Regra de reserva**: container com `overflow: hidden|auto|scroll` só pode ter filhos com sombra
  `raised` se o `padding` interno cobrir `|offset| + blur` da maior sombra em uso (2px de folga).
  `raised-sm` (4/10) pede 18px; `raised` (8/18) pede 28px; `raised-lg` (14/30) pede 46px.
- **Scroll**: além do padding, `scrollbar-gutter: stable` para o item não encostar na barra.
- **Preferir `overflow: clip`** a `hidden` quando o recorte não é rolagem (mantém o `border-radius`
  sem criar contexto extra de recorte). `overflow-clip-margin` só com valor explícito.
- **Janelas flutuantes (Runner, Flyout) são opacas**, não transparentes. O WebView2 158 ignora
  `DefaultBackgroundColor` alpha=0 (WebView2Feedback #5752) e pinta uma base opaca atrás da página:
  com `transparent: true`, o painel ganha uma moldura escura e nenhum CSS resolve. A janela tem o
  tamanho exato do painel (Runner `680×520`, flyout `420×740`) e a curva é responsabilidade da
  janela, não do conteúdo:
  - `window_shape::apply_rounded` aplica `DWMWA_WINDOW_CORNER_PREFERENCE` (`DWMWCP_ROUND`) para o
    DWM compor o canto com antialiasing; `SetWindowRgn` + `CreateRoundRectRgn` fica só como
    fallback (Windows 10), porque região binária deixa degrau de 1px.
  - recorte é reaplicado no início, em `WindowEvent::Resized` e em cada `toggle_shell_popup_at`.
  - **painel com `border-radius: 0` e `border: 0`**: um raio próprio cria segunda curva, mais
    aberta que a do sistema, e a borda reta morre no recorte virando fio solto.
  - profundidade = bisel interno (`inset 0 1px 0 var(--neu-bevel-light)` /
    `inset 0 -1px 0 var(--neu-bevel-dark)`).
  Não reintroduza `transparent: true` nessas janelas sem antes revalidar a transparência no
  runtime instalado.
- **Nunca** "consertar" sombra cortada aumentando o blur: o corte continua. Reserva de espaço ou
  troca de `overflow` é a correção.

---

## 5. Regras do Sistema Operacional (Windows Internals)

Ao interagir com subsistemas do Windows, aplique os seguintes padrões canônicos:

### 5.1. Inicialização do Windows (StartupApproved)
- **Nunca use `reg delete`**: Apagar a chave em `HKCU\...\Run` destrói a linha de comando do programa, impossibilita reativação pelo Gerenciador de Tarefas do Windows e corrompe o estado do sistema.
- **Padrão do Windows**:
  - Para desativar: atualizar a chave binária em `Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run` iniciando com o byte `0x03` seguido do timestamp binário.
  - Para ativar: atualizar o registro com o byte `0x02`.
- **Métricas de Boot**: Coletar dados de degradação através do log de eventos `Microsoft-Windows-Diagnostics-Performance/Operational` (IDs 101 e 102) para mapear o impacto real em milissegundos.

### 5.2. Pastas e Unidades de Armazenamento Personalizadas
- O escopo padrão de varredura abrange o diretório do usuário (`USERPROFILE`).
- Pastas adicionadas pelo usuário em outros discos (ex: `D:\Projetos`) devem ser persistidas em `%LOCALAPPDATA%\Pulse\custom-scan-folders.json` e mescladas em `roots()` no Rust para satisfazer tanto a varredura quanto a validação de segurança de caminhos (`canonicalize`).

---

## 6. Estrutura do Repositório (App + Landing Page Unificados)

```text
pulse/
├── src/                          # Frontend React 19 + TypeScript (App Desktop)
│   ├── App.tsx                   # Shell da aplicação, módulos e roteamento
│   ├── App.css                   # Sistema de estilos base
│   ├── identity.css              # Design System Neumórfico Mineral (Porcelain / Obsidian)
│   ├── Identity.tsx              # Marca PulseMark e ícones de módulos
│   ├── Charts.tsx                # Gráficos SVG otimizados e Hardware Gauges
│   ├── DiskAnalyzer.tsx          # Módulo TreeSize, Treemap e análise de capacidade
│   ├── DiskCleanup.tsx           # Limpeza local controlada por categorias seguras
│   ├── UninstallHub.tsx          # Desinstalação com Ponto de Restauração e resíduos
│   ├── ServicesHub.tsx           # Serviços do Windows (SCM) e atualizações Winget
│   ├── SubscriptionUsage.tsx     # Cotas de assinaturas de IA (5 provedores)
│   ├── QuotaHistory.tsx          # Histórico de cotas de 30 dias em SQLite
│   ├── platform.ts               # `usePlatform`/`usePlatformCopy`: SO atual e textos por plataforma
│   └── main.tsx                  # Ponto de entrada do React
├── src-tauri/                    # Backend nativo Rust (Tauri v2 / MSVC)
│   ├── src/
│   │   ├── lib.rs                # Registro de plugins, handlers e janelas Tauri
│   │   ├── platform_info.rs      # `get_platform_info`: SO, distro/versão, desktop, sessão, formato do pacote
│   │   ├── main.rs               # Entrypoint binário
│   │   ├── system_overview.rs    # CPU, RAM, disco e top processos com cache
│   │   ├── performance.rs        # Sensores de hardware, GPU e telemetria
│   │   ├── disk_analyzer.rs      # Scanner TreeSize em árvore agregada
│   │   ├── disk_cleanup.rs       # Categorias seguras de limpeza local
│   │   ├── uninstall/            # Desinstalador, Restore Point e scanner de resíduos
│   │   ├── services.rs           # Leitura nativa SCM / WMI
│   │   ├── app_updates.rs        # Integração com winget upgrade
│   │   ├── subscription_usage.rs # Coleta local de cotas de IA + Keyring
│   │   ├── quota_history.rs      # Persistência SQLite de 30 dias
│   │   ├── audio.rs              # Mixer de volume Core Audio COM por aplicativo
│   │   ├── recent_files.rs       # Scanner de arquivos recentes resiliente a I/O
│   │   ├── startup_inventory.rs  # Inventário de boot e suporte a StartupApproved
│   │   ├── tray.rs               # Controle da bandeja e janela flyout
│   │   └── single_instance.rs    # Prevenção de execução múltipla
│   ├── Cargo.toml                # Dependências Rust
│   ├── tauri.conf.json           # Configuração de capacidades, janelas e bundle Windows (NSIS)
│   ├── tauri.linux.conf.json     # Mesclado só no Linux: deb + AppImage + rpm, dependências
│   └── tauri.macos.conf.json     # Mesclado só no macOS: app + dmg (experimental, sem assinatura)
├── landing/                      # Landing Page Oficial Unificada (pulse.lagrimante.com.br)
│   ├── index.html                # Página completa com Simulador Interativo, SEO e JSON-LD
│   ├── src/                      # CSS neumórfico (base.css, components.css) e main.js
│   ├── public/                   # index.md, llms.txt, release.json e sitemap.xml (sem .exe)
│   ├── scripts/check-seo.mjs     # Auditoria automatizada de SEO, IA, JSON-LD e instalador
│   ├── worker.js                 # Cloudflare Worker (Content Negotiation Markdown + headers .exe)
│   └── wrangler.jsonc            # Configuração de deploy Cloudflare Workers
├── scripts/
│   ├── build-native.sh           # Build nativa: WSL -> Windows MSVC+NSIS (ou delega para Linux/macOS nativos)
│   ├── build-linux.sh            # Build local Linux: .deb + .AppImage (+ --rpm, --install, --landing)
│   ├── build-macos.sh            # Build local macOS (experimental): .app + .dmg
│   ├── sync-landing.mjs          # Sincroniza instaladores (Windows + Linux + macOS), SHA-256 e espelha em ../pulse-lp
│   ├── kill-running-app.mjs      # Encerra pulse-windows antes do build (Windows, WSL, Linux e macOS)
│   └── run-installer.mjs         # Abre o instalador NSIS gerado (Windows e WSL)
└── AGENTS.md                     # Este documento canônico de referência
```

`memory/` (lições por módulo) e as auditorias internas (`docs/audit-*`, `docs/visual-review/`) **não são versionados neste repositório público**: vivem no repositório privado `pulse-docs`, montado por `npm run docs:mount` (clone em `../pulse-docs` + symlink local `memory`, ignorado pelo Git).

### 6.0. Multiplataforma
- Textos visíveis que citam o SO vêm de `platformCopy()` em `src/platform.ts`; no Windows o texto é idêntico ao histórico. Ação que só existe no Windows (UAC, winget, ponto de restauração) é escondida ou mostrada como indisponível com motivo, nunca simulada.
- CI: `.github/workflows/ci.yml` (push/PR) roda `npm run verify` + `cargo check`/`cargo test --lib` no Ubuntu 22.04 e `cargo check` no macOS. `release.yml` anexa `.deb`/`.AppImage` e `.dmg` à mesma Release depois do job Windows.

### 6.1. Fluxo de Build Nativa no WSL e Sincronização com a Landing Page
Como o repositório reside no WSL (`~/projects/pulse`), mas o backend Rust/Tauri requer o compilador MSVC (`link.exe`, `vcvars64.bat`) e NSIS no Windows:
1. `npm run build:native` (ou `npm run tauri:build`) compila o frontend no WSL (`dist/`), sincroniza os fontes para NTFS (`%LOCALAPPDATA%\pulse-build\src`) e compila o backend em `%LOCALAPPDATA%\pulse-build\target` — fora do `%TEMP%`, porque limpezas por idade apagam arquivos do cache do cargo e quebram o build.
2. Os artefatos compilados são copiados de volta para o WSL em:
   - Executável standalone: `src-tauri/target/release/pulse-windows.exe`
   - Instalador NSIS: `src-tauri/target/release/bundle/nsis/Pulse_<versão>_x64-setup.exe`
3. **A landing publicada é gerada pelo CI**, não pelo build local: `.github/workflows/landing-sync.yml` roda após cada `release` bem-sucedido, executa `npm run lp:sync:release` (SHA-256 dos assets da Release) e commita/dá push **só no `pulse-lp`**. Neste repositório `landing/` é o **modelo** (texto, layout, SEO); versão, tamanho e SHA-256 de `landing/public/release.json`, `index.html`, `index.md` e `llms.txt` ficam defasados de propósito e **não** devem ser commitados à mão. Os builds locais (`build:native`, `build:linux`, `build:macos`) não tocam em `landing/`; `--landing` (ou `npm run lp:sync`) sincroniza com o bundle local só para pré-visualização — descarte o resultado. Nenhum instalador **nunca** é versionado: o script apaga cópias em `download/` e falha se o Git ainda rastrear alguma.
4. **Release oficial**: **sempre pela skill `lancar-versao`** (`.agents/skills/lancar-versao/SKILL.md`), que padroniza tipo SemVer, bump dos 6 arquivos (`node scripts/release.mjs bump <patch|minor|major>`), notas na tag anotada, mensagens de commit, ordem dos pushes e a verificação final (`node scripts/release.mjs verify`). Por baixo: a tag `v<versão>` dispara `.github/workflows/release.yml`, que compila e publica na GitHub Release `v<versão>` Windows (`.exe`), Linux (`.deb` + `.AppImage`) e macOS experimental (`.dmg`). Os instaladores **não são assinados** (SignPath Foundation recusou em 2026-11; a etapa SignPath fica desligada até haver certificado), e a landing nunca deve anunciar assinatura. Em seguida o `landing-sync.yml` grava no `release.json` do `pulse-lp` os SHA-256 reais de todos os assets publicados pelo CI (diferem dos bundles locais); rode-o à mão (Actions → landing-sync → Run workflow) se falhar. `npm run release:publish -- --unsigned` só existe como fallback sem assinatura. O Worker redireciona `/download/*` (`.exe`, `.deb`, `.AppImage`, `.dmg`) para os assets de `release.json`; publique a Release **antes** de dar push no `pulse-lp`.
5. **Regra de Paridade Obrigatória**: Sempre que uma nova funcionalidade, módulo ou mudança de comportamento for adicionada ao aplicativo Pulse, a Landing Page (`landing/index.html`, `landing/public/index.md` e `landing/public/llms.txt`) **DEVE** ser atualizada na mesma tarefa.
6. **Assinatura de projetos (barra compartilhada)**: a barra "feito por Lucas" é um componente externo servido por `https://lagrimante.com.br/lagrimante/` (stubs `lagrimante-ticker-v2.js` e `lagrimante-ticker-v2.css`), compartilhado com os outros sites. Ela vive em `landing/index.html`, que é a **fonte de verdade**; o `../pulse-lp` recebe uma cópia na etapa de espelhamento. **Editar `pulse-lp/index.html` à mão é erro**: a próxima sincronização copia a fonte por cima e a barra desaparece — foi o que aconteceu uma vez, e o site ficou publicado sem a assinatura. Toda mudança na barra vai em `landing/index.html`. O `landing/scripts/check-seo.mjs` valida as três marcas (script, estilo e slot da barra) e aborta o build se alguma faltar.

---

## 7. Comandos de Desenvolvimento e Verificação

Sempre valide as alterações antes de finalizar qualquer intervenção:

| Comando | Finalidade |
| :--- | :--- |
| `npm test` | Executa a suíte de testes unitários do frontend (Vitest) |
| `npm run typecheck` | Validação estrita de tipos TypeScript (`tsc --noEmit`) |
| `npm run lint` | ESLint do frontend (`src/`): hooks do React e `typescript-eslint`, sem regras de estilo |
| `npm run build` | Compilação completa do bundle do app (TypeScript + Vite) |
| `npm run verify` | Execução encadeada: typecheck, lint, testes e build do app |
| `npm run build:native` | Build completa WSL -> Windows (Frontend + Rust MSVC + NSIS); `-- --landing` também sincroniza `landing/` |
| `npm run tauri:dev` | App em modo dev nativo (Linux/macOS/Windows) |
| `npm run build:linux` | Build nativa Linux: `.deb` + `.AppImage` (`build:linux:rpm` para `.rpm`) |
| `npm run build:macos` | Build nativa macOS: `.app` + `.dmg` (experimental, sem assinatura) |
| `npm run tauri:build:install` | Executa `build:native` e abre o instalador NSIS no Windows |
| `npm run lp:sync` | Pré-visualização: grava na landing local o SHA-256 do bundle local e valida SEO (não commitar) |
| `npm run lp:sync:release` | Usado pelo `landing-sync.yml`: sincroniza a landing com os SHA-256 já publicados na Release |
| `npm run release:publish` | Fallback: publica build local **sem assinatura** (`-- --unsigned [--clobber]`) |
| `bash scripts/rust-check.sh` | Gate Rust a partir do WSL: rustfmt (`.rs` alterados) + clippy `-D warnings` + `cargo test` no espelho NTFS |
| `node scripts/release.mjs check\|bump\|notes\|verify` | Parte mecânica do release (skill `lancar-versao`) |
| `node scripts/debug-logs.mjs [--since 24h] [--errors] [--op X]` | Resumo da trilha de auditoria gravada pelo app instalado em `%LOCALAPPDATA%\Pulse\logs` (skill `debug-local`) |
| `npm run lp:dev` | Inicia servidor de desenvolvimento da Landing Page (`landing/`) |
| `npm run lp:check` | Executa auditoria de SEO, JSON-LD, `llms.txt` e instalador na Landing Page |

---

## 8. Checklist para Agentes Autônomos

Antes de entregar qualquer tarefa no Pulse, verifique:
- [ ] O código respeita a proibição de dados fictícios (`0` falso vs "Indisponível")?
- [ ] Qualquer operação de I/O em lote foi descarregada com `spawn_blocking` e `yield_now`?
- [ ] A interface mantém flexbox fluido sem alturas estáticas em pixels?
- [ ] Todos os elementos, telas, modais e formulários utilizam tokens de tema (`--neu-*` e `--theme-*`) sem cores hex/rgb fixas?
- [ ] Valores numéricos recebidos do IPC são sanitizados contra `null`/`undefined`/`NaN`?
- [ ] Novas funcionalidades ou módulos foram refletidos no texto da Landing Page (`landing/`)? (versão/SHA-256 são publicados pelo `landing-sync.yml`, não à mão)
- [ ] `npm test`, `npm run typecheck`, `npm run lint` e `npm run lp:check` executam com 100% de aprovação e zero alertas?
- [ ] Novas lições ou restrições foram registradas em `../pulse-docs/memory/<modulo>/<slug>.md` (repo privado; texto pode conter detalhe interno)?
- [ ] Falhas novas no backend registram o erro real (`debug::record_failure` / `record_result`), nunca só uma mensagem genérica?

