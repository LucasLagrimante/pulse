# Paridade de plataforma (P2-5)

O app é Windows-first, mas roda em Linux e macOS com o mesmo front. A regra do
item: **nenhum texto de tela pode afirmar comportamento de Windows quando o SO é
outro, e nenhuma ação que só existe no Windows pode aparecer como se
funcionasse**.

## Mecanismo

1. O backend expõe `get_platform_info` (`platform_info.rs`) uma vez por sessão.
2. `src/platform.ts` guarda a resposta num store (`useSyncExternalStore`) com um
   palpite síncrono pelo user agent para o primeiro render: sem pista clara
   (jsdom, teste) assume Windows, que é o comportamento histórico.
3. A UI lê textos por `usePlatformCopy()` (render) ou `currentPlatformCopy()`
   (callback e módulo puro). Os dois devolvem `platformCopy(os)` — um objeto
   completo por SO, sem chave opcional e sem fallback silencioso.
4. `src/platform.test.tsx` trava duas invariantes: as três variantes têm
   **exatamente as mesmas chaves**, nenhuma string vazia, e os textos de
   `linux`/`macos` não citam `Windows`, `winget`, `UAC`, `C:`, `Defender` ou
   `PPL`.

## Textos por chave (contrato atual)

| tela | chaves | consumidor |
| --- | --- | --- |
| visão geral | `systemDisk`, `systemDiskUpper`, `startupDetected` | `OverviewView`, `App`, `TrayFlyout`, `telemetry` |
| identidade / splash | `bootCaption`, `aboutIntro`, `aboutEyebrow`, `aboutTagline`, `brandSubtitle` | `Identity`, `InfoView`, `ShellSidebar` |
| arranque | `startWithOs`, `startWithOsAria` | `ShellCommandBar` |
| inicialização | `startupIntro`, `startupReading`, `startupSources` | `appShared`, `StartupView` |
| serviços | `servicesIntro`, `packageManager*` (4), `elevation*` (3), `serviceUnknownSource` | `appShared`, `ServicesHub` |
| arquivos | `fileManagerTitle`, `filesTitle`, `defaultFoldersTitle`, `folderPlaceholder` | `FileExplorer`, `appShared`, `appComponents` |
| desinstalação | `uninstallIntro`, `uninstallReading`, `uninstallWaitHint`, `uninstallStillListed`, `uninstallRegistryTitle`, `uninstallRegistryEmpty`, `uninstallRegistryStage`, `uninstallSortHint` | `appShared`, `UninstallHub` |
| segurança | `securityIntro`, `networkDisclaimer`, `networkElevationHint`, `networkPathUnavailable` | `appShared`, `SecurityHub`, `NetworkSecurity` |
| permissão | `standardPermission`, `canRelaunchElevated`, `privilegeElevatedDetail` | `PrivilegeIndicator` |
| desempenho | `scanResponsiveness`, `activityGpuSortHint`, `activityNetworkHint`, `fanSensorHint`, `cleanupSystemGroupHint` | `DiskAnalyzer`, `ActivityProcessTable`, `ResourceProcessPanel`, `PerformanceModule`, `DiskCleanup` |
| cotas / credenciais | `credentialStore`, `credentialSaveButton` | `SubscriptionUsage` |
| painéis do Shell | `flyoutAudio`, `clockSettingsLabel`, `canOpenSystemDateTime`, `adminFolderHint`, `servicesOutsideSystemDirs`, `servicesAllInSystemDirs` | `TrayFlyout`, `ShellClockPopup`, `DiskCleanup`, `DiskFlow`, `AiServicesAdvisorModal` |

## Ações que só existem no Windows

| comando | comportamento no backend | guarda no front |
| --- | --- | --- |
| `relaunch_as_admin` | UAC (`ShellExecute runas`) | `PrivilegeIndicator` só mostra o botão com `pc.canRelaunchElevated` |
| `open_windows_date_time_settings` | `ms-settings:dateandtime`; erro em outro SO | `ShellClockPopup` só renderiza o botão com `pc.canOpenSystemDateTime` |
| `open_legacy_audio_panel` | `control.exe mmsys.cpl` | `TrayFlyout` só oferece "mais controles de som" quando `osLabel === "Windows"` |
| `win_key_admin_*`, `launcher_trigger_status` | hook de teclado + tarefa agendada | `BetaHub` separa o texto e o caminho por `os === "linux"` |
| Pulse Shell / dock nativa | Win32 + Direct2D | `BetaHub` marca "disponível apenas no Windows 10/11" |

Regra para tela nova: se a ação não tem implementação fora do Windows, **não
renderize** (como o relógio) ou **marque indisponível com motivo** — o botão que
falha sempre é o caso que este item removeu.

## O que esta rodada corrigiu

Até então o `platformCopy` cobria 49 chaves e três introduções de módulo. Os
pontos que ainda escreviam texto de Windows fixo:

1. `ShellClockPopup` chamava `open_windows_date_time_settings` em qualquer SO —
   no Linux o clique sempre devolvia erro. Agora o rodapé depende de
   `canOpenSystemDateTime`.
2. `moduleCopyFor` não trocava as introduções de "Desinstalar programas"
   ("varredura do registro"), "Segurança" (RDP/WSLg) e o título de "Arquivos"
   ("Explorador"). Viraram `uninstallIntro`, `securityIntro` e `filesTitle`.
3. `ResourceProcessPanel` atribuía a falta de bytes por app ao Windows em todas
   as plataformas; `PerformanceModule` atribuía a falta de RPM ao Windows.
   Viraram `activityNetworkHint` e `fanSensorHint`.
4. `telemetry` usava "Disco C:" como fallback quando o chamador não passava o
   rótulo; agora usa `systemDisk`.
5. `FileExplorer` e `DiskAnalyzer` usavam "Explorador de Arquivos" fixo no
   `aria-label` e no `title`; agora usam `fileManagerTitle` / `fileManager`.

## Verificação

- `src/platform.test.tsx`: 10 casos, incluindo paridade de chaves nos três SO,
  relógio sem botão no Linux e com botão no Windows, e introduções de módulo por
  plataforma.
- Detector headless (`shadow-clipping-audit.mjs`, fixture da branch, 1440×900):
  `clipped: []`, `overflowing: []`, `errors: []`, `crash: false` nas 6 abas, nos
  dois temas.
- No Windows nada muda: cada valor novo tem o texto histórico como valor de
  `windows`, e `canOpenSystemDateTime` é `true` lá.

## Limites conhecidos

- O palpite inicial é pelo user agent; até a resposta do backend chegar, um
  Linux pode ver por um frame o texto de Windows. É o preço de não reservar
  espaço em branco no primeiro render.
- `platform.os` não muda em tempo de execução: não há reavaliação se o SO
  "mudar" (não muda sem reiniciar o app).
