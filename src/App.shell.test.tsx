import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";

import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App, { CrashBoundary, ScanFoldersBar } from "./App";
import { extractTopFiles, getFileExtension } from "./DiskAnalyzer";
import { resetDiskCleanupStateForTests } from "./diskCleanupStore";
import { resetDiskAnalyzerStateForTests } from "./diskScanStore";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

let registeredEventListeners: Record<string, (event: unknown) => void> = {};

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn((event: string, handler: (event: unknown) => void) => {
    registeredEventListeners[event] = handler;
    return Promise.resolve(() => {
      delete registeredEventListeners[event];
    });
  }),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn(() => Promise.resolve()),
}));

describe("Pulse application shell", () => {
beforeEach(() => {
  registeredEventListeners = {};
  resetDiskAnalyzerStateForTests();
  resetDiskCleanupStateForTests();
  vi.clearAllMocks();
  vi.mocked(invoke).mockImplementation((command: string) => {
    switch (command) {
      case "get_current_window_label":
        return Promise.resolve("main") as never;
      case "is_current_window_foreground":
        return Promise.resolve(true) as never;
      case "get_system_overview":
        return Promise.resolve({
          cpuPercent: 12.5,
          memoryUsedGb: 8.2,
          memoryTotalGb: 16.0,
          diskUsedGb: 120.0,
          diskTotalGb: 500.0,
          startupItemCount: 4,
          topProcesses: [
            { name: "chrome.exe", id: 1001, memoryMb: 1024 },
            { name: "code.exe", id: 1002, memoryMb: 512 },
            { name: "vmmemWSL", id: 1003, memoryMb: 384 },
          ],
          sampledAtUnixMs: 1725000000,
          source: "Windows CIM",
        }) as never;
      case "get_performance_details":
        return Promise.resolve({
          gpu: { value: "NVIDIA GeForce RTX 4070" },
          vramBytes: { value: 12 * 1024 * 1024 * 1024 },
          temperatureCelsius: { value: 45.5 },
          thermalSensors: [
            { id: "gpu-0", label: "NVIDIA GeForce RTX 4070", celsius: 45.5, source: "nvidia-smi" },
            { id: "acpi-tz00", label: "Zona térmica TZ00", celsius: 41.2, source: "ACPI" },
          ],
        }) as never;
      case "get_performance_devices":
        return Promise.resolve({
          adapters: {
            value: [
              {
                name: "Ethernet",
                description: "Realtek PCIe GbE Family Controller",
                status: "Ativo",
                hardwareInterface: true,
                linkSpeedBps: { value: 1_000_000_000 },
                receivedBps: { value: 1.2 * 1024 ** 2 },
                sentBps: { value: 256 * 1024 },
              },
              {
                name: "Wi-Fi",
                description: "Intel Wi-Fi 6E AX211",
                status: "Inativo",
                hardwareInterface: true,
                linkSpeedBps: { value: 0 },
                receivedBps: { value: null, unavailableReason: "Aguardando a primeira janela de medição" },
                sentBps: { value: null, unavailableReason: "Aguardando a primeira janela de medição" },
              },
            ],
            unavailableReason: null,
          },
          disks: {
            value: [
              {
                index: 0,
                model: "Samsung SSD 990 PRO 1TB",
                mediaType: "SSD",
                busType: "NVMe",
                sizeBytes: { value: 1_000_204_886_016 },
                health: { value: "Saudável" },
                temperatureCelsius: { value: 38 },
              },
            ],
            unavailableReason: null,
          },
          volumes: [
            {
              path: "C:\\",
              label: "Disco Local (C:)",
              totalBytes: 500 * 1024 ** 3,
              freeBytes: 150 * 1024 ** 3,
            },
          ],
        }) as never;
      case "list_recent_files":
      case "refresh_recent_files":
        return Promise.resolve([
          {
            name: "relatorio.pdf",
            path: "C:\\Users\\dev\\Documents\\relatorio.pdf",
            category: "document",
            sizeBytes: 204800,
            modifiedAtUnixMs: 1725000000000,
          },
          {
            name: "foto.png",
            path: "C:\\Users\\dev\\Pictures\\foto.png",
            category: "image",
            sizeBytes: 1048576,
            modifiedAtUnixMs: 1725005000000,
          },
          {
            name: "backup.zip",
            path: "C:\\Users\\dev\\Downloads\\backup.zip",
            category: "archive",
            sizeBytes: 52428800,
            modifiedAtUnixMs: 1724900000000,
          },
        ]) as never;
      case "list_startup_items":
        return Promise.resolve([
          {
            name: "OneDrive",
            command: "onedrive.exe /background",
            origin: "HKCU\\Run",
            enabled: true,
            canChange: true,
          },
        ]) as never;
      case "set_startup_item_enabled":
        return Promise.resolve({
          name: "OneDrive",
          command: "onedrive.exe /background",
          origin: "HKCU\\Run",
          enabled: false,
          canChange: true,
        }) as never;
      case "get_startup_registration":
        return Promise.resolve({ enabled: false }) as never;
      case "set_startup_registration":
        return Promise.resolve({ enabled: true }) as never;
      case "get_self_update_status":
        return Promise.resolve({
          enabled: true,
          currentVersion: "1.5.0",
          phase: "idle",
          availableVersion: null,
          releaseSizeFormatted: "3,6 MB",
          lastCheckedAtUnixMs: null,
          lastUpdatedToVersion: null,
          lastUpdatedFromVersion: null,
          lastUpdatedAtUnixMs: null,
          message: null,
          error: null,
        }) as never;
      case "set_auto_self_update":
        return Promise.resolve({
          enabled: false,
          currentVersion: "1.5.0",
          phase: "idle",
          availableVersion: null,
          releaseSizeFormatted: "3,6 MB",
          lastCheckedAtUnixMs: null,
          lastUpdatedToVersion: null,
          lastUpdatedFromVersion: null,
          lastUpdatedAtUnixMs: null,
          message: null,
          error: null,
        }) as never;
      case "check_self_update":
        return Promise.resolve({
          enabled: true,
          currentVersion: "1.5.0",
          phase: "up_to_date",
          availableVersion: null,
          releaseSizeFormatted: "3,6 MB",
          lastCheckedAtUnixMs: 1725000000000,
          lastUpdatedToVersion: null,
          lastUpdatedFromVersion: null,
          lastUpdatedAtUnixMs: null,
          message: "O Pulse está atualizado.",
          error: null,
        }) as never;
      case "get_debug_mode":
        return Promise.resolve(false) as never;
      case "set_debug_mode":
        return Promise.resolve(true) as never;
      case "get_debug_log":
        return Promise.resolve([
          {
            timestampUnixMs: 1725000000,
            operation: "system_overview",
            durationMs: 45,
            outcome: "ok",
            message: "Concluído",
          },
        ]) as never;
      case "get_custom_scan_folders":
        return Promise.resolve(["D:\\Images\\Screenshots"]) as never;
      case "add_custom_scan_folder":
        return Promise.resolve(["D:\\Images\\Screenshots", "E:\\Projetos"]) as never;
      case "remove_custom_scan_folder":
        return Promise.resolve([]) as never;
      case "get_system_drives":
        return Promise.resolve([
          {
            path: "C:\\",
            label: "Disco Local (C:)",
            totalBytes: 500 * 1024 * 1024 * 1024,
            freeBytes: 150 * 1024 * 1024 * 1024,
          },
        ]) as never;
      case "start_disk_scan":
        return Promise.resolve({
          id: "C:\\",
          name: "C:\\",
          path: "C:\\",
          sizeBytes: 350 * 1024 * 1024 * 1024,
          fileCount: 45000,
          dirCount: 8200,
          isDir: true,
          modifiedAtUnixMs: 1725000000000,
          children: [
            {
              id: "C:\\Program Files",
              name: "Program Files",
              path: "C:\\Program Files",
              sizeBytes: 200 * 1024 * 1024 * 1024,
              fileCount: 25000,
              dirCount: 4000,
              isDir: true,
              modifiedAtUnixMs: 1725000000000,
              children: [
                {
                  id: "C:\\Program Files\\Steam",
                  name: "Steam",
                  path: "C:\\Program Files\\Steam",
                  sizeBytes: 150 * 1024 * 1024 * 1024,
                  fileCount: 18000,
                  dirCount: 2000,
                  isDir: true,
                  modifiedAtUnixMs: 1725000000000,
                  children: [],
                },
              ],
            },
            {
              id: "C:\\pagefile.sys",
              name: "pagefile.sys",
              path: "C:\\pagefile.sys",
              sizeBytes: 16 * 1024 * 1024 * 1024,
              fileCount: 1,
              dirCount: 0,
              isDir: false,
              modifiedAtUnixMs: 1725000000000,
              children: [],
            },
          ],
        }) as never;
      case "cancel_disk_scan":
        return Promise.resolve(true) as never;
      case "open_disk_item":
        return Promise.resolve() as never;
      case "minimize_to_tray":
      case "terminate_process":
      case "exit_app":
      case "show_main_window":
      case "frontend_ready":
      case "boot_complete":
      case "hide_tray_flyout":
      case "open_recent_file":
      case "open_recent_file_location":
        return Promise.resolve() as never;
      default:
        return Promise.resolve() as never;
    }
  });
});

it("defers collection in the tray and refreshes as soon as the main window returns", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("main") as never;
    if (command === "is_current_window_foreground") return Promise.resolve(false) as never;
    if (command === "get_system_overview") {
      return Promise.resolve({
        cpuPercent: 12,
        memoryUsedGb: 8,
        memoryTotalGb: 16,
        diskUsedGb: 120,
        diskTotalGb: 500,
        startupItemCount: 1,
        topProcesses: [],
        sampledAtUnixMs: 1725000000,
        source: "Native Win32",
      }) as never;
    }
    if (command === "get_startup_registration") {
      return Promise.resolve({ enabled: false }) as never;
    }
    if (command === "get_performance_details") return Promise.resolve({}) as never;
    return Promise.resolve([]) as never;
  });

  const clearTimeoutSpy = vi.spyOn(window, "clearTimeout");
  render(<App />);

  await waitFor(() => {
    expect(registeredEventListeners["pulse://foreground-changed"]).toBeDefined();
  });
  expect(invoke).not.toHaveBeenCalledWith("get_system_overview");

  act(() => {
    registeredEventListeners["pulse://foreground-changed"]({ payload: true });
  });
  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("get_system_overview", { includeIcons: false });
  });

  clearTimeoutSpy.mockClear();
  act(() => {
    registeredEventListeners["pulse://foreground-changed"]({ payload: false });
  });
  expect(clearTimeoutSpy).toHaveBeenCalled();
  clearTimeoutSpy.mockRestore();
});

