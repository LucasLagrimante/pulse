- **2026-12-30 · O `Win32_Processor` por CIM custava 1 s em cada coleta do overview — e o valor era descartado.**
  A sonda no espelho NTFS (`cargo test --lib probe_overview_cost -- --nocapture`) mediu a coleta
  fria do `get_system_overview_sync` em 3,06 s na primeira chamada e 1,86 s na seguinte, com o
  script PowerShell consumindo **1,93 s / 1,85 s** disso; parse, `enrich` e ícones ficavam em 1–50 ms
  e o `attach_usage_metrics` em ~300 ms só na primeira (PDH frio).
  - Fase por fase no próprio PowerShell (357 processos): `Get-Process` 60 ms,
    `Get-CimInstance Win32_Process` 230 ms, **`Get-CimInstance Win32_Processor` 1.035 ms**,
    `FileVersionInfo` dos 25 maiores 100 ms, fora ~1 s de arranque do `powershell.exe`. Metade do
    script era uma consulta CIM que só servia o `LoadPercentage` — e o Rust sobrescrevia esse
    número com o delta de `GetSystemTimes` (`win32::read_cpu_percent`) logo em seguida.
  - O único caso em que aquele valor valia era a primeira leitura do processo, quando
    `read_cpu_percent` devolvia `None` por não ter amostra anterior. Agora ele semeia a amostra e
    espera 120 ms para devolver um delta real; `cpu_percent_between` virou função pura com
    controle negativo (amostras paradas → `None`, 100 % ocioso → `0.0`).
  - Depois: PowerShell **836/783 ms**, coleta fria **1,99 s/0,79 s** (a primeira ainda paga o
    `startup_inventory` frio e a semente), cache hit 5 ms. Como o poll é de 5 s e o TTL do cache é
    3,5 s, todo poll é coleta fresca: com a janela em primeiro plano o app passava ~1,9 s de cada
    5 s dentro do PowerShell (≈38 % de um núcleo em outro processo).
  - Próximo degrau, se o custo visível ainda incomodar: os ~1 s restantes são quase todos arranque
    do `powershell.exe` (o script em si caiu para ~0,4 s) — substituir a coleta por Win32 nativo
    (Toolhelp32 + `GetProcessMemoryInfo` + `QueryFullProcessImageNameW`) tira o processo inteiro
    do ciclo, mas é refatoração de outro tamanho.
