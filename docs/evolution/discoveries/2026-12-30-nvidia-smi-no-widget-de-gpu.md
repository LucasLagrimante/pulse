- **2026-12-30 · O widget de GPU da barra superior roda `nvidia-smi` a cada 4 s: ~60 ms de processo por leitura, ~1,5 % de um núcleo em repouso.**
  Sonda no espelho NTFS (`cargo test --lib probe_nvidia_refresh -- --nocapture`, quatro
  leituras espaçadas 4,2 s): **58,7 / 54,7 / 63,6 / 65,1 ms**; o acerto de cache custa
  0,00 ms. O feed da barra (`custom_dock/telemetry_feed.rs`, laço de 2 s) pede GPU a cada
  volta quando o widget `gpu` está ligado, e o `NVIDIA_CACHE_TTL` de 4 s transforma isso
  num processo `nvidia-smi` a cada 4 s — ~900 ms por minuto, **~1,5 % de um núcleo** só
  para pintar um número, o mesmo com a janela na bandeja (a barra é sempre visível). É o
  maior item isolado do orçamento de ≤ 2 % de um núcleo em repouso da #136.
  - Custo dos outros passos do mesmo laço (probe `probe_custo_feed_loop`, 20 voltas):
    `sample_gpu_percent` 3,2 ms de média (a média é o primeiro refresh de 64 ms dividido
    por 20; os seguintes são cache hit), `read_master_volume` 3,1 ms (COM: enumerador e
    endpoint de áudio ativados a cada volta), `GetIfTable2` 0,86 ms, `GetSystemTimes`
    0,06 ms, RAM e bateria ~0. Sem o `nvidia-smi` o laço inteiro fica em ~0,36 % de um
    núcleo.
  - `enumerate_top_windows` do reconciliador da Dock (timer de 1,1 s) custou 0,96 ms de
    média e `render()` já retorna cedo com a Dock auto-oculta: não é o vilão do custo
    nativo.
  - Correção: TTL próprio para o widget (`NVIDIA_WIDGET_CACHE_TTL` = 10 s) via
    `read_nvidia_extended_cached_ttl(ttl)`; o painel Desempenho mantém os 4 s do
    `NVIDIA_CACHE_TTL` (ali quem pergunta é a tela aberta). 15 → 6 leituras por minuto:
    ~900 → ~360 ms/min, ~1,5 % → ~0,6 % de um núcleo. `nvidia_cache_fresh(idade, ttl)` é
    pura e `widget_gpu_cache_uses_longer_ttl_than_panel` reprova se o TTL do widget
    voltar a 4 s (mutação só no espelho: falha em `nvidia_cache_fresh(5 s, TTL)`).
  - Amostra de repouso da rodada (`--per-pid`, 60 s, janela `main` visível desde 16:28):
    5,2 % de um núcleo (app 2,8 %, gpu-process 1,3 %, renderer 1,0 %), WS 245,8 MB,
    privada 461,8 MB — dentro da meta revisada (WS ≤ 250 MB, privada ≤ 450–500 MB), mas
    ainda sem a amostra pós-`show()` oculta (1 h+) que fecha o critério da #136.
