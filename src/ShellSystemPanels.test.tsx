import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { connectionKindLabel, parseShellNetworkStatus, ShellBrightnessPanel, ShellNetworkPanel } from "./ShellSystemPanels";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

const status = {
  available: true,
  unavailableReason: null,
  connections: [
    { name: "Conexão cabeada 1", kind: "ethernet", device: "enp4s0", primary: true },
    { name: "Casa", kind: "wifi", device: "wlan0", primary: false },
  ],
  wifiHardware: true,
  wifiEnabled: true,
  networks: [
    { ssid: "Casa", signal: 79, secure: true, active: true, known: true },
    { ssid: "Vizinho", signal: 30, secure: true, active: false, known: false },
  ],
  canOpenSettings: true,
};

describe("parseShellNetworkStatus", () => {
  it("descarta itens malformados sem inventar sinal", () => {
    const parsed = parseShellNetworkStatus({
      available: true,
      connections: [{ name: "" }, { name: "x", kind: "vpn", device: "tun0" }],
      networks: [{ ssid: "A", signal: "forte" }, null, { ssid: "" }],
      wifiEnabled: "sim",
    });
    expect(parsed?.connections).toEqual([{ name: "x", kind: "vpn", device: "tun0", primary: false }]);
    expect(parsed?.networks).toEqual([{ ssid: "A", signal: null, secure: false, active: false, known: false }]);
    expect(parsed?.wifiEnabled).toBeNull();
    expect(parseShellNetworkStatus(null)).toBeNull();
    expect(connectionKindLabel("ethernet")).toBe("Cabo");
  });
});

describe("ShellNetworkPanel", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_network_status") return Promise.resolve(status) as never;
      return Promise.resolve(null) as never;
    });
  });

  it("mostra a conexão principal, troca de Wi-Fi e abre as configurações", async () => {
    render(<ShellNetworkPanel isForeground />);
    expect(await screen.findByText("Conexão cabeada 1")).toBeInTheDocument();
    expect(screen.getByText("principal")).toBeInTheDocument();
    expect(screen.getByText("conectado")).toBeInTheDocument();

    fireEvent.click(screen.getByText("Vizinho"));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("shell_network_connect", { ssid: "Vizinho" }));

    fireEvent.click(screen.getByRole("switch", { name: "Wi-Fi ligado" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("shell_network_set_wifi", { enabled: false }));

    fireEvent.click(screen.getByRole("button", { name: /Configurações de rede/ }));
    expect(invoke).toHaveBeenCalledWith("shell_open_network_settings");
  });

  it("exibe atalhos de Wi-Fi, rede cabeada e opções avançadas do adaptador no Windows", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_network_status") {
        return Promise.resolve({
          ...status,
          canOpenWifiSettings: true,
          canOpenWiredSettings: true,
          canOpenAdapterOptions: true,
        }) as never;
      }
      return Promise.resolve(null) as never;
    });

    render(<ShellNetworkPanel isForeground />);
    expect(await screen.findByRole("button", { name: /^Wi-Fi$/ })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /^Wi-Fi$/ }));
    expect(invoke).toHaveBeenCalledWith("shell_open_network_settings", { section: "wifi" });

    fireEvent.click(screen.getByRole("button", { name: /Rede cabeada/ }));
    expect(invoke).toHaveBeenCalledWith("shell_open_network_settings", { section: "ethernet" });

    fireEvent.click(screen.getByRole("button", { name: /Opções avançadas do adaptador/ }));
    expect(invoke).toHaveBeenCalledWith("shell_open_network_settings", { section: "adapter" });

    fireEvent.click(screen.getByRole("button", { name: /Configurações de rede/ }));
    expect(invoke).toHaveBeenCalledWith("shell_open_network_settings", { section: "status" });
  });

  it("mostra o motivo quando o NetworkManager não existe", async () => {
    vi.mocked(invoke).mockResolvedValue({ available: false, unavailableReason: "NetworkManager (nmcli) não encontrado" } as never);
    render(<ShellNetworkPanel isForeground />);
    expect(await screen.findByText(/nmcli/)).toBeInTheDocument();
  });

  it("mostra o erro da leitura em vez de ficar em 'Lendo conexões…'", async () => {
    vi.mocked(invoke).mockRejectedValue("A leitura das conexões de rede falhou: panic no monitor" as never);
    render(<ShellNetworkPanel isForeground />);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("panic no monitor");
    expect(screen.queryByText("Lendo conexões…")).not.toBeInTheDocument();
  });
});

describe("ShellBrightnessPanel", () => {
  it("lê o brilho real e aplica o novo valor", async () => {
    vi.mocked(invoke).mockImplementation((command: string) => {
      if (command === "get_shell_brightness") return Promise.resolve(30) as never;
      return Promise.resolve(45) as never;
    });
    render(<ShellBrightnessPanel isForeground />);
    const slider = await screen.findByRole("slider", { name: "Brilho da tela" });
    expect(slider).toHaveValue("30");
    fireEvent.change(slider, { target: { value: "45" } });
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("shell_set_brightness", { percent: 45 }));
  });

  it("explica quando não há tela interna ajustável", async () => {
    vi.mocked(invoke).mockResolvedValue(null as never);
    render(<ShellBrightnessPanel isForeground />);
    expect(await screen.findByText(/Nenhuma tela interna/)).toBeInTheDocument();
  });
});
