- **2026-12-29 · Loop da barra montava o snapshot completo de hardware por um número.**
  O loop `pulse-shell-telemetry` (2 s) chamava `collect_hardware_telemetry_sync()` só para ler
  `gpu.usage_percent`. Como o TTL do snapshot (1,8 s) é menor que o intervalo do loop (2 s), toda
  passada era cache miss e refazia CPU, RAM, discos, catálogo de métricas e sensores WMI.
  - Medição no espelho NTFS (sonda de teste com `GetProcessTimes`, crate em 1.16.15): primeira
    passada 2,29 s (PDH 390 ms de parede / 312 ms de CPU na abertura dos contadores, WMI estático
    1,39 s, sensores WMI externos 358 ms); passadas seguintes 60–74 ms a cada 2 s, com o
    `nvidia-smi` (53 ms, TTL 4 s) dominando os picos.
  - Correção: `hardware_telemetry::gpu_usage_percent_only()` lê só a fonte que alimenta
    `usage_percent` (nvidia em cache); o fallback PDH de processos é o mesmo de antes. 12 iterações
    de 2,05 s somam 2,65 s de trabalho antes e 0,46 s depois; a primeira passada cai de 2,29 s para
    82 ms. Invariante em `telemetry_feed.rs` reprova a volta de `collect_hardware_telemetry_sync`
    no sampler (controle negativo provado no espelho: `sample_gpu_percent voltou a chamar ...`).
  - O que a sonda não sustenta: CPU do processo. O loop fica abaixo do tick de `GetProcessTimes`
    (15,6 ms) tanto antes quanto depois — atribuir o repouso de ~1,7% de um núcleo ao loop da barra
    seria chute. O custo que sobra é de outros processos (`nvidia-smi` a cada 4 s em bandeja, ~900
    spawns/h; `WmiPrvSE` nas consultas) e do desenho da barra nativa.
  - Candidato a item próprio: cadência do `nvidia-smi` em bandeja (`NVIDIA_CACHE_TTL` = 4 s, o
    mesmo cache do módulo Desempenho, então encurtar muda as duas telas) — decisão do Lucas.
  - Sonda de teste no espelho exige `PULSE_TEST_MANIFEST=1`: sem a env o `build.rs` não embute o
    manifest de Common-Controls v6 e o exe de teste morre com `0xc0000139`
    (`STATUS_ENTRYPOINT_NOT_FOUND`, import `comctl32.TaskDialogIndirect`).