it("does not poll the Debug audit while the main window is out of the foreground", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("main") as never;
    if (command === "is_current_window_foreground") return Promise.resolve(false) as never;
    if (command === "get_debug_mode") return Promise.resolve(true) as never;
    if (command === "get_debug_log") return Promise.resolve([]) as never;
    if (command === "get_debug_audit_info") return Promise.resolve({}) as never;
    if (command === "get_startup_registration") {
      return Promise.resolve({ enabled: false }) as never;
    }
    if (command === "get_performance_details") return Promise.resolve({}) as never;
    return Promise.resolve([]) as never;
  });

  const setIntervalSpy = vi.spyOn(window, "setInterval");
  const debugPollIntervals = () =>
    setIntervalSpy.mock.calls.filter(([, delay]) => delay === 2000).length;

  render(<App />);

  await waitFor(() => {
    expect(registeredEventListeners["pulse://foreground-changed"]).toBeDefined();
  });
  const debugButton = await screen.findByRole("button", { name: /Debug/ });
  const before = debugPollIntervals();

  act(() => {
    fireEvent.click(debugButton);
  });
  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("get_debug_log");
  });
  expect(debugPollIntervals()).toBe(before);

  act(() => {
    registeredEventListeners["pulse://foreground-changed"]({ payload: true });
  });
  await waitFor(() => {
    expect(debugPollIntervals()).toBe(before + 1);
  });
  setIntervalSpy.mockRestore();
});

it("starts the initial collection with the splash active and reveals the main window when the boot ends", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("main") as never;
    // A `main` está oculta atrás da splash: nunca recebe foco antes do boot.
    if (command === "is_current_window_foreground") return Promise.resolve(false) as never;
    if (command === "frontend_ready") return Promise.resolve(true) as never;
    if (command === "get_system_overview") {
      return Promise.resolve({
        cpuPercent: 12,
        memoryUsedGb: 8,
        memoryTotalGb: 16,
        diskUsedGb: 120,
        diskTotalGb: 500,
        startupItemCount: 1,
        topProcesses: [],
        sampledAtUnixMs: 1725000000,
        source: "Native Win32",
      }) as never;
    }
    if (command === "get_startup_registration") return Promise.resolve({ enabled: false }) as never;
    if (command === "get_performance_details") return Promise.resolve({}) as never;
    return Promise.resolve([]) as never;
  });

  render(<App />);

  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("get_system_overview", { includeIcons: false });
  });
  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("boot_complete");
  }, { timeout: 4000 });
});

it("renders the product identity, primary areas and unified dashboard", async () => {
  const { container } = render(<App />);

  expect(screen.getByRole("heading", { name: "Pulse" })).toBeInTheDocument();
  expect(screen.getByRole("status", { name: "Iniciando o Pulse" })).toBeInTheDocument();
  expect(screen.queryByText("POR LUCAS LAGRIMANTE")).not.toBeInTheDocument();
  expect(screen.getByRole("navigation", { name: "Navegação principal" })).toHaveTextContent(
    "Visão geral",
  );
  expect(screen.getByRole("navigation", { name: "Navegação principal" })).toHaveTextContent(
    "Atividade",
  );
  expect(screen.getByRole("navigation", { name: "Navegação principal" })).toHaveTextContent(
    "Desempenho",
  );
  expect(screen.getByRole("navigation", { name: "Navegação principal" })).toHaveTextContent(
    "Armazenamento",
  );
  expect(screen.getByRole("navigation", { name: "Navegação principal" })).toHaveTextContent(
    "Inicialização e segurança",
  );

  expect(screen.getByRole("heading", { name: "Painel de telemetria local" })).toBeInTheDocument();
  expect(screen.getByText("CPU agora")).toBeInTheDocument();
  expect(screen.getByRole("img", { name: "Gráfico de tendência de CPU" })).toBeInTheDocument();
  expect(screen.getByText("Memória RAM")).toBeInTheDocument();
  expect(screen.getByRole("img", { name: "Gráfico de tendência de memória RAM" })).toBeInTheDocument();
  expect(screen.getByText("Disco C:")).toBeInTheDocument();
  expect(screen.getByRole("group", { name: "Gráfico de ocupação de disco" })).toBeInTheDocument();
  expect(screen.getByText("Inicialização")).toBeInTheDocument();
  expect(container.querySelector(".metric-grid .meter")).not.toBeInTheDocument();

  await waitFor(() => {
    expect(screen.getAllByText("chrome.exe")[0]).toBeInTheDocument();
    expect(screen.getByText("relatorio.pdf")).toBeInTheDocument();
  });

  await waitFor(() => {
    const startupLabel = screen.getByText("Itens detectados no Windows");
    expect(startupLabel.parentElement?.querySelector("strong")?.textContent).toBe("1");
    expect(startupLabel.parentElement).toHaveTextContent("1 ATIVO");
  });
});

it("mantém a densidade da Visão geral sem perder estado", async () => {
  render(<App />);

  await waitFor(() => {
    expect(screen.getByText("Processos com mais RAM")).toBeInTheDocument();
  });

  // Selo "AO VIVO" do painel saiu: o cartão de CPU/RAM já anuncia o estado ao vivo.
  const processPanel = screen.getByText("Processos com mais RAM").closest("section");
  expect(processPanel).not.toBeNull();
  expect(within(processPanel as HTMLElement).queryByText("AO VIVO")).not.toBeInTheDocument();

  // Eyebrows de seção só repetiam o título de cada painel.
  expect(screen.queryByText("ESCOPO DE VARREDURA")).not.toBeInTheDocument();
  expect(screen.queryByText("ESCOPO LOCAL")).not.toBeInTheDocument();

  // Chip padrão: rótulo curto, lista de pastas no title, sem badge que repete "Padrão".
  const defaultFolder = screen.getByText("Padrão do Usuário");
  const chip = defaultFolder.closest(".scan-folder-chip") as HTMLElement;
  expect(chip.getAttribute("title")).toContain("Downloads");
  expect(within(chip).queryByText("PADRÃO")).not.toBeInTheDocument();

  // Disco: o cartão do painel já mostra o GB usado, então o medidor não repete o valor.
  // (O rótulo tem cobertura unitária em Charts.test.tsx.)
});

it("shows discreet authorship details and opens official contact links", async () => {
  render(<App />);

  await waitFor(() => expect(screen.getAllByText("chrome.exe")[0]).toBeInTheDocument());
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Sobre o Pulse" }));
  });

  expect(screen.getByRole("heading", { name: "Sobre o Pulse." })).toBeInTheDocument();
  expect(screen.getByText("Lucas Lagrimante")).toBeInTheDocument();

  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /lagrimante\.com\.br/ }));
    fireEvent.click(screen.getByRole("button", { name: /llagrimante@gmail\.com/ }));
  });

  expect(openUrl).toHaveBeenCalledWith("https://lagrimante.com.br/");
  expect(openUrl).toHaveBeenCalledWith("mailto:llagrimante@gmail.com");

  // Verifica atualização manual na tela Sobre o Pulse
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: /Verificar atualização/ }));
  });
  expect(invoke).toHaveBeenCalledWith("check_self_update", { installIfAvailable: true });
  expect(await screen.findByText(/O Pulse está atualizado\./)).toBeInTheDocument();
});

it("defaults auto-update on startup to enabled and persists toggle changes", async () => {
  render(<App />);

  const autoUpdateCheckbox = await screen.findByRole("checkbox", { name: "Atualizar ao iniciar" });
  expect(autoUpdateCheckbox).toBeChecked();

  await act(async () => {
    fireEvent.click(autoUpdateCheckbox);
  });

  expect(invoke).toHaveBeenCalledWith("set_auto_self_update", { enabled: false });
  expect(autoUpdateCheckbox).not.toBeChecked();

  // Emite evento de progresso do backend para validar reatividade da UI
  act(() => {
    registeredEventListeners["pulse://self-update-status"]?.({
      payload: {
        enabled: true,
        currentVersion: "1.4.0",
        phase: "downloading",
        availableVersion: "1.5.0",
        releaseSizeFormatted: "3,6 MB",
        lastCheckedAtUnixMs: Date.now(),
        lastUpdatedToVersion: null,
        lastUpdatedFromVersion: null,
        lastUpdatedAtUnixMs: null,
        message: "Baixando Pulse 1.5.0…",
        error: null,
      },
    });
  });

  expect(autoUpdateCheckbox).toBeChecked();
  expect(screen.getByText("Baixando atualização do Pulse (1.5.0)…")).toBeInTheDocument();
});

