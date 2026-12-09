import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ALL_NAVIGATION_ITEMS, copy } from "../appShared";
import { ShellHeading, moduleEyebrow } from "./ShellHeading";

const moduleFor = (area: string) => copy[area] ?? copy["Visão geral"];

describe("ShellHeading", () => {
  it("mostra a posição do módulo em vez de repetir o nome na eyebrow", () => {
    render(<ShellHeading activeArea="Desempenho" module={moduleFor("Desempenho")} />);

    expect(screen.getByText("MÓDULO 03")).toBeInTheDocument();
    expect(screen.queryByText(/DESEMPENHO/)).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Recursos em uso" })).toBeInTheDocument();
  });

  it("não repete o nome da tela na dobra em nenhuma aba", () => {
    for (const area of ALL_NAVIGATION_ITEMS) {
      const { unmount } = render(<ShellHeading activeArea={area} module={moduleFor(area)} />);
      const eyebrow = document.querySelector(".overview-heading .eyebrow");
      expect(eyebrow?.textContent?.toLowerCase() ?? "").not.toContain(area.toLowerCase());
      unmount();
    }
  });

  it("mantém INFO e BETA como rótulos próprios das duas telas fora da numeração", () => {
    expect(moduleEyebrow("Informações")).toBe("INFO");
    expect(moduleEyebrow("Recursos Beta")).toBe("BETA");
  });

  it("numera pelo índice da navegação, com dois dígitos", () => {
    const area = ALL_NAVIGATION_ITEMS[0];
    expect(moduleEyebrow(area)).toBe("MÓDULO 01");
    const ultimo = ALL_NAVIGATION_ITEMS[ALL_NAVIGATION_ITEMS.length - 1];
    expect(moduleEyebrow(ultimo)).toBe(`MÓDULO ${String(ALL_NAVIGATION_ITEMS.length).padStart(2, "0")}`);
  });
});
