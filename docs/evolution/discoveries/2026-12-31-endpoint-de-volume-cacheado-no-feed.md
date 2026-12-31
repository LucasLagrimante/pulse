- **2026-12-31 · O feed da barra abria o endpoint COM do volume a cada 2 s: 2,8 ms por leitura, ~0,14 % de um núcleo em repouso.**
  Sonda no espelho NTFS (`probe_custo_por_parte_do_tick`, 20 voltas): `read_master_volume()`
  custou **2789,9 µs** — o maior item do laço do feed depois do TTL do `nvidia-smi`. A
  abertura do endpoint pesa `CoCreateInstance` ~550 µs, `GetDefaultAudioEndpoint` ~2 ms e
  `Activate` ~200–340 µs, contra 47 + 31 µs das duas leituras de valor
  (`GetMasterVolumeLevelScalar` + `GetMute`) quando o endpoint já está aberto. O resto do
  laço, medido no mesmo probe: `sample_network_bps` (GetIfTable2) 716,5 µs,
  `sample_cached_quotas` 341,2 µs, `sample_dock_quotas` 434,2 µs, `sample_cpu_percent`
  36,1 µs, `sample_ram_status` 4,7 µs, `read_notebook_battery` 1,1 µs.
  - Correção: `MasterVolumeReader` guarda o `IAudioEndpointVolume` entre as voltas do
    `run_feed_loop` (apartamento COM inicializado no arranque do laço e fechado na saída),
    com TTL de 30 s para acompanhar a troca de dispositivo padrão (fone, HDMI, dock) e
    queda do cache quando uma leitura falha. `read_master_volume()`, usado pelas ações
    avulsas de IPC, mantém o caminho de uma leitura só.
  - Medição depois (`probe_leitor_volume_cacheado`): **50,1 µs** por leitura com endpoint
    guardado contra 1981,8 µs do avulso — 40x mais barato. A volta do feed cai de ~3,9 ms
    para ~1,15 ms: ~0,195 % → ~0,058 % de um núcleo, nos dois estados (a barra superior é
    visível também com a janela na bandeja).
  - Travas em `telemetry_feed.rs`: `feed_nao_abre_endpoint_de_volume_a_cada_volta` (bloco
    de `run_feed_loop` sem `read_master_volume()`, exigindo `volume_reader.read()` e o
    init/uninit do COM) com controle negativo, e `endpoint_de_volume_vence_depois_do_ttl`
    (`None` vencido, 5 s vale, TTL cheio vence). Mutação só no espelho (trocar a chamada de
    volta) reprova o teste.
  - Gate: `rust-check fmt clippy test` OK (706 testes; `real_enumeration_reads_start_name_and_classifies`
    falhou como teste de máquina).
