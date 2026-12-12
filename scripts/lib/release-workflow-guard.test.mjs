import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  guardProblems,
  jobBlocks,
  jobCondition,
  stripYamlComments,
} from "./release-workflow-guard.mjs";

const cwd = () => globalThis.process?.cwd?.() ?? ".";
const workflowPath = join(cwd(), ".github", "workflows", "release.yml");
const workflow = () => readFileSync(workflowPath, "utf8");
const landingPath = join(cwd(), ".github", "workflows", "landing-sync.yml");
const landing = () => readFileSync(landingPath, "utf8");

describe("release-workflow-guard", () => {
  it("o release.yml real está protegido", () => {
    expect(guardProblems(workflow())).toEqual([]);
  });

  it("acusa job que faz checkout de head_sha sem as cláusulas", () => {
    const yaml = [
      "on:",
      "  workflow_run:",
      "    workflows: [ci]",
      "jobs:",
      "  decidir:",
      "    if: github.event_name != 'workflow_run' || github.event.workflow_run.conclusion == 'success'",
      "    steps:",
      "      - uses: actions/checkout@v4",
      "        with:",
      "          ref: ${{ github.event.workflow_run.head_sha || github.ref }}",
      "  build:",
      "    needs: decidir",
      "    steps:",
      "      - uses: actions/checkout@v4",
      "        with:",
      "          ref: ${{ github.event.workflow_run.head_sha || github.ref }}",
      "",
    ].join("\n");
    const problems = guardProblems(yaml);
    expect(problems).toEqual([
      "decidir: falta \"github.event.workflow_run.event == 'push'\"",
      'decidir: falta "github.event.workflow_run.head_repository.full_name == github.repository"',
      "build: falta \"github.event.workflow_run.event == 'push'\"",
      'build: falta "github.event.workflow_run.head_repository.full_name == github.repository"',
    ]);
  });

  it("prosa em comentário não satisfaz a guarda", () => {
    const yaml = [
      "jobs:",
      "  decidir:",
      "    # exige github.event.workflow_run.event == 'push' e head_repository.full_name",
      "    if: github.event_name == 'workflow_run'",
      "    steps:",
      "      - uses: actions/checkout@v4",
      "        with:",
      "          ref: ${{ github.event.workflow_run.head_sha }}",
      "",
    ].join("\n");
    expect(guardProblems(yaml)).toHaveLength(2);
  });

  it("condição dobrada é lida inteira e job sem head_sha é ignorado", () => {
    const yaml = [
      "jobs:",
      "  decidir:",
      "    if: >-",
      "      github.event_name != 'workflow_run' ||",
      "      github.event.workflow_run.event == 'push'",
      "    steps:",
      "      - uses: actions/checkout@v4",
      "        with:",
      "          ref: >-",
      "            ${{ github.event.workflow_run.head_sha }}",
      "  tag-manual:",
      "    if: startsWith(github.ref, 'refs/tags/v')",
      "    steps:",
      "      - uses: actions/checkout@v4",
      "",
    ].join("\n");
    expect(guardProblems(yaml)).toEqual([
      'decidir: falta "github.event.workflow_run.head_repository.full_name == github.repository"',
    ]);
    expect(jobBlocks(yaml).map(b => b.name)).toEqual(["decidir", "tag-manual"]);
  });

  it("lê a condição dobrada do job e ignora comentários", () => {
    const body = [
      "    # comentário",
      "    if: >-",
      "      needs.decidir.outputs.release == 'true' &&",
      "      (github.event_name != 'workflow_run' ||",
      "      github.event.workflow_run.head_repository.full_name == github.repository)",
      "    runs-on: windows-latest",
    ].join("\n");
    expect(jobCondition(body)).toBe(
      "needs.decidir.outputs.release == 'true' && (github.event_name != 'workflow_run' || github.event.workflow_run.head_repository.full_name == github.repository)"
    );
    expect(stripYamlComments("a: 1 # nota\nb: 2")).toBe("a: 1 \nb: 2");
  });

  it("o landing-sync.yml real está protegido", () => {
    expect(guardProblems(landing())).toEqual([]);
  });

  it("acusa job de workflow_run com token de outro repositório sem a cláusula de origem", () => {
    // Controle negativo: o mesmo job com a cláusula passa.
    const semGuarda = [
      "on:",
      "  workflow_run:",
      '    workflows: ["release"]',
      "    types: [completed]",
      "jobs:",
      "  sync:",
      "    if: github.event.workflow_run.conclusion == 'success'",
      "    env:",
      "      LP_TOKEN: ${{ secrets.LP_SYNC_TOKEN }}",
      "    steps:",
      "      - run: npm ci",
      "",
    ].join("\n");
    expect(guardProblems(semGuarda)).toEqual([
      'sync: falta "github.event.workflow_run.head_repository.full_name == github.repository" (roda código ou usa token no workflow_run)',
    ]);

    const comGuarda = [
      "on:",
      "  workflow_run:",
      '    workflows: ["release"]',
      "    types: [completed]",
      "jobs:",
      "  sync:",
      "    if: >-",
      "      github.event.workflow_run.conclusion == 'success' &&",
      "      github.event.workflow_run.head_repository.full_name == github.repository",
      "    env:",
      "      LP_TOKEN: ${{ secrets.LP_SYNC_TOKEN }}",
      "    steps:",
      "      - run: npm ci",
      "",
    ].join("\n");
    expect(guardProblems(comGuarda)).toEqual([]);
  });

  it("acusa checkout de head_branch sem a cláusula de origem", () => {
    const yaml = [
      "on:",
      "  workflow_run:",
      "    workflows: [release]",
      "jobs:",
      "  sync:",
      "    if: github.event.workflow_run.conclusion == 'success'",
      "    steps:",
      "      - uses: actions/checkout@v4",
      "        with:",
      "          ref: ${{ github.event.workflow_run.head_branch }}",
      "",
    ].join("\n");
    expect(guardProblems(yaml)).toEqual([
      'sync: falta "github.event.workflow_run.head_repository.full_name == github.repository" (roda código ou usa token no workflow_run)',
    ]);
  });

  it("workflow fora de workflow_run com token não é acusado", () => {
    const yaml = [
      "on:",
      "  workflow_dispatch:",
      "jobs:",
      "  publicar:",
      "    env:",
      "      TOKEN: ${{ secrets.LP_SYNC_TOKEN }}",
      "    steps:",
      "      - run: npm ci",
      "",
    ].join("\n");
    expect(guardProblems(yaml)).toEqual([]);
  });
});