it("opens the corresponding module from a telemetry card", async () => {
  render(<App />);

  await waitFor(() => {
    expect(screen.getAllByText("chrome.exe")[0]).toBeInTheDocument();
    expect(screen.getByText("relatorio.pdf")).toBeInTheDocument();
  });

  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Abrir desempenho — CPU" }));
  });

  expect(screen.getByRole("button", { name: /Desempenho/ })).toHaveAttribute(
    "aria-current",
    "page",
  );
  // O painel de Desempenho é lazy (P2-3): espera o chunk resolver antes de medir o DOM.
  await waitFor(() => {
    expect(
      screen.getByRole("heading", { name: "Recursos em uso" }),
    ).toBeInTheDocument();
    expect(screen.getByText("NVIDIA GeForce RTX 4070", { selector: ".gpu-name" })).toBeInTheDocument();
  });
  // O nome também aparece na lista de sensores térmicos; ancora no painel da GPU.
  const gpuName = screen.getByText("NVIDIA GeForce RTX 4070", { selector: ".gpu-name" });
  expect(gpuName).toHaveClass("gpu-name");
  expect(gpuName).toHaveAttribute("title", "NVIDIA GeForce RTX 4070");
});

it("opens Inicialização e segurança from its telemetry card", async () => {
  render(<App />);

  await act(async () => {
    fireEvent.click(
      screen.getByRole("button", { name: "Abrir inicialização e segurança" }),
    );
  });

  expect(screen.getByRole("button", { name: /Inicialização e segurança/ })).toHaveAttribute(
    "aria-current",
    "page",
  );
  await waitFor(() => {
    expect(screen.getByLabelText("Buscar itens de inicialização")).toBeInTheDocument();
  });
});

it("hides unavailable hardware metrics instead of rendering empty gauges", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    switch (command) {
      case "get_current_window_label":
        return Promise.resolve("main") as never;
      case "is_current_window_foreground":
        return Promise.resolve(true) as never;
      case "get_performance_details":
        return Promise.resolve({
          gpu: { value: null, unavailableReason: "Driver genérico do Windows" },
          vramBytes: { value: null, unavailableReason: "VRAM não exposta pelo driver" },
          temperatureCelsius: { value: null, unavailableReason: "Temperatura não exposta pelo driver WMI" },
        }) as never;
      case "get_system_overview":
        return Promise.resolve({
          cpuPercent: 5,
          gpuPercent: null,
          memoryUsedGb: 4,
          memoryTotalGb: 16,
          diskUsedGb: 100,
          diskTotalGb: 500,
          startupItemCount: 1,
          topProcesses: [],
        }) as never;
      default:
        return Promise.resolve() as never;
    }
  });

  const { container } = render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Desempenho/ }));

  await waitFor(() => {
    expect(screen.getByText("CPU AGORA")).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Gráfico detalhado de CPU" })).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Gráfico detalhado de Memória RAM" })).toBeInTheDocument();
    expect(screen.getByText("Driver genérico do Windows")).toBeInTheDocument();
  });

  expect(screen.queryByText("CONTROLADORA GRÁFICA")).not.toBeInTheDocument();
  expect(screen.queryByText("Utilização não exposta por esta fonte")).not.toBeInTheDocument();
  expect(screen.queryByRole("region", { name: "Gráfico detalhado de GPU" })).not.toBeInTheDocument();
  expect(screen.queryByText("VRAM / TEMPERATURA")).not.toBeInTheDocument();
  expect(screen.queryByText("VRAM DEDICADA")).not.toBeInTheDocument();
  expect(screen.queryByText("TEMPERATURA")).not.toBeInTheDocument();
  expect(screen.queryByText("VRAM não exposta pelo driver")).not.toBeInTheDocument();
  expect(screen.queryByText("Temperatura não exposta pelo driver WMI")).not.toBeInTheDocument();

  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  expect(container.querySelector(".focused-grid .meter")).not.toBeInTheDocument();
});

it("shows temperatures inside the CPU and GPU cards without an extra panel", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    switch (command) {
      case "get_current_window_label":
        return Promise.resolve("main") as never;
      case "is_current_window_foreground":
        return Promise.resolve(true) as never;
      case "get_performance_details":
        return Promise.resolve({
          gpu: { value: "NVIDIA GeForce RTX 4070 SUPER" },
          vramBytes: { value: null, unavailableReason: "VRAM não exposta" },
          temperatureCelsius: { value: 67 },
          thermalSensors: [
            { id: "lhm-cpu", label: "CPU Package", celsius: 54.2, source: "LibreHardwareMonitor" },
            { id: "gpu-0", label: "NVIDIA GeForce RTX 4070 SUPER", celsius: 67, source: "nvidia-smi" },
          ],
        }) as never;
      case "get_system_overview":
        return Promise.resolve({
          cpuPercent: 10,
          memoryUsedGb: 8,
          memoryTotalGb: 16,
          diskUsedGb: 100,
          diskTotalGb: 500,
          startupItemCount: 1,
          topProcesses: [],
        }) as never;
      default:
        return Promise.resolve() as never;
    }
  });

  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Desempenho/ }));

  await waitFor(() => {
    expect(screen.getByText("54,2 °C · CPU Package")).toBeInTheDocument();
    expect(screen.getByText("67 °C · NVIDIA GeForce RTX 4070 SUPER")).toBeInTheDocument();
  });
  expect(screen.queryByText("TEMPERATURAS")).not.toBeInTheDocument();
  expect(screen.queryByText("VRAM / TEMPERATURAS")).not.toBeInTheDocument();
});

it("renders live GPU utilization from engine counters when the driver exposes them", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    switch (command) {
      case "get_current_window_label":
        return Promise.resolve("main") as never;
      case "is_current_window_foreground":
        return Promise.resolve(true) as never;
      case "get_performance_details":
        return Promise.resolve({
          gpu: { value: "NVIDIA GeForce RTX 4070 SUPER" },
        }) as never;
      case "get_system_overview":
        return Promise.resolve({
          cpuPercent: 10,
          gpuPercent: 37.5,
          memoryUsedGb: 8,
          memoryTotalGb: 16,
          diskUsedGb: 100,
          diskTotalGb: 500,
          startupItemCount: 1,
          topProcesses: [],
        }) as never;
      default:
        return Promise.resolve() as never;
    }
  });

  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Desempenho/ }));

  await waitFor(() => {
    expect(screen.getByText("USO DA GPU EM TEMPO REAL")).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Gráfico detalhado de GPU" })).toBeInTheDocument();
    expect(screen.getByText("37,5%")).toBeInTheDocument();
  });

  expect(screen.queryByText("Utilização não exposta por esta fonte")).not.toBeInTheDocument();
  expect(screen.queryByText("CONTROLADORA GRÁFICA")).not.toBeInTheDocument();
});

it("renders network throughput and physical storage cards in the performance module", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    switch (command) {
      case "get_current_window_label":
        return Promise.resolve("main") as never;
      case "is_current_window_foreground":
        return Promise.resolve(true) as never;
      case "get_system_overview":
        return Promise.resolve({
          cpuPercent: 12.5,
          memoryUsedGb: 8.2,
          memoryTotalGb: 16.0,
          diskUsedGb: 120.0,
          diskTotalGb: 500.0,
          startupItemCount: 4,
          topProcesses: [],
          sampledAtUnixMs: 1725000000,
          source: "Windows CIM",
        }) as never;
      case "get_performance_details":
        return Promise.resolve({
          gpu: { value: "NVIDIA GeForce RTX 4070" },
        }) as never;
      case "get_performance_devices":
        return Promise.resolve({
          adapters: {
            value: [
              {
                name: "Ethernet",
                description: "Realtek PCIe GbE Family Controller",
                status: "Ativo",
                hardwareInterface: true,
                linkSpeedBps: { value: 1_000_000_000 },
                receivedBps: { value: 1.2 * 1024 ** 2 },
                sentBps: { value: 256 * 1024 },
              },
            ],
            unavailableReason: null,
          },
          disks: {
            value: [
              {
                index: 0,
                model: "Samsung SSD 990 PRO 1TB",
                mediaType: "SSD",
                busType: "NVMe",
                sizeBytes: { value: 1_000_204_886_016 },
                health: { value: "Saudável" },
                temperatureCelsius: { value: 38 },
              },
            ],
            unavailableReason: null,
          },
          volumes: [
            {
              path: "C:\\",
              label: "Disco Local (C:)",
              totalBytes: 500 * 1024 ** 3,
              freeBytes: 150 * 1024 ** 3,
            },
          ],
        }) as never;
      default:
        return Promise.resolve() as never;
    }
  });

  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Desempenho/ }));

  await waitFor(() => {
    expect(screen.getByText("REDE")).toBeInTheDocument();
    expect(screen.getByText("ARMAZENAMENTO FÍSICO")).toBeInTheDocument();
    expect(screen.getByText("Ethernet")).toBeInTheDocument();
    expect(screen.getByText("Samsung SSD 990 PRO 1TB")).toBeInTheDocument();
    expect(screen.getByText("SSD")).toBeInTheDocument();
    expect(screen.getByText("NVMe")).toBeInTheDocument();
    expect(screen.getByText("Saudável")).toBeInTheDocument();
    expect(screen.getByText("150 GB livres")).toBeInTheDocument();
    expect(screen.getAllByText(/1,2 MB\/s/).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/256 KB\/s/).length).toBeGreaterThan(0);
  });
});

