- **2027-01-02 · O nome que o Rust dá à thread é o rótulo que faltava no `--per-thread` (e o hook da Dock não recebe enxurrada de eventos).**
  `mem-baseline.mjs --per-thread` rotulava a thread só pela janela dona; as threads sem
  janela saíam sem rótulo mesmo com o `GetThreadDescription` disponível (o PR #179 já tinha
  provado que ele funciona). Agora a última amostra traz `thread_names` e o resumo mostra o
  nome do Rust antes da janela: `0,16% de 1 núcleo · tid 24348 · pid X · pulse-meeting-call-watcher`.
  - **Amostra real (v1.16.27, 12 processos, 24 núcleos, só a Barra visível, 30,1 s):** 1,0% de
    um núcleo no total — `pulse-meeting-call-watcher` (tid 24348) 0,16%, `pulse-top-bar`
    (tid 22596, `PulseTopBarClass`) 0,11%, `pulse-game-guard` (tid 24364) 0,10%. Antes desta
    mudança os dois tids sem janela (24348 e 24364) apareciam só com o número. WorkingSet
    117,5 MB e privada 292,8 MB nessa janela (a privada já esteve em 260 MB na mesma versão
    com a janela `main` noutro estado — registrar o estado da janela no `note`).
  - **`THREAD_QUERY_LIMITED_INFORMATION` (0x1000) é recusado** por essa API nesta máquina:
    `OpenThread(0x1000, ...)` devolve handle e `GetThreadDescription` não devolve nome;
    `THREAD_ALL_ACCESS` (0x1F03FF) devolve. O retorno `int` do P/Invoke vem estranho em
    PowerShell 5.1 — o rótulo é a string, não o HRESULT: não condicione a leitura ao código.
  - **A armadilha de sintaxe:** o script do PowerShell mora num template literal do JS, então
    crase em comentário `#` do PowerShell encerra a string (`SyntaxError: Unexpected
    identifier`). Nome de thread sem crase no comentário.
  - **Hipótese descartada por sonda no espelho NTFS** (o candidato óbvio para a thread da Dock
    oculta, 0,20% numa amostra de 60 s): os hooks `SetWinEventHook` da Dock
    (`FOREGROUND`, `CREATE..DESTROY`, `NAMECHANGE`, globais, `WINEVENT_OUTOFCONTEXT`) foram
    instalados por 10 s num teste: **10,8 eventos/s, todos `id_object == 0`** (100 de nome,
    4 de criação, 4 outros) — não existe a enxurrada de eventos de objeto filho que explicaria
    o custo da thread, e cada callback custa 0,27 µs. Optar por desinstalar o hook com a Dock
    oculta não se justifica por aí; o que sobra na thread é a cadência de 60 ms do tick mais o
    despacho da fila de mensagens.
  - Gate: `typecheck` 8 s · `lint` 6 s · `vitest` 13 s (1 teste novo em
    `mem-baseline-summary.test.mjs`, 16 no arquivo) · `build` 11 s · `verify:logs` ok. Sem
    mudança de Rust: `rust-check` não entra.
