// Browser-only test data. Loaded manually through agent-browser, never by the app.
(async () => {
const { mockIPC } = await import('/node_modules/@tauri-apps/api/mocks.js');
const leaf = (name, size, dir = false) => ({ id: name, name, path: `C:\\PulseTest\\${name}`, sizeBytes: size, fileCount: dir ? 12 : 1, dirCount: 0, isDir: dir, children: [] });
const root = { ...leaf('PulseTest', 1200000000, true), children: [leaf('Projetos', 800000000, true), leaf('arquivo-grande.zip', 300000000), leaf('Documentos', 100000000, true)] };
const service = (overrides) => ({
  name: 'Spooler', displayName: 'Fila de impressao', state: 'running', stateCode: 4,
  startType: 'auto', startTypeCode: 2, processId: 1234,
  executablePath: 'C:/Windows/System32/spoolsv.exe', isUserService: false, icon: null,
  startName: 'LocalSystem', category: 'system', publisher: 'Microsoft Corporation',
  suspicionReasons: [], ...overrides,
});
mockIPC(async (cmd) => {
  if (cmd === 'get_system_overview') return { cpuPercent: 24, memoryUsedGb: 20.8, memoryTotalGb: 31.9, diskUsedGb: 860, diskTotalGb: 930, startupItemCount: 3, topProcesses: [{name: 'Processo de teste', pid: 123, memoryMb: 256}] };
  if (cmd === 'get_performance_details') return { gpu: {value: 'NVIDIA GeForce RTX 4070 SUPER'}, vramBytes: {value: 12000000000}, temperatureCelsius: {unavailableReason: 'Sensor nao disponivel neste teste'} };
  if (cmd === 'get_system_drives') return [{path: 'C:\\', label: 'Unidade de teste C:', totalBytes: 930000000000, freeBytes: 70000000000}];
  if (cmd === 'get_custom_scan_folders') return ['D:\\Projetos com um nome longo\\Arquivos de teste'];
  if (cmd === 'start_disk_scan') return root;
  if (cmd === 'list_windows_services') return {
    services: [
      service({}),
      service({ name: 'PulseTestSvc', displayName: 'Servico de teste sem editora', state: 'stopped', stateCode: 1, startType: 'manual', startTypeCode: 3, processId: null, executablePath: 'C:/PulseTest/svc.exe', category: 'unknown', publisher: null, startName: null, suspicionReasons: ['Executavel fora de Program Files'] }),
    ],
    runningCount: 1, stoppedCount: 1, pausedCount: 0, totalCount: 2, unavailableReason: null, collectedAtUnixMs: Date.now(),
  };
  if (cmd === 'list_pending_updates') return {
    updates: [{ id: 'u1', name: 'Pulse Test App', currentVersion: '1.0.0', availableVersion: '1.1.0', source: 'winget', icon: null }],
    totalCount: 1, unavailableReason: null, collectedAtUnixMs: Date.now(),
  };
  if (cmd === 'detect_ai_cli_providers') return [];
  if (cmd === 'get_ai_services_review_status') return { path: 'C:/PulseTest/pulse-services-security-review.md', exists: false, modifiedAtUnixMs: null, sizeBytes: 0 };
  if (cmd === 'run_remote_access_audit') return {
    verdict: 'clean', verdictTitle: 'Sem acesso remoto ativo', verdictSummary: 'Auditoria de teste do fixture do browser.',
    rdpConfig: { enabled: false, configuredPort: 3389, isCustomPort: false, nlaRequired: true, serviceStatus: 'stopped', servicePid: null, unavailableReason: null },
    sessions: [{ sessionName: 'Console', username: 'Usuario de teste', sessionId: 1, state: 'Ativo', isRemote: false, isActiveRemote: false }],
    sessionsUnavailableReason: null,
    connections: [{ protocol: 'TCP', direction: 'listening_rdp', localAddress: '0.0.0.0', localPort: 3389, remoteAddress: null, remotePort: null, isLoopback: false, isPublicBind: true, pid: 1234, processName: 'svchost.exe', executablePath: 'C:/Windows/System32/svchost.exe', reason: 'Porta RDP em escuta' }],
    connectionsUnavailableReason: null,
    processes: [{ pid: 1234, name: 'svchost.exe', executablePath: 'C:/Windows/System32/svchost.exe', classification: 'rdp_service', label: 'Servico de area de trabalho remota', explanation: 'Servico TermService em execucao', externalConnections: 0, listeningPorts: [3389] }],
    processesUnavailableReason: null,
    checks: [{ id: 'rdp_disabled', title: 'RDP desabilitado', status: 'ok', summary: 'Nenhuma sessao remota ativa', details: ['fDenyTSConnections = 1'] }],
    collectedAtUnixMs: Date.now(), elevated: false,
  };
  if (cmd === 'get_network_connections') return { processes: [], establishedTotal: 0, establishedExternal: 0, establishedLoopback: 0, udpTotal: 0, listeningTotal: 0, listeningPublicTotal: 0, unavailableReason: null, collectedAtUnixMs: Date.now() };
  if (cmd === 'get_security_posture') return { signals: [], attentionCount: 0, unavailableCount: 0, collectedAtUnixMs: Date.now(), elevated: false };
  if (cmd === 'list_installed_apps') return {
    apps: [
      { id: 'HKLM|SOFTWARE\\X\\Uninstall\\Foto|64', hive: 'HKLM', view: '64', registryPath: 'HKLM\\SOFTWARE\\X\\Uninstall\\Foto', displayName: 'Foto Studio', publisher: 'Empresa Acme', version: '3.1.2', installDate: '20250110', installLocation: 'C:/Program Files/Foto', estimatedSizeKb: 51200, uninstallString: 'C:/Program Files/Foto/unins000.exe', isMsi: false, icon: null },
      { id: 'HKLM|b|64', hive: 'HKLM', view: '64', registryPath: 'HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\7-Zip', displayName: '7-Zip', publisher: 'Igor Pavlov', version: '24.09', installDate: null, installLocation: 'C:/Program Files/7-Zip', estimatedSizeKb: null, uninstallString: null, isMsi: false, icon: null },
    ],
    totalCount: 2, partialReason: null, scannedRoots: 4, collectedAtUnixMs: Date.now(),
  };
  if (cmd === 'get_uninstall_capabilities') return { elevated: false, restorePointSupported: false, restorePointUnavailableReason: 'Instalacao de teste', verificationAvailable: true };
  if (cmd === 'get_current_window_label') return 'main';
  if (cmd === 'get_debug_mode') return true;
  if (cmd === 'list_startup_items') return [
    { name: 'OneDrive', command: '"C:\\Users\\dev\\AppData\\Local\\Microsoft\\OneDrive\\OneDrive.exe" /background', origin: 'HKCU\\\\Run', enabled: true, canChange: true, unavailableReason: null, impact: 'Alto impacto', startupTimeMs: 2400, icon: null },
    { name: 'Microsoft Edge', command: '"C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe" --no-startup-window', origin: 'Pacote Windows (AppX)', enabled: true, canChange: true, unavailableReason: null, impact: 'Médio impacto', startupTimeMs: 640, icon: null },
    { name: '7-Zip', command: 'C:\\Program Files\\7-Zip\\7zFM.exe', origin: 'Startup (Usuário)', enabled: false, canChange: true, unavailableReason: null, impact: 'Baixo impacto', startupTimeMs: 120, icon: null },
    { name: 'Agente de backup', command: '"C:\\Program Files\\BackupAgent\\agent.exe" --tray', origin: 'HKLM\\\\Run', enabled: true, canChange: false, unavailableReason: 'Exige privilégio de administrador', impact: 'Não medido', startupTimeMs: null, icon: null },
  ];
  if (cmd === 'set_startup_item_enabled') return { ok: true };
  if (cmd === 'get_startup_registration') return {enabled: false};
  return [];
});
return 'Browser test fixture installed';
})()