it("handles the tray icon and close confirmation modal with exact question", async () => {
  render(<App />);

  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

  await waitFor(() => {
    expect(registeredEventListeners["pulse://close-requested"]).toBeDefined();
  });
  expect(screen.queryByRole("button", { name: "Fechar ou minimizar o aplicativo" })).not.toBeInTheDocument();
  act(() => {
    registeredEventListeners["pulse://close-requested"]({});
  });

  const dialog = screen.getByRole("dialog");
  expect(dialog).toBeInTheDocument();
  expect(
    screen.getByText("Você quer fechar mesmo ou quer ir para o tray icon?"),
  ).toBeInTheDocument();

  fireEvent.click(screen.getByRole("button", { name: "CANCELAR" }));
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

  act(() => {
    registeredEventListeners["pulse://close-requested"]({});
  });

  await waitFor(() => {
    expect(
      screen.getByText("Você quer fechar mesmo ou quer ir para o tray icon?"),
    ).toBeInTheDocument();
  });

  fireEvent.click(screen.getByRole("button", { name: "IR PARA O TRAY ICON" }));
  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("minimize_to_tray_and_remember");
  });
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

  fireEvent.click(screen.getByRole("button", { name: "Minimizar para o tray icon" }));
  expect(invoke).toHaveBeenCalledWith("minimize_to_tray");
});

it("confirms and closes an application from the Atividade module", async () => {
  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Atividade/ }));

  await waitFor(() => {
    expect(screen.getByRole("button", { name: "Fechar chrome.exe" })).toBeInTheDocument();
  });
  fireEvent.click(screen.getByRole("button", { name: "Fechar chrome.exe" }));
  expect(screen.getByRole("dialog", { name: "Fechar chrome.exe?" })).toBeInTheDocument();

  fireEvent.click(screen.getByRole("button", { name: "FECHAR APLICATIVO" }));
  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("terminate_process", { id: 1001 });
  });
});

it("keeps devices and thermal telemetry out of the poll while another tab is open", async () => {
  vi.useFakeTimers();
  try {
    render(<App />);
    // Deixa o arranque resolver label/foreground e montar a primeira amostra.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(9200);
    });

    const commands = () =>
      vi.mocked(invoke).mock.calls.map(call => call[0] as string);
    const counted = (command: string) =>
      commands().filter(name => name === command).length;

    // O overview continua no poll: é o que o shell e o flyout consomem.
    expect(counted("get_system_overview")).toBeGreaterThan(1);
    // Dispositivos e térmica só alimentam a aba Desempenho.
    expect(counted("get_performance_devices")).toBe(0);
    expect(counted("get_hardware_telemetry")).toBe(0);

    fireEvent.click(screen.getByRole("button", { name: /Desempenho/ }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });

    // Com a aba aberta, o poll volta a pedir as duas fontes.
    expect(counted("get_performance_devices")).toBeGreaterThan(1);
    expect(counted("get_hardware_telemetry")).toBeGreaterThan(1);
  } finally {
    vi.useRealTimers();
  }
});

it("shows aggregated CPU and GPU usage per process group in Atividade", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("main") as never;
    if (command === "is_current_window_foreground") return Promise.resolve(true) as never;
    if (command === "get_system_overview") {
      return Promise.resolve({
        cpuPercent: 20,
        memoryUsedGb: 6,
        memoryTotalGb: 16,
        diskUsedGb: 100,
        diskTotalGb: 500,
        startupItemCount: 1,
        topProcesses: [
          {
            name: "chrome.exe",
            displayName: "Google Chrome",
            id: 1001,
            memoryMb: 1024,
            processIds: [1001, 1002],
            processCount: 2,
            cpuPercent: 31.4,
            gpuPercent: 7.2,
          },
          { name: "code.exe", id: 1003, memoryMb: 512, cpuPercent: 4.0, gpuPercent: 0 },
        ],
      }) as never;
    }
    return Promise.resolve() as never;
  });

  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Atividade/ }));

  await waitFor(() => {
    expect(screen.getByText("31,4%")).toBeInTheDocument();
  });
  expect(screen.getByText("7,2%")).toBeInTheDocument();
  expect(screen.getByText("4%")).toBeInTheDocument();
  // Zero medido é uso real sem GPU, não indisponibilidade.
  expect(screen.getByText("0%")).toBeInTheDocument();
  expect(screen.getByText("CPU")).toBeInTheDocument();
  expect(screen.getByText("GPU")).toBeInTheDocument();
});

it("sorts process groups by RAM, CPU and GPU from the Atividade header", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("main") as never;
    if (command === "is_current_window_foreground") return Promise.resolve(true) as never;
    if (command === "get_system_overview") {
      return Promise.resolve({
        cpuPercent: 20,
        memoryUsedGb: 6,
        memoryTotalGb: 16,
        diskUsedGb: 100,
        diskTotalGb: 500,
        startupItemCount: 1,
        topProcesses: [
          { name: "chrome.exe", id: 1, memoryMb: 512, cpuPercent: 8, gpuPercent: 2 },
          { name: "code.exe", id: 2, memoryMb: 1024, cpuPercent: 4, gpuPercent: 9 },
          { name: "explorer.exe", id: 3, memoryMb: 300, cpuPercent: 31, gpuPercent: 12 },
        ],
      }) as never;
    }
    return Promise.resolve() as never;
  });

  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Atividade/ }));

  await waitFor(() => {
    expect(screen.getByText("31%")).toBeInTheDocument();
  });

  const firstRow = () => document.querySelector(".dt-row")?.textContent ?? "";
  // A coleta entrega o ranking por memória: code (1024 MB) primeiro.
  expect(firstRow()).toContain("code.exe");

  fireEvent.click(screen.getByRole("button", { name: /Ordenar por CPU/ }));
  expect(firstRow()).toContain("explorer.exe");

  fireEvent.click(screen.getByRole("button", { name: /Ordenar por CPU/ }));
  expect(firstRow()).toContain("code.exe");
  expect(screen.getByRole("button", { name: /Ordenar por CPU, crescente/ })).toBeInTheDocument();

  fireEvent.click(screen.getByRole("button", { name: /Ordenar por GPU/ }));
  expect(firstRow()).toContain("explorer.exe");
  expect(screen.getByText(/ordenados por GPU/)).toBeInTheDocument();
});

it("marks GPU as unavailable when the driver exposes no engine counters", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("main") as never;
    if (command === "is_current_window_foreground") return Promise.resolve(true) as never;
    if (command === "get_system_overview") {
      return Promise.resolve({
        cpuPercent: 9,
        memoryUsedGb: 5,
        memoryTotalGb: 16,
        diskUsedGb: 100,
        diskTotalGb: 500,
        startupItemCount: 1,
        topProcesses: [
          { name: "explorer.exe", id: 900, memoryMb: 300, cpuPercent: 1.5, gpuPercent: null },
        ],
      }) as never;
    }
    return Promise.resolve() as never;
  });

  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Atividade/ }));

  await waitFor(() => {
    expect(screen.getByText("GPU —")).toBeInTheDocument();
  });
  expect(screen.queryByText("GPU")).not.toBeInTheDocument();
});

it("explains the wider impact before shutting down vmmemWSL", async () => {
  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Atividade/ }));

  const closeButton = await screen.findByRole("button", { name: "Fechar vmmemWSL" });
  fireEvent.click(closeButton);

  const dialog = screen.getByRole("dialog", { name: "Fechar vmmemWSL?" });
  expect(dialog).toHaveTextContent("todas as distribuições e processos Linux");
  fireEvent.click(screen.getByRole("button", { name: "DESLIGAR WSL" }));

  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("terminate_process", { id: 1003 });
  });
});

