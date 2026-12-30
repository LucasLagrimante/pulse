- **2026-12-30 · A coleta do overview pagava ~1 s de `powershell.exe` por poll; a enumeração nativa fecha em 23 ms.**
  Sonda no espelho NTFS (`cargo test --lib probe_custo_coleta_nativa -- --nocapture`):
  `collect_top_processes()` (Toolhelp32 + `GetProcessMemoryInfo` + caminho/versão por
  `process_identity`) mediu **23,0 e 20,9 ms** para 25 grupos / 234 pids / 25 com caminho.
  Com o cache do overview expirado (o caso de todo poll: 5 s de intervalo contra TTL de
  3,5 s) `get_system_overview_sync` fechou em **33,2 ms** — contra ~0,8 s de script
  PowerShell mais ~1 s de arranque do `powershell.exe` medidos na sonda do PR #169 no
  mesmo dia. Com a janela em primeiro plano o app passava ~1,8 s de cada 5 s dentro do
  PowerShell (~36 % de um núcleo em outro processo); agora a coleta inteira é ~0,7 %.
  - A enumeração usa `CreateToolhelp32Snapshot`/`Process32FirstW` (pid, pai e nome),
    `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `GetProcessMemoryInfo` para o
    working set e o mesmo agrupamento do script: WebView2 sobe pela cadeia de pais até
    o primeiro não-WebView2, representante é o maior não-WebView2 do grupo, soma em
    décimos de MB, top 25 por memória. Ciclo de pid termina na primeira repetição.
  - Caminho e metadados continuam em `process_identity` (`image_path` e o novo
    `version_strings`), então o invariante que proíbe `QueryFullProcessImageNameW` fora
    do dono segue valendo — e acusou a citação no doc-comment do módulo novo, o que
    mostra a varredura funcionando também contra comentário.
  - O que sobra na coleta fria **do processo** não é a lista: `startup_inventory` frio
    (717 ms) e `gpu_usage`/PDH frio (330 ms) dominam a primeira chamada (~1,9 s), e
    existem igual antes e depois. No poll seguinte, com esses caches quentes, a coleta
    inteira custa 33 ms.
  - O parser JSON (`parse_overview`/`RawSystemOverview`), a sanitização de caracteres
    de controle do PowerShell e o `OVERVIEW_SCRIPT` saíram; `system_overview.rs`
    1.288 → 1.046 linhas e o módulo novo tem 328 (8 testes: 6 de agrupamento puro e 2
    reais da enumeração — working set do próprio processo > 0 e caminho preenchido).
    `source` do overview passa a "Windows Toolhelp + Process API".
