import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import {
  resolveSiblingLpDir,
  siblingLpMirrorProblem,
} from "./landing-sync-path.mjs";

// Expected via resolve(): no runner Windows o caminho ganha drive e
// separador \, então o literal POSIX não casa com a saída da lib.
describe("landing-sync-path", () => {
  it("sem override usa o irmão do repositório do app", () => {
    expect(resolveSiblingLpDir("/home/dev/projects/pulse", {})).toBe(
      resolve("/home/dev/projects/pulse-lp")
    );
  });

  it("PULSE_LP_DIR absoluto vence a conta do irmão", () => {
    // No runner o checkout fica DENTRO do workspace, não ao lado.
    expect(
      resolveSiblingLpDir("/home/runner/work/pulse/pulse", {
        PULSE_LP_DIR: "/home/runner/work/pulse/pulse/pulse-lp",
      })
    ).toBe(resolve("/home/runner/work/pulse/pulse/pulse-lp"));
  });

  it("PULSE_LP_DIR relativo resolve a partir da raiz do repo", () => {
    expect(
      resolveSiblingLpDir("/home/runner/work/pulse/pulse", {
        PULSE_LP_DIR: "pulse-lp",
      })
    ).toBe(resolve("/home/runner/work/pulse/pulse/pulse-lp"));
  });

  it("valor em branco cai no default em vez de virar a raiz do repo", () => {
    expect(resolveSiblingLpDir("/home/dev/projects/pulse", { PULSE_LP_DIR: "  " }))
      .toBe(resolve("/home/dev/projects/pulse-lp"));
  });

  it("espelho presente não é problema, com ou sem CI", () => {
    expect(
      siblingLpMirrorProblem({ dir: "/x/pulse-lp", exists: true, ci: true })
    ).toBeNull();
    expect(
      siblingLpMirrorProblem({ dir: "/x/pulse-lp", exists: true, ci: false })
    ).toBeNull();
  });

  it("espelho ausente no CI acusa — é o verde vazio de 1.11.4 → 1.11.9", () => {
    expect(
      siblingLpMirrorProblem({ dir: "/x/pulse-lp", exists: false, ci: true })
    ).toBe(
      "espelho da landing não existe em /x/pulse-lp; no CI defina PULSE_LP_DIR apontando para o checkout do pulse-lp"
    );
  });

  it("fora do CI o espelho continua opcional (só atualiza landing/)", () => {
    expect(
      siblingLpMirrorProblem({ dir: "/x/pulse-lp", exists: false, ci: false })
    ).toBeNull();
  });
});