it("filters and sorts recent files with visible dates and sizes", async () => {
  render(<App />);

  await waitFor(() => {
    expect(screen.getByText("relatorio.pdf")).toBeInTheDocument();
    expect(screen.getByText("foto.png")).toBeInTheDocument();
    expect(screen.getByText("backup.zip")).toBeInTheDocument();
  });

  // Exibição visível de tamanho e data
  expect(screen.getByText("200,0 KB")).toBeInTheDocument();
  expect(screen.getByText("1,0 MB")).toBeInTheDocument();
  expect(screen.getByText("50,0 MB")).toBeInTheDocument();

  // Filtro de busca
  const searchInput = screen.getByRole("textbox", { name: "Buscar arquivos" });
  fireEvent.change(searchInput, { target: { value: "relatorio" } });
  expect(screen.getByText("relatorio.pdf")).toBeInTheDocument();
  expect(screen.queryByText("foto.png")).not.toBeInTheDocument();
  expect(screen.queryByText("backup.zip")).not.toBeInTheDocument();

  fireEvent.change(searchInput, { target: { value: "" } });
  const categorySelect = screen.getByRole("combobox", { name: "Filtrar categoria" });
  fireEvent.change(categorySelect, { target: { value: "image" } });
  expect(screen.queryByText("relatorio.pdf")).not.toBeInTheDocument();
  expect(screen.getByText("foto.png")).toBeInTheDocument();

  // Ordenação
  fireEvent.change(categorySelect, { target: { value: "" } });
  const sortSelect = screen.getByRole("combobox", { name: "Ordenar arquivos" });

  // Ordenar por tamanho (maior primeiro) -> backup.zip (50MB) deve ser o primeiro
  fireEvent.change(sortSelect, { target: { value: "size" } });
  let rows = Array.from(document.querySelectorAll(".recent-list .file-row"));
  expect(rows[0]?.querySelector(".file-name")?.textContent).toBe("backup.zip");

  // Ordenar por nome (A-Z) -> backup.zip, foto.png, relatorio.pdf
  fireEvent.change(sortSelect, { target: { value: "name" } });
  rows = Array.from(document.querySelectorAll(".recent-list .file-row"));
  expect(rows[0]?.querySelector(".file-name")?.textContent).toBe("backup.zip");
  expect(rows[1]?.querySelector(".file-name")?.textContent).toBe("foto.png");
  expect(rows[2]?.querySelector(".file-name")?.textContent).toBe("relatorio.pdf");

  // Ordenar por mais antigo -> backup.zip (timestamp mais baixo)
  fireEvent.change(sortSelect, { target: { value: "oldest" } });
  rows = Array.from(document.querySelectorAll(".recent-list .file-row"));
  expect(rows[0]?.querySelector(".file-name")?.textContent).toBe("backup.zip");
});

it("allows opening recent file and file location", async () => {
  render(<App />);

  await waitFor(() => {
    expect(screen.getByText("foto.png")).toBeInTheDocument();
  });

  const openButtons = screen.getAllByRole("button", { name: "Abrir" });
  fireEvent.click(openButtons[0]);
  expect(invoke).toHaveBeenCalledWith("open_recent_file", {
    path: "C:\\Users\\dev\\Pictures\\foto.png",
  });

  const locationButtons = screen.getAllByRole("button", { name: "Localização" });
  fireEvent.click(locationButtons[0]);
  expect(invoke).toHaveBeenCalledWith("open_recent_file_location", {
    path: "C:\\Users\\dev\\Pictures\\foto.png",
  });
});

it("allows managing custom scan folders in Visão geral (including adding and removing D:\\Images\\Screenshots)", async () => {
  render(<App />);

  await waitFor(() => {
    expect(screen.getByLabelText("Remover pasta D:\\Images\\Screenshots")).toBeVisible();
  });

  // Test adding a folder
  const input = screen.getByLabelText("Caminho da nova pasta para vasculhar");
  fireEvent.change(input, { target: { value: "E:\\Projetos" } });
  fireEvent.click(screen.getByRole("button", { name: "+ ADICIONAR PASTA" }));

  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("add_custom_scan_folder", {
      path: "E:\\Projetos",
    });
  });

  // Test removing a custom folder
  const removeBtn = screen.getByLabelText("Remover pasta D:\\Images\\Screenshots");
  fireEvent.click(removeBtn);

  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("remove_custom_scan_folder", {
      path: "D:\\Images\\Screenshots",
    });
  });
});

it("renders ScanFoldersBar standalone component correctly and toggles collapse", () => {
  const onAdd = vi.fn();
  const onRemove = vi.fn();
  const onChange = vi.fn();

  render(
    <ScanFoldersBar
      customFolders={["D:\\Images\\Screenshots"]}
      newFolderPath=""
      loading={false}
      onNewFolderPathChange={onChange}
      onAddFolder={onAdd}
      onRemoveFolder={onRemove}
    />,
  );

  expect(screen.getByText("Pastas monitoradas (7)")).toBeInTheDocument();
  expect(screen.getByText("D:\\Images\\Screenshots")).toBeInTheDocument();

  // Toggle collapse
  const toggleBtn = screen.getByRole("button", { name: "OCULTAR PASTAS" });
  fireEvent.click(toggleBtn);
  expect(screen.queryByText("D:\\Images\\Screenshots")).not.toBeInTheDocument();

  fireEvent.click(screen.getByRole("button", { name: "CONFIGURAR PASTAS" }));
  expect(screen.getByText("D:\\Images\\Screenshots")).toBeInTheDocument();
});

it("handles toggling startup item", async () => {
  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Inicialização e segurança/ }));

  await waitFor(() => {
    expect(screen.getByText("OneDrive")).toBeInTheDocument();
  });

  const checkbox = screen.getByRole("checkbox", { name: "Desativar OneDrive" });
  await act(async () => {
    fireEvent.click(checkbox);
  });

  expect(invoke).toHaveBeenCalledWith("set_startup_item_enabled", {
    name: "OneDrive",
    origin: "HKCU\\Run",
    enabled: false,
  });
});

it("displays slowest startup items with impact badges and correctly marks disabled items", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "list_startup_items") {
      return Promise.resolve([
        {
          name: "FastUtility",
          command: "fast.exe",
          origin: "HKCU\\Run",
          enabled: true,
          canChange: true,
          impact: "Baixo impacto",
          startupTimeMs: 120,
        },
        {
          name: "HeavyGameClient",
          command: "heavy.exe",
          origin: "HKCU\\Run",
          enabled: true,
          canChange: true,
          impact: "Alto impacto",
          startupTimeMs: 2400,
        },
        {
          name: "DisabledService",
          command: "service.exe",
          origin: "HKLM\\Run",
          enabled: false,
          canChange: true,
          impact: "Médio impacto",
          startupTimeMs: 600,
        },
      ]) as never;
    }
    if (command === "set_startup_item_enabled") {
      return Promise.resolve({
        name: "DisabledService",
        command: "service.exe",
        origin: "HKLM\\Run",
        enabled: true,
        canChange: true,
        impact: "Médio impacto",
        startupTimeMs: 600,
      }) as never;
    }
    return Promise.resolve([]) as never;
  });

  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Inicialização e segurança/ }));

  await waitFor(() => {
    expect(screen.getByText("HeavyGameClient")).toBeInTheDocument();
    expect(screen.getByText("DisabledService")).toBeInTheDocument();
    expect(screen.getByText("FastUtility")).toBeInTheDocument();
  });

  // Itens desativados são identificados corretamente
  expect(screen.getByText("Desativado")).toBeInTheDocument();
  const enableCheckbox = screen.getByRole("checkbox", { name: "Ativar DisabledService" });
  expect(enableCheckbox).not.toBeChecked();

  // Verificação de métricas dos mais lentos
  expect(screen.getByText("Alto impacto · 2,4 s")).toBeInTheDocument();
  expect(screen.getByText(/1 aplicativo de alto impacto detectado/)).toBeInTheDocument();

  // Reativação de item desativado
  await act(async () => {
    fireEvent.click(enableCheckbox);
  });
  expect(invoke).toHaveBeenCalledWith("set_startup_item_enabled", {
    name: "DisabledService",
    origin: "HKLM\\Run",
    enabled: true,
  });
});

it("renders and toggles startup items from user Startup folder and AppX packages (Wispr Flow and ChatGPT)", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "list_startup_items") {
      return Promise.resolve([
        {
          name: "Wispr Flow",
          command: "C:\\Users\\user\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Startup\\Wispr Flow.lnk",
          origin: "Startup (Usuário)",
          enabled: true,
          canChange: true,
          impact: "Não medido",
          startupTimeMs: null,
        },
        {
          name: "ChatGPT",
          command: "OpenAI.ChatGPT-Desktop_2p2nqsd0c76g0!ChatGPT",
          origin: "Pacote Windows (AppX)",
          enabled: false,
          canChange: true,
          impact: "Não medido",
          startupTimeMs: null,
        },
      ]) as never;
    }
    if (command === "set_startup_item_enabled") {
      return Promise.resolve({
        name: "ChatGPT",
        command: "OpenAI.ChatGPT-Desktop_2p2nqsd0c76g0!ChatGPT",
        origin: "Pacote Windows (AppX)",
        enabled: true,
        canChange: true,
        impact: "Não medido",
        startupTimeMs: null,
      }) as never;
    }
    return Promise.resolve([]) as never;
  });

  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Inicialização e segurança/ }));

  await waitFor(() => {
    expect(screen.getByText("Wispr Flow")).toBeInTheDocument();
    expect(screen.getByText("ChatGPT")).toBeInTheDocument();
  });

  const enableChatGptCheckbox = screen.getByRole("checkbox", { name: "Ativar ChatGPT" });
  expect(enableChatGptCheckbox).not.toBeChecked();

  await act(async () => {
    fireEvent.click(enableChatGptCheckbox);
  });

  expect(invoke).toHaveBeenCalledWith("set_startup_item_enabled", {
    name: "ChatGPT",
    origin: "Pacote Windows (AppX)",
    enabled: true,
  });
});

