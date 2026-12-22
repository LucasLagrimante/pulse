import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  branchesSummary,
  formatAge,
  pullRequestBadges,
  ShellGithubPanel,
  type GithubItem,
  type GithubSnapshot,
} from "./ShellGithubPanel";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn(() => Promise.resolve()) }));

const item = (patch: Partial<GithubItem> = {}): GithubItem => ({
  number: 7,
  title: "Corrige o login",
  url: "https://github.com/ana/app/pull/7",
  repository: "ana/app",
  author: "bia",
  updatedAt: null,
  isDraft: false,
  conflicting: false,
  review: null,
  checks: null,
  ...patch,
});

const none = { total: 0, items: [] };

const ready = (activity: Partial<NonNullable<GithubSnapshot["activity"]>> = {}, patch: Partial<GithubSnapshot> = {}) => ({
  status: "ready",
  activity: {
    login: "ana",
    myPrs: none,
    reviewRequests: none,
    ownedPrs: none,
    issues: none,
    branches: [],
    notifications: 0,
    notificationsCapped: false,
    ...activity,
  },
  sampledAtUnixMs: Date.now(),
  reason: null,
  ...patch,
});

const mockSnapshot = (snapshot: unknown) =>
  vi.mocked(invoke).mockImplementation(
    (command: string) => Promise.resolve(command === "get_github_activity" ? snapshot : undefined) as never,
  );

afterEach(() => vi.clearAllMocks());

describe("helpers do GitHub", () => {
  it("formata a idade sem inventar data", () => {
    const now = Date.parse("2026-12-21T12:00:00Z");
    expect(formatAge("2026-12-21T11:59:40Z", now)).toBe("agora");
    expect(formatAge("2026-12-21T11:15:00Z", now)).toBe("há 45 min");
    expect(formatAge("2026-12-21T09:00:00Z", now)).toBe("há 3 h");
    expect(formatAge("2026-12-18T12:00:00Z", now)).toBe("há 3 d");
    expect(formatAge("x", now)).toBeNull();
    expect(formatAge(null, now)).toBeNull();
  });

  it("lista o que trava a PR antes do que é informativo", () => {
    const badges = pullRequestBadges(item({ conflicting: true, checks: "failure", isDraft: true, review: "approved" }));
    expect(badges.map(b => b.label)).toEqual(["conflito", "CI falhou", "rascunho", "aprovada"]);
    expect(pullRequestBadges(item())).toEqual([]);
  });

  it("resume o CI e não afirma nada sem repositório com CI", () => {
    const branch = (checks: "success" | "failure" | "pending") => ({ repository: "ana/app", branch: "main", url: "u", checks });
    expect(branchesSummary([])).toBeNull();
    expect(branchesSummary([branch("success")])).toBe("CI em dia em 1 repositório recente");
    expect(branchesSummary([branch("success"), branch("failure")])).toBe("1 branch principal com falha");
    expect(branchesSummary([branch("pending")])).toBe("1 branch principal com CI rodando");
  });
});

describe("ShellGithubPanel", () => {
  it("mostra revisões e abre a PR no navegador", async () => {
    mockSnapshot(ready({ reviewRequests: { total: 1, items: [item({ checks: "failure" })] } }));
    render(<ShellGithubPanel isForeground />);
    fireEvent.click(await screen.findByRole("button", { name: /Corrige o login/ }));
    expect(openUrl).toHaveBeenCalledWith("https://github.com/ana/app/pull/7");
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("shell_topbar_hide_popup"));
    expect(screen.getByText("CI falhou")).toBeInTheDocument();
    expect(screen.getByText("Nenhuma PR sua aberta.")).toBeInTheDocument();
  });

  it("não abre link de fora do GitHub", async () => {
    mockSnapshot(ready({ myPrs: { total: 1, items: [item({ url: "https://github.com.evil.test/x" })] } }));
    render(<ShellGithubPanel isForeground />);
    fireEvent.click(await screen.findByRole("button", { name: /Corrige o login/ }));
    expect(openUrl).not.toHaveBeenCalled();
  });

  it("explica falta de login e do gh, sem contagens", async () => {
    mockSnapshot({ status: "signedOut", activity: null, sampledAtUnixMs: null, reason: "saiu" });
    const { unmount } = render(<ShellGithubPanel isForeground />);
    expect(await screen.findByText("gh auth login")).toBeInTheDocument();
    expect(screen.queryByText("0")).not.toBeInTheDocument();
    unmount();
    mockSnapshot({ status: "ghMissing", activity: null, sampledAtUnixMs: null, reason: "sem gh" });
    render(<ShellGithubPanel isForeground />);
    expect(await screen.findByText(/não foi encontrado/)).toBeInTheDocument();
  });

  it("mantém a leitura antiga avisando da falha e atualiza sob pedido", async () => {
    mockSnapshot(ready({ notifications: null }, { status: "error", reason: "sem rede" }));
    render(<ShellGithubPanel isForeground />);
    expect(await screen.findByText("Leitura desatualizada: sem rede")).toBeInTheDocument();
    expect(screen.getByText(/contagem indisponível/)).toBeInTheDocument();
    const button = screen.getByRole("button", { name: "Atualizar GitHub" });
    await waitFor(() => expect(button).toBeEnabled());
    fireEvent.click(button);
    expect(invoke).toHaveBeenCalledWith("get_github_activity", { mode: "force" });
  });
});
