- **2026-12-05 · P2-2: `boot_complete` é dominado pelo piso de splash, não pelas cargas.**
  A coleta inicial resolve em ~5 ms e o front espera `INITIAL_BOOT_MINIMUM_MS` (1.200 ms) de
  propósito antes de pedir `boot_complete`; medir "tempo de boot" por esse número e concluir que a
  largada está lenta engana. O que dá para cortar é o que roda em volta do piso — IPC duplicado,
  payload nativo de aba fechada —, e foi isso que a fatia cortou (26 → 23 invokes).