it("uses active items followed by the slowest items as the default startup order", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "list_startup_items") {
      return Promise.resolve([
        { name: "Quick", command: "quick.exe", origin: "HKCU\\Run", enabled: true, canChange: true, impact: "Baixo impacto", startupTimeMs: 120 },
        { name: "Slow", command: "slow.exe", origin: "HKCU\\Run", enabled: true, canChange: true, impact: "Alto impacto", startupTimeMs: 1800 },
        { name: "Off", command: "off.exe", origin: "HKLM\\Run", enabled: false, canChange: true, impact: "Médio impacto", startupTimeMs: 650 },
      ]) as never;
    }
    return Promise.resolve([]) as never;
  });

  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Inicialização e segurança/ }));

  await screen.findByText("Slow");
  // Ordem recomendada é o padrão: nenhuma coluna do cabeçalho fica ativa.
  for (const name of ["Ordenar por programa", "Ordenar por impacto", "Ordenar por estado"]) {
    expect(screen.getByRole("button", { name })).toHaveAttribute("aria-pressed", "false");
  }
  const names = () => screen.getAllByText(/^(Quick|Slow|Off)$/).map(element => element.textContent);
  expect(names()).toEqual(["Slow", "Quick", "Off"]);

  // Coluna Programa ordena A-Z; clicar de novo volta à ordem recomendada.
  fireEvent.click(screen.getByRole("button", { name: "Ordenar por programa" }));
  expect(names()).toEqual(["Off", "Quick", "Slow"]);
  fireEvent.click(screen.getByRole("button", { name: "Ordenar por programa" }));
  expect(names()).toEqual(["Slow", "Quick", "Off"]);
});

it("mantém comando e metodologia fora da dobra da Inicialização (P2-4)", async () => {
  const command = "C:\\Program Files\\7-Zip\\7zFM.exe";
  vi.mocked(invoke).mockImplementation((cmd: string) => {
    if (cmd === "list_startup_items") {
      return Promise.resolve([
        { name: "7-Zip", command, origin: "Startup (Usuário)", enabled: true, canChange: true, impact: "Baixo impacto", startupTimeMs: 120 },
      ]) as never;
    }
    return Promise.resolve([]) as never;
  });

  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: /Inicialização e segurança/ }));
  const origin = await screen.findByText("Startup (Usuário)");

  // A linha visível mostra só a origem; o comando fica no title e no texto para leitor de tela.
  expect(origin.textContent).toBe("Startup (Usuário)");
  const identity = origin.closest(".dt-identity");
  expect(identity?.getAttribute("title")).toBe(command);
  expect(origin.parentElement?.querySelector(".sr-only")?.textContent).toBe(command);

  // Metodologia sai da dobra e vira ajuda com nome acessível.
  expect(document.querySelector(".dt-note")).toBeNull();
  const info = screen.getByRole("img", { name: /StartupApproved|Autostart/ });
  expect(info.getAttribute("title")).toBe(info.getAttribute("aria-label"));

  // Sem item de alto impacto, o aviso não ocupa espaço.
  const section = document.querySelector(".st-hub") as HTMLElement;
  expect(within(section).queryByRole("note")).toBeNull();
});

it("shows the structured diagnostic of a failed event and the log folder", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_debug_mode") return Promise.resolve(true) as never;
    if (command === "get_debug_log") {
      return Promise.resolve([
        {
          sequence: 7,
          timestampUnixMs: 1725000000,
          operation: "system_overview",
          category: "telemetry",
          source: "rust-backend",
          durationMs: 5800,
          outcome: "error",
          severity: "error",
          message: "Falha na coleta · Não foi possível interpretar o resumo do Windows · 3ª seguida",
          stage: "parse",
          detail: "control character (\\u0000-\\u001F) found while parsing a string at line 1 column 5284",
          context: '"displayName":"Battle\\u{0007}net"',
        },
      ]) as never;
    }
    if (command === "get_debug_audit_info") {
      return Promise.resolve({
        enabled: true,
        sessionStartedUnixMs: 1725000000,
        entryCount: 1,
        retentionLimit: 500,
        applicationVersion: "1.6.0",
        platform: "windows",
        persistence: "Memória desta execução + arquivo local diário, mantido por 7 dias",
        dataResidency: "Processado e mantido localmente",
        logDirectory: "%USERPROFILE%\\AppData\\Local\\Pulse\\logs",
      }) as never;
    }
    return Promise.resolve([]) as never;
  });

  render(<App />);

  await waitFor(() => {
    expect(screen.getByRole("button", { name: /Debug/ })).toBeInTheDocument();
  });
  fireEvent.click(screen.getByRole("button", { name: /Debug/ }));

  await waitFor(() => {
    expect(screen.getByText("parse")).toBeInTheDocument();
  });
  expect(screen.getByText(/line 1 column 5284/)).toBeInTheDocument();
  expect(screen.getByText('"displayName":"Battle\\u{0007}net"')).toBeInTheDocument();
  expect(screen.getByText("%USERPROFILE%\\AppData\\Local\\Pulse\\logs")).toBeInTheDocument();
});

it("enables and displays the Debug diagnostic module", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_debug_mode") return Promise.resolve(true) as never;
    if (command === "get_debug_log") {
      return Promise.resolve([
        {
          sequence: 12,
          timestampUnixMs: 1725000000,
          operation: "system_overview",
          category: "telemetry",
          source: "rust-backend",
          durationMs: 45,
          outcome: "ok",
          severity: "info",
          message: "Concluído",
        },
        {
          sequence: 13,
          timestampUnixMs: 1725000010,
          operation: "subscription_usage_claude",
          category: "telemetry",
          source: "rust-backend",
          durationMs: 120,
          outcome: "ok",
          severity: "info",
          message: "Cota confirmada · Claude Code CLI · /usage",
        },
        {
          sequence: 14,
          timestampUnixMs: 1725000020,
          operation: "subscription_usage_claude",
          category: "telemetry",
          source: "rust-backend",
          durationMs: 110,
          outcome: "ok",
          severity: "info",
          message: "Cota confirmada · Claude Code CLI · /usage",
        },
      ]) as never;
    }
    if (command === "get_debug_audit_info") {
      return Promise.resolve({
        enabled: true,
        sessionStartedUnixMs: 1725000000,
        entryCount: 3,
        retentionLimit: 500,
        applicationVersion: "0.1.0",
        platform: "windows",
        persistence: "Somente memória desta execução",
        dataResidency: "Processado e mantido localmente",
      }) as never;
    }
    return Promise.resolve([]) as never;
  });

  render(<App />);

  await waitFor(() => {
    expect(screen.getByRole("button", { name: /Debug/ })).toBeInTheDocument();
  });

  fireEvent.click(screen.getByRole("button", { name: /Debug/ }));
  await waitFor(() => {
    expect(screen.getByText("Coleta da visão geral")).toBeInTheDocument();
  });
  expect(screen.getByText("system_overview")).toBeInTheDocument();
  expect(screen.getByText("Cota do Claude Code")).toBeInTheDocument();
  expect(screen.getByText("2 ocorrências")).toBeInTheDocument();
  expect(screen.getByText("Somente memória desta execução")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "COPIAR JSON" })).toBeEnabled();
  expect(screen.getByLabelText("Buscar na auditoria")).toBeInTheDocument();
});

it("reorganizes navigation menu, hides Debug when disabled, and reveals it at the end on toggle", async () => {
  let debugMode = false;
  vi.mocked(invoke).mockImplementation((command: string, args?: unknown) => {
    if (command === "get_debug_mode") return Promise.resolve(debugMode) as never;
    if (command === "set_debug_mode") {
      debugMode = Boolean((args as { enabled?: boolean })?.enabled);
      return Promise.resolve(debugMode) as never;
    }
    if (command === "get_debug_log") return Promise.resolve([]) as never;
    if (command === "get_debug_audit_info") return Promise.resolve({}) as never;
    return Promise.resolve([]) as never;
  });

  const { container } = render(<App />);

  await waitFor(() => {
    expect(invoke).toHaveBeenCalledWith("get_debug_mode");
  });

  // 1. Inicialmente sem debug: Debug não aparece no menu e ordem é coerente
  const nav = screen.getByRole("navigation", { name: "Navegação principal" });
  const moduleButtons = within(nav).getAllByRole("button");
  const moduleNames = moduleButtons.map(btn => btn.textContent?.trim());
  expect(moduleNames).toEqual([
    "Visão geral",
    "Atividade",
    "Desempenho",
    "Armazenamento",
    "Desinstalar programas",
    "Inicialização e segurança",
    "Serviços e atualizações",
    "Segurança",
    "Rede e segurança",
    "Cotas de IA",
  ]);
  expect(within(nav).queryByRole("button", { name: /Debug/ })).not.toBeInTheDocument();

  // 2. Ativar no cabeçalho revela Debug no final da lista
  const headerToggle = screen.getByLabelText("Modo Debug");
  expect(headerToggle).not.toBeChecked();
  fireEvent.click(headerToggle);

  await waitFor(() => {
    const updatedButtons = within(nav).getAllByRole("button");
    const updatedNames = updatedButtons.map(btn => btn.textContent?.trim());
    expect(updatedNames).toEqual([
      "Visão geral",
      "Atividade",
      "Desempenho",
      "Armazenamento",
      "Desinstalar programas",
      "Inicialização e segurança",
      "Serviços e atualizações",
      "Segurança",
      "Rede e segurança",
      "Cotas de IA",
      "Debug",
    ]);
  });

  // 3. Ao navegar para o módulo Debug
  fireEvent.click(within(nav).getByRole("button", { name: /Debug/ }));
  await waitFor(() => {
    expect(screen.getByText("Registro técnico da execução")).toBeInTheDocument();
  });

  // 4. Ao desativar o Debug no cabeçalho, ele desaparece do menu e redireciona para a Visão Geral
  const headerCheckbox = container.querySelector(".command-bar input[aria-label='Modo Debug']") as HTMLInputElement;
  expect(headerCheckbox.checked).toBe(true);
  fireEvent.click(headerCheckbox);
  await waitFor(() => {
    expect(within(nav).queryByRole("button", { name: /Debug/ })).not.toBeInTheDocument();
    expect(screen.getByText("Estado da máquina.")).toBeInTheDocument();
  });
});

