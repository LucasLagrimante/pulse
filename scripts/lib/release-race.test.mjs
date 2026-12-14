import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  decideMainPush,
  normalizeSha,
  sameCommit,
  workflowRaceProblems,
} from "./release-race.mjs";

const cwd = () => globalThis.process?.cwd?.() ?? ".";
const workflowPath = join(cwd(), ".github", "workflows", "release.yml");
const workflow = () => readFileSync(workflowPath, "utf8");

const BASE = "4f35029a1b2c3d4e5f60718293a4b5c6d7e8f901";
const OTHER = "5dc846f0a1b2c3d4e5f60718293a4b5c6d7e8f90";

describe("release-race", () => {
  it("normaliza SHA completo e abreviado", () => {
    expect(normalizeSha(` ${BASE.toUpperCase()} `)).toBe(BASE);
    expect(normalizeSha("4f35029")).toBe("4f35029");
    expect(normalizeSha("")).toBe("");
    expect(normalizeSha("main")).toBe("");
    expect(normalizeSha(undefined)).toBe("");
  });

  it("compara SHA completo com abreviado", () => {
    expect(sameCommit(BASE, BASE)).toBe(true);
    expect(sameCommit(BASE, "4f35029")).toBe(true);
    expect(sameCommit("4f35029", BASE)).toBe(true);
    expect(sameCommit(BASE, OTHER)).toBe(false);
    expect(sameCommit(BASE, "4f3502")).toBe(false);
    expect(sameCommit("", BASE)).toBe(false);
  });

  it("main parada no commit compilado: o push acontece", () => {
    expect(decideMainPush({ base: BASE, remote: BASE })).toEqual({
      action: "push",
      reason: "a main não andou desde o commit compilado",
    });
  });

  it("main andou durante o build: encerra sem commit nem tag", () => {
    const decision = decideMainPush({ base: BASE, remote: OTHER });
    expect(decision.action).toBe("skip");
    expect(decision.reason).toContain("merge mais novo publica");
  });

  it("sem SHA confiável não inventa skip: quem decide é o git", () => {
    expect(decideMainPush({}).action).toBe("push");
    expect(decideMainPush({ base: "", remote: OTHER }).action).toBe("push");
    expect(decideMainPush({ base: BASE, remote: "origin/main" }).action).toBe("push");
  });
});

describe("release-race no workflow", () => {
  it("o release.yml real confere a corrida antes do push e da tag", () => {
    expect(workflowRaceProblems(workflow())).toEqual([]);
  });

  it("acusa workflow que empurra a versão sem conferir a corrida", () => {
    const yaml = [
      "jobs:",
      "  build-sign-publish:",
      "    steps:",
      "      - name: Commitar versão e criar a tag (merge na main)",
      '        run: git push origin "HEAD:main"',
      "      - name: tag",
      "        run: git tag -a vX -F notas.md",
      "      - name: Publicar na GitHub Release",
      "        if: github.ref_type == 'tag' || steps.plan.outputs.release == 'true'",
      "  build-linux:",
      "    needs: build-sign-publish",
      "    if: needs.build-sign-publish.outputs.tagged == 'true'",
      "",
    ].join("\n");
    const problems = workflowRaceProblems(yaml);
    expect(problems).toHaveLength(2);
    expect(problems[0]).toContain("scripts/release-race.mjs");
    expect(problems[1]).toContain("não exige a tag");
  });

  it("acusa build-linux que roda sem a tag criada", () => {
    const yaml = [
      "jobs:",
      "  build-sign-publish:",
      "    steps:",
      "      - run: node scripts/release-race.mjs --base a --remote b",
      '      - run: git push origin "HEAD:main"',
      "      - run: git tag -a vX -F notas.md",
      "      - name: Publicar na GitHub Release",
      "        if: steps.version.outputs.tagged == 'true'",
      "  build-linux:",
      "    needs: build-sign-publish",
      "",
    ].join("\n");
    expect(workflowRaceProblems(yaml)).toEqual([
      "build-linux não exige a tag criada (checkout de tag inexistente na corrida)",
    ]);
  });

  it("acusa checagem colocada depois do push e da tag", () => {
    const yaml = [
      "jobs:",
      "  x:",
      "    steps:",
      '      - run: git push origin "HEAD:main"',
      "      - run: git tag -a vX -F notas.md",
      "      - run: node scripts/release-race.mjs --base a --remote b",
      "      - name: Publicar na GitHub Release",
      "        if: steps.version.outputs.tagged == 'true'",
      "  build-linux:",
      "    needs: build-sign-publish",
      "    if: needs.build-sign-publish.outputs.tagged == 'true'",
      "",
    ].join("\n");
    expect(workflowRaceProblems(yaml)).toEqual([
      "a checagem de corrida está depois do push da versão",
      "a checagem de corrida está depois da criação da tag",
    ]);
  });
});
