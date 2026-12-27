- **2026-12-27 · Dois polls da janela `main` rodavam sem olhar o primeiro plano.**
  Varredura dos `setInterval` de `src` contra os guards de foco: `NetworkSecurity` refazia
  `get_network_connections` a cada 3 s (o `CONNECTIONS_TTL` do backend é 2 s, então todo tick é
  cache miss: enumera sockets e resolve o processo de cada conexão) e a aba Debug relia o buffer
  inteiro de auditoria (até 500 entradas, três invokes) a cada 2 s — os dois sem depender de
  `isWindowForeground`, ao contrário de overview, processos, mídia, sistema, flyout e dock.
  - Correção: `NetworkSecurity` aceita `isForeground` (ausente/`null` mantém o comportamento
    antigo) e só monta o intervalo quando o valor não é `false`; a aba Debug entra no mesmo
    critério. Testes cobrem o par: com `isForeground={false}` a rede nem é pedida e a coleta
    volta ao primeiro plano; o teste do App conta os intervalos de 2 s antes/depois e, sem o
    guard, acusa 1 onde espera 0 (controle negativo rodado antes do commit).
  - Por que importa para a #136: poll em segundo plano é o que mantém o WebView ocupado e faz o
    `TrySuspend` da janela oculta ser recusado. O critério pós-`show()` segue sem amostra: o
    log de 2026-12-27 não tem nenhum `webview_memory::resume` de `main` — a janela não foi
    exibida desde a instalação da 1.16.7 (suspensos `main` e `tray-flyout` às 10:09:30, só
    `PulseTopBarClass` visível no `EnumWindows` das 17:05).
  - Fila restante da #136: a meta ≤2% de um núcleo após abrir→usar→ocultar depende de um ciclo
    na sessão do Lucas; a memória privada de 1.648 MB medida hoje é o `pulse-assistant-host`
    (1.240 MB desde 11:57), defeito já corrigido no #152 e ainda rodando em 1.16.7.