it("renders when current window is tray-flyout and switches to main on action", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("tray-flyout") as never;
    if (command === "get_system_overview") {
      return Promise.resolve({
        cpuPercent: 10,
        memoryUsedGb: 4,
        memoryTotalGb: 16,
        diskUsedGb: 100,
        diskTotalGb: 500,
        startupItemCount: 1,
        topProcesses: [{ name: "explorer.exe", id: 200, memoryMb: 300 }],
      }) as never;
    }
    return Promise.resolve() as never;
  });

  render(<App />);

  await waitFor(() => {
    expect(screen.getByRole("complementary", { name: "Painel rápido do tray" })).toBeInTheDocument();
  });

  fireEvent.click(screen.getByRole("button", { name: "Abrir interface completa" }));
  expect(invoke).toHaveBeenCalledWith("show_main_window");
});

it("abre o painel de CPU quando a Barra Superior pede o modo cpu", async () => {
  const invokeMock = vi.mocked(invoke);
  invokeMock.mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("tray-flyout") as never;
    if (command === "is_current_window_foreground") return Promise.resolve(true) as never;
    if (command === "get_system_overview") {
      return Promise.resolve({
        cpuPercent: 20,
        memoryUsedGb: 6,
        memoryTotalGb: 16,
        diskUsedGb: 100,
        diskTotalGb: 500,
        startupItemCount: 1,
        topProcesses: [],
      }) as never;
    }
    if (command === "get_resource_processes") {
      return Promise.resolve({
        kind: "cpu",
        processes: [
          {
            name: "code.exe",
            id: 101,
            processIds: [101],
            processCount: 1,
            displayName: "Visual Studio Code",
            cpuPercent: 24.5,
            memoryMb: 900,
          },
        ],
        unavailableReason: null,
        measuring: false,
        collectedAtUnixMs: Date.now(),
      }) as never;
    }
    return Promise.resolve() as never;
  });

  render(<App />);

  await waitFor(() => {
    expect(screen.getByRole("complementary", { name: "Painel rápido do tray" })).toBeInTheDocument();
    expect(registeredEventListeners["pulse://flyout-mode"]).toBeDefined();
  });

  act(() => {
    registeredEventListeners["pulse://flyout-mode"]({ payload: "cpu" });
  });

  expect(await screen.findByRole("region", { name: "Aplicativos por CPU" })).toBeInTheDocument();
  expect(await screen.findByText("Visual Studio Code")).toBeInTheDocument();
  expect(invokeMock).toHaveBeenCalledWith("get_resource_processes", { kind: "cpu" });
});

it("renders tray-flyout with dollar balance, audio selectors and top processes", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("tray-flyout") as never;
    if (command === "get_system_overview") {
      return Promise.resolve({
        cpuPercent: 15,
        memoryUsedGb: 8,
        memoryTotalGb: 16,
        diskUsedGb: 120,
        diskTotalGb: 500,
        startupItemCount: 1,
        topProcesses: [
          { name: "code.exe", displayName: "Visual Studio Code", id: 101, memoryMb: 1200, publisher: "Microsoft" },
          { name: "chrome.exe", displayName: "Google Chrome", id: 102, memoryMb: 800, publisher: "Google" },
        ],
      }) as never;
    }
    if (command === "get_audio_devices") {
      return Promise.resolve({
        input: [{ id: "mic-1", name: "Microfone Realtek", isDefault: true }],
        output: [{ id: "speaker-1", name: "Alto-falantes Realtek", isDefault: true }],
        inputDefaultId: "mic-1",
        outputDefaultId: "speaker-1",
        unavailableReason: null,
      }) as never;
    }
    if (command === "get_subscription_usage") {
      return Promise.resolve({
        scanStatus: "ready",
        durationMs: 120,
        privacyNote: "Privado",
        sampledAtUnixMs: Date.now(),
        providers: [
          {
            id: "openrouter",
            provider: "OpenRouter",
            subtitle: "Saldo em Dólares",
            status: "available",
            windows: [],
            creditsRemaining: 0.3026,
            source: "openrouter.ai",
          },
        ],
      }) as never;
    }
    return Promise.resolve() as never;
  });

  render(<App />);

  await waitFor(() => {
    expect(screen.getByRole("complementary", { name: "Painel rápido do tray" })).toBeInTheDocument();
  });

  // Confirma que o header exibe o saldo com cifrão ($)
  await waitFor(() => {
    expect(screen.getByLabelText("Saldo OpenRouter disponível em dólares (USD)")).toBeInTheDocument();
    expect(screen.getByLabelText("Saldo OpenRouter disponível em dólares (USD)")).toHaveTextContent("$");
  });

  // Confirma que os processos principais aparecem legíveis
  expect(screen.getByText("Visual Studio Code")).toBeInTheDocument();
  expect(screen.getByText("Google Chrome")).toBeInTheDocument();

  // O flyout exibe cinco linhas e pede o recorte: não paga ícones de
  // processos que a janela nem renderiza.
  expect(invoke).toHaveBeenCalledWith("get_system_overview", { topProcesses: 5, includeIcons: false });

  // Confirma que o card de cota do OpenRouter exibe SALDO e o valor em dólares
  expect(screen.getByText("SALDO")).toBeInTheDocument();
  expect(screen.getAllByText(/\$ 0,30/).length).toBeGreaterThanOrEqual(2);
});

it("renders tray-flyout with two quota progress bars and provider icons for multi-window providers", async () => {
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("tray-flyout") as never;
    if (command === "get_system_overview") {
      return Promise.resolve({
        cpuPercent: 12,
        memoryUsedGb: 6,
        memoryTotalGb: 16,
        diskUsedGb: 100,
        diskTotalGb: 500,
        startupItemCount: 1,
        topProcesses: [],
      }) as never;
    }
    if (command === "get_subscription_usage") {
      return Promise.resolve({
        scanStatus: "ready",
        durationMs: 80,
        privacyNote: "Privado",
        sampledAtUnixMs: Date.now(),
        providers: [
          {
            id: "claude",
            provider: "Claude",
            plan: "Pro",
            status: "available",
            windows: [
              { id: "session", label: "Sessão atual (5h)", remainingPercent: 80, usedPercent: 20 },
              { id: "weekly", label: "Cota semanal (7d)", remainingPercent: 95, usedPercent: 5 },
            ],
            creditsRemaining: null,
            source: "claude.ai",
          },
        ],
      }) as never;
    }
    return Promise.resolve() as never;
  });

  render(<App />);

  await waitFor(() => {
    expect(screen.getByRole("complementary", { name: "Painel rápido do tray" })).toBeInTheDocument();
  });

  // Provedor Claude com ícone e plano PRO em linha
  await waitFor(() => {
    expect(screen.getByText("Claude")).toBeInTheDocument();
    expect(screen.getByText("PRO")).toBeInTheDocument();
  });

  // Confirma presença do SVG do ícone oficial do Claude
  const claudeIcon = document.querySelector(".provider-icon-claude");
  expect(claudeIcon).not.toBeNull();

  // Confirma que as 2 barras aparecem com os rótulos compactos 5h e 7d
  expect(screen.getByText("5h")).toBeInTheDocument();
  expect(screen.getByText("7d")).toBeInTheDocument();
  expect(screen.getByText("80%")).toBeInTheDocument();
  expect(screen.getByText("95%")).toBeInTheDocument();
});

it("keeps antigravity five-hour and weekly windows labeled by duration in the tray", async () => {
  localStorage.clear();
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("tray-flyout") as never;
    if (command === "get_system_overview") {
      return Promise.resolve({
        cpuPercent: 12,
        memoryUsedGb: 6,
        memoryTotalGb: 16,
        diskUsedGb: 100,
        diskTotalGb: 500,
        startupItemCount: 1,
        topProcesses: [],
      }) as never;
    }
    if (command === "get_subscription_usage") {
      return Promise.resolve({
        scanStatus: "ready",
        durationMs: 80,
        privacyNote: "Privado",
        sampledAtUnixMs: Date.now(),
        providers: [
          {
            id: "antigravity",
            provider: "Antigravity",
            plan: null,
            status: "available",
            windows: [
              { id: "agy-0", label: "Gemini Models · Semanal", remainingPercent: 85, usedPercent: 15, windowMinutes: 10080 },
              { id: "agy-1", label: "Gemini Models · 5 horas", remainingPercent: 100, usedPercent: 0, windowMinutes: 300 },
              { id: "agy-2", label: "Claude and GPT models · Semanal", remainingPercent: 66, usedPercent: 34, windowMinutes: 10080 },
              { id: "agy-3", label: "Claude and GPT models · 5 horas", remainingPercent: 100, usedPercent: 0, windowMinutes: 300 },
            ],
            creditsRemaining: null,
            source: "Antigravity CLI · /usage",
          },
        ],
      }) as never;
    }
    return Promise.resolve() as never;
  });

  render(<App />);

  await waitFor(() => {
    expect(screen.getByRole("complementary", { name: "Painel rápido do tray" })).toBeInTheDocument();
  });

  await waitFor(() => {
    const labels = [...document.querySelectorAll(".flyout-quota-window-label")].map(node => node.textContent);
    expect(labels).toEqual(["5h", "7d"]);
    expect(screen.getByTitle("Gemini Models · 5 horas")).toBeInTheDocument();
    expect(screen.getByTitle("Claude and GPT models · Semanal")).toBeInTheDocument();
  });
  expect(screen.getByText("100%")).toBeInTheDocument();
  expect(screen.getByText("66%")).toBeInTheDocument();
  expect(screen.queryByText("Gemi")).not.toBeInTheDocument();
});

