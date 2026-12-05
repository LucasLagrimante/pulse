import { act, fireEvent, render, screen } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { moduleCopyFor } from "./appShared";
import { PulseLoading } from "./Identity";
import { PrivilegeIndicator, resetPrivilegeCache } from "./PrivilegeIndicator";
import { ShellClockPopup } from "./ShellClockPopup";
import {
  guessOsFromUserAgent,
  loadPlatformInfo,
  parsePlatformInfo,
  platformCopy,
  setPlatformForTests,
  usePlatform,
} from "./platform";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

function PlatformProbe() {
  const info = usePlatform();
  return <p data-testid="probe">{`${info.os}|${info.osName}|${info.desktop ?? "-"}|${info.sessionType ?? "-"}`}</p>;
}

describe("platform", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    resetPrivilegeCache();
  });

  afterEach(() => {
    setPlatformForTests(null);
  });

  it("valida a resposta do backend e descarta formatos desconhecidos", () => {
    expect(parsePlatformInfo({ os: "linux", osName: "Linux Mint 22.3", desktop: "KDE", sessionType: "x11" })).toMatchObject({
      os: "linux",
      osName: "Linux Mint 22.3",
      desktop: "KDE",
      sessionType: "x11",
      packageFormat: null,
    });
    expect(parsePlatformInfo({ os: "linux", osName: "" })?.osName).toBe("Linux");
    expect(parsePlatformInfo({ os: "haiku" })).toBeNull();
    expect(parsePlatformInfo(null)).toBeNull();
    expect(parsePlatformInfo({ elevated: true })).toBeNull();
  });

  it("palpita o SO pelo user agent e assume Windows sem pista clara", () => {
    expect(guessOsFromUserAgent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15")).toBe("linux");
    expect(guessOsFromUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)")).toBe("macos");
    expect(guessOsFromUserAgent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Edg/120")).toBe("windows");
    expect(guessOsFromUserAgent("Mozilla/5.0 (linux) AppleWebKit/537.36 jsdom/26.1.0")).toBe("windows");
    expect(guessOsFromUserAgent("")).toBe("windows");
  });

  it("mantém os textos históricos do Windows", () => {
    const pc = platformCopy("windows");
    expect(pc.brandSubtitle).toBe("Windows observability");
    expect(pc.startWithOs).toBe("INICIAR COM WINDOWS");
    expect(pc.systemDisk).toBe("Disco C:");
    expect(pc.startupDetected).toBe("Itens detectados no Windows");
    expect(pc.standardPermission).toBe("PADRÃO");
    expect(pc.canRelaunchElevated).toBe(true);
    expect(pc.activityGpuSortHint).toBe("GPU agregada do grupo, somando as engines reportadas pelo Windows.");
    expect(pc.uninstallSortHint).toBe("Ordem alfabética do nome exibido pelo Windows.");
    expect(pc.cleanupSystemGroupHint).toBe("Recriados pelo Windows e pelos aplicativos");
    expect(pc.networkPathUnavailable).toContain("processo protegido pelo Windows");
    expect(pc.networkDisclaimer).toContain("Microsoft Defender");
  });

  it("não cita o Windows nos textos de Linux e macOS", () => {
    for (const os of ["linux", "macos"] as const) {
      const pc = platformCopy(os);
      for (const [key, value] of Object.entries(pc)) {
        if (typeof value === "string") expect(value, `${os}.${key}`).not.toMatch(/Windows|winget|UAC|C:|Defender|PPL/);
      }
      expect(pc.canRelaunchElevated).toBe(false);
    }
  });

  it("mantém os mesmos textos nos três SO e sem chave vazia", () => {
    const win = platformCopy("windows");
    const linux = platformCopy("linux");
    const mac = platformCopy("macos");
    for (const [key, value] of Object.entries(win)) {
      expect(linux, `linux.${key}`).toHaveProperty(key);
      expect(mac, `macos.${key}`).toHaveProperty(key);
      if (typeof value === "string" && value !== "") {
        expect(typeof (linux as unknown as Record<string, unknown>)[key], `linux.${key}`).toBe("string");
        expect(String((linux as unknown as Record<string, unknown>)[key]).trim(), `linux.${key}`).not.toBe("");
        expect(String((mac as unknown as Record<string, unknown>)[key]).trim(), `macos.${key}`).not.toBe("");
      }
    }
    expect(win.fileManagerTitle).toBe("Explorador de Arquivos");
    expect(win.filesTitle).toBe("Explorador de arquivos local");
    expect(win.activityNetworkHint).toContain("sem elevação");
    expect(win.canOpenSystemDateTime).toBe(true);
    expect(linux.canOpenSystemDateTime).toBe(false);
    expect(mac.canOpenSystemDateTime).toBe(false);
    expect(linux.fileManagerTitle).toBe("Gerenciador de arquivos");
  });

  it("carrega a plataforma do backend uma vez e atualiza quem usa o hook", async () => {
    vi.mocked(invoke).mockImplementation((command: string) =>
      command === "get_platform_info"
        ? Promise.resolve({ os: "linux", osName: "Linux Mint 22.3", desktop: "KDE", sessionType: "x11" })
        : Promise.resolve(undefined),
    );
    setPlatformForTests(null);
    await act(async () => {
      render(<PlatformProbe />);
      await loadPlatformInfo();
    });
    expect(screen.getByTestId("probe").textContent).toBe("linux|Linux Mint 22.3|KDE|x11");
    await act(() => loadPlatformInfo());
    expect(vi.mocked(invoke).mock.calls.filter(call => call[0] === "get_platform_info")).toHaveLength(1);
  });

  it("usa a legenda de Linux na tela de carregamento", () => {
    setPlatformForTests("linux");
    render(<PulseLoading />);
    expect(screen.getByText("SEU LINUX, EM PERSPECTIVA.")).toBeTruthy();
  });

  it("no Linux o relógio esconde o painel de data e hora do Windows", () => {
    setPlatformForTests("linux");
    const linux = render(<ShellClockPopup />);
    expect(screen.queryByRole("button", { name: /data e hora/i })).toBeNull();
    linux.unmount();

    setPlatformForTests("windows");
    const win = render(<ShellClockPopup />);
    expect(screen.getByRole("button", { name: /data e hora do Windows/i })).toBeTruthy();
    win.unmount();
  });

  it("troca as introduções de módulo pela plataforma", () => {
    const linux = platformCopy("linux");
    const win = platformCopy("windows");
    expect(moduleCopyFor("Arquivos", linux).title).toBe("Gerenciador de arquivos local");
    expect(moduleCopyFor("Arquivos", win).title).toBe("Explorador de arquivos local");
    expect(moduleCopyFor("Desinstalar programas", linux).intro).not.toMatch(/Windows|registro e das pastas/);
    expect(moduleCopyFor("Segurança", linux).intro).not.toMatch(/Windows|RDP|WSLg/);
    expect(moduleCopyFor("Segurança", win).intro).toMatch(/RDP/);
    expect(moduleCopyFor("Desinstalar programas", win).intro).toMatch(/registro/);
  });

  it("no Linux não oferece reiniciar como administrador", async () => {
    setPlatformForTests("linux");
    vi.mocked(invoke).mockImplementation((command: string) =>
      command === "get_privilege_status" ? Promise.resolve({ elevated: false, limitations: [] }) : Promise.resolve(undefined),
    );
    render(<PrivilegeIndicator />);

    fireEvent.click(await screen.findByRole("button", { name: /permissão do pulse: usuário/i }));
    expect(screen.getByText("Pulse em modo usuário")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "REINICIAR COMO ADMINISTRADOR" })).toBeNull();
    expect(screen.queryByText(/UAC/)).toBeNull();
  });
});