it("opens the main window on the quotas tab when a tray quota card is clicked", async () => {
  localStorage.clear();
  const reset = Math.floor(Date.now() / 1000) + 2 * 3600 + 30 * 60;
  vi.mocked(invoke).mockImplementation((command: string) => {
    if (command === "get_current_window_label") return Promise.resolve("tray-flyout") as never;
    if (command === "get_subscription_usage") {
      return Promise.resolve({
        scanStatus: "ready",
        durationMs: 80,
        privacyNote: "Privado",
        sampledAtUnixMs: Date.now(),
        providers: [
          {
            id: "codex",
            provider: "Codex",
            status: "available",
            windows: [{ id: "session", label: "Sessão", remainingPercent: 46, usedPercent: 54, windowMinutes: 300, resetsAtUnixSeconds: reset }],
            source: "wham",
          },
        ],
      }) as never;
    }
    return Promise.resolve() as never;
  });

  render(<App />);

  const card = await screen.findByRole("button", { name: /Abrir Cotas de IA: Codex — 5h renova em 2h30/ });
  expect(card.querySelector(".flyout-quota-countdown")).toHaveTextContent("↻ 2h30");
  fireEvent.click(card);
  expect(invoke).toHaveBeenCalledWith("show_main_module", { module: "Cotas de IA" });
});

it("renders every primary module with valid native payloads", async () => {
  render(<App />);
  for (const [buttonName, heading] of [
    [/Atividade/, "Grupos monitorados"],
    [/Desempenho/, "GPU"],
    [/Armazenamento/, "ANÁLISE DE DISCO (TREE SIZE)"],
    [/Inicialização e segurança/, "Desativados"],
  ] as const) {
    fireEvent.click(screen.getByRole("button", { name: buttonName }));
    await waitFor(() => expect(screen.getByText(heading)).toBeInTheDocument());
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  }
});

it("CrashBoundary catches runtime errors and allows recovering to Visão geral", () => {
  const onRecover = vi.fn();
  const ThrowingComponent = () => {
    throw new Error("Erro de renderização forçado");
  };

  render(
    <CrashBoundary onRecover={onRecover}>
      <ThrowingComponent />
    </CrashBoundary>,
  );

  expect(screen.getByRole("alert")).toBeInTheDocument();
  expect(screen.getByText("Erro de renderização forçado")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "VOLTAR À VISÃO GERAL" })).toBeInTheDocument();

  fireEvent.click(screen.getByRole("button", { name: "VOLTAR À VISÃO GERAL" }));
  expect(onRecover).toHaveBeenCalled();
});

describe("DiskAnalyzer (Tree Size View)", () => {
  it("extracts top heavy files and file extensions correctly", () => {
    expect(getFileExtension("C:\\Games\\Cyberpunk.iso")).toBe("ISO");
    expect(getFileExtension("data.tar.gz")).toBe("GZ");
    expect(getFileExtension("noextension")).toBe("");

    const mockRoot = {
      id: "root",
      name: "root",
      path: "C:\\",
      sizeBytes: 1000,
      fileCount: 3,
      dirCount: 1,
      isDir: true,
      children: [
        {
          id: "f1",
          name: "small.txt",
          path: "C:\\small.txt",
          sizeBytes: 100,
          fileCount: 1,
          dirCount: 0,
          isDir: false,
          children: [],
        },
        {
          id: "dir1",
          name: "dir1",
          path: "C:\\dir1",
          sizeBytes: 900,
          fileCount: 2,
          dirCount: 1,
          isDir: true,
          children: [
            {
              id: "f2",
              name: "heavy.bin",
              path: "C:\\dir1\\heavy.bin",
              sizeBytes: 800,
              fileCount: 1,
              dirCount: 0,
              isDir: false,
              children: [],
            },
          ],
        },
      ],
    };

    const topFiles = extractTopFiles(mockRoot, 10);
    expect(topFiles.length).toBe(2);
    expect(topFiles[0].name).toBe("heavy.bin");
    expect(topFiles[0].sizeBytes).toBe(800);
    expect(topFiles[1].name).toBe("small.txt");
  });

  it("runs disk scan and allows navigating through tree window with folder/file discrimination", async () => {
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: /Armazenamento/ }));

    // Verifica presença das duas sub-abas unificadas do módulo Armazenamento
    expect(screen.getByText("FLUXO E LIMPEZA")).toBeInTheDocument();
    expect(screen.getByText("ANÁLISE DE DISCO (TREE SIZE)")).toBeInTheDocument();
    expect(screen.queryByText("ARQUIVOS RECENTES")).not.toBeInTheDocument();
    expect(screen.queryByText("LIMPEZA DE DISCO")).not.toBeInTheDocument();

    // Abre a aba de Análise de Disco (Tree Size)
    fireEvent.click(screen.getByRole("button", { name: /ANÁLISE DE DISCO \(TREE SIZE\)/ }));

    expect(screen.queryByText("PASTAS DO ESCOPO:")).not.toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Caminho personalizado para varredura" })).not.toBeInTheDocument();
    expect(await screen.findAllByRole("combobox", { name: "Selecionar unidade de disco" })).toHaveLength(1);

    // Botão de escanear disco
    const scanBtn = screen.getByRole("button", { name: /ESCANEAR DISCO/ });
    expect(scanBtn).toBeInTheDocument();

    fireEvent.click(scanBtn);
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith("start_disk_scan", expect.objectContaining({ path: "C:\\" }));
    });

    // Aguarda os dados do mock serem renderizados na Tree Window
    await waitFor(() => {
      expect(screen.getByText("Program Files")).toBeInTheDocument();
      expect(screen.getByText("pagefile.sys")).toBeInTheDocument();
    });

    // Distinção explícita entre pasta e arquivo
    const folderBadges = screen.getAllByText("PASTA");
    const fileBadges = screen.getAllByText("ARQUIVO");
    expect(folderBadges.length).toBeGreaterThan(0);
    expect(fileBadges.length).toBeGreaterThan(0);

    // Filtro para Apenas Pastas
    const onlyFoldersBtn = screen.getByRole("button", { name: /APENAS PASTAS/ });
    fireEvent.click(onlyFoldersBtn);
    expect(screen.getByText("Program Files")).toBeInTheDocument();
    expect(screen.queryByText("pagefile.sys")).not.toBeInTheDocument();

    // Filtro para Maiores Arquivos (Top Heavy Files)
    const onlyFilesBtn = screen.getByRole("button", { name: /MAIORES ARQUIVOS/ });
    fireEvent.click(onlyFilesBtn);
    await waitFor(() => {
      expect(screen.getByText("pagefile.sys")).toBeInTheDocument();
      expect(screen.queryByText("Program Files")).not.toBeInTheDocument();
    });

    // Garante que o ícone na tabela de maiores arquivos tem wrapper .tree-icon e dimensões explícitas
    const topFileRow = screen.getByText("pagefile.sys").closest(".tree-row");
    const topFileIcon = topFileRow?.querySelector(".tree-icon svg.file-symbol");
    expect(topFileIcon).toBeInTheDocument();
    expect(topFileIcon).toHaveAttribute("width", "16");
    expect(topFileIcon).toHaveAttribute("height", "16");

    // Retorna para todos os itens
    fireEvent.click(screen.getByRole("button", { name: "TODOS OS ITENS" }));
    expect(screen.getByText("Program Files")).toBeInTheDocument();

    // Navegação: focar em uma pasta na árvore
    const focusButtons = screen.getAllByRole("button", { name: "Focar" });
    fireEvent.click(focusButtons[0]);

    // Verifica se o breadcrumb de localização foi atualizado e exibe botão de subir nível
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "⬅ SUBIR NÍVEL" })).toBeInTheDocument();
    });

    // Volta à raiz
    fireEvent.click(screen.getByRole("button", { name: "VOLTAR À RAIZ" }));
    expect(screen.queryByRole("button", { name: "⬅ SUBIR NÍVEL" })).not.toBeInTheDocument();

    // Ações: Explorar item no Windows Explorer
    const exploreButtons = screen.getAllByRole("button", { name: "Explorar" });
    fireEvent.click(exploreButtons[0]);
    expect(invoke).toHaveBeenCalledWith("open_disk_item", expect.objectContaining({ reveal: true }));
  });
});
});
