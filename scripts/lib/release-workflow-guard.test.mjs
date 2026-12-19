import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  actionPinProblems,
  guardProblems,
  jobBlocks,
  jobCondition,
  landingSyncMirrorProblems,
  landingSyncTokenProblems,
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

  it("o landing-sync.yml real falha quando o token falta", () => {
    // Sem `exit 1` o job terminava verde em ~8 s e a landing ficava para trás
    // em silêncio (1.11.3 no ar com a Release em 1.11.5).
    expect(landingSyncTokenProblems(landing())).toEqual([]);
    expect(landing()).toContain("exit 1");
  });

  it("acusa token ausente que só avisa, mesmo com exit 1 em outro passo", () => {
    const avisoOnly = [
      "on:",
      "  workflow_run:",
      '    workflows: ["release"]',
      "    types: [completed]",
      "jobs:",
      "  sync:",
      "    if: github.event.workflow_run.conclusion == 'success'",
      "    env:",
      "      LP_TOKEN: $" + "{{ secrets.LP_SYNC_TOKEN }}",
      "    steps:",
      "      - name: Sem LP_SYNC_TOKEN — encerrando com aviso",
      "        if: env.LP_TOKEN == ''",
      "        run: |",
      '          echo "::warning::A landing não foi sincronizada."',
      "      - name: Instalar dependências",
      "        if: env.LP_TOKEN != ''",
      "        run: |",
      "          npm ci",
      // `exit 1` existe no arquivo, mas no passo errado: presença não satisfaz.
      "          exit 1",
    ].join("\n");
    expect(landingSyncTokenProblems(avisoOnly)).toEqual([
      'sync/sem-token: token ausente sem "exit 1" (run verde sem sincronizar a landing)',
    ]);
  });

  it("o landing-sync.yml real aponta o espelho para o checkout do CI", () => {
    // Sem isso o script escreve em `../pulse-lp` (pai do workspace), o checkout
    // real fica sem diff e o commit anuncia "Landing já estava sincronizada"
    // (1.11.4 → 1.11.9 verdes com o site em 1.11.3).
    expect(landingSyncMirrorProblems(landing())).toEqual([]);
    expect(landing()).toContain("PULSE_LP_DIR");
  });

  it("acusa passo de sincronização sem PULSE_LP_DIR", () => {
    const semEspelho = [
      "jobs:",
      "  sync:",
      "    if: github.event.workflow_run.conclusion == 'success'",
      "    steps:",
      "      - name: Sincronizar landing a partir da Release",
      "        if: env.LP_TOKEN != ''",
      "        run: npm run lp:sync:release",
    ].join("\n");
    expect(landingSyncMirrorProblems(semEspelho)).toEqual([
      "sync/sync: passo de sincronização sem PULSE_LP_DIR (espelho escreve fora do checkout do CI)",
    ]);
    // Controle positivo: o mesmo passo com a env passa.
    expect(
      landingSyncMirrorProblems(
        semEspelho.replace(
          "        run: npm run lp:sync:release",
          "        env:\n          PULSE_LP_DIR: $" +
            "{{ github.workspace }}/pulse-lp\n        run: npm run lp:sync:release"
        )
      )
    ).toEqual([]);
    // Workflow sem sincronização de landing não tem o que exigir.
    expect(
      landingSyncMirrorProblems(
        ["jobs:", "  build:", "    steps:", "      - name: Build", "        run: npm run build"].join(
          "\n"
        )
      )
    ).toEqual([]);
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

describe("trava da corrida na main (#81)", () => {
  // Recorte do release.yml real: decisão de corrida, passo da tag, publicação e
  // um job que depende do que publica. As opções removem uma trava por vez.
  const raceWorkflow = ({
    raceGate = true,
    taggedPublish = true,
    consumerClause = true,
  } = {}) =>
    [
      "on:",
      "  workflow_run:",
      "    workflows: [ci]",
      "jobs:",
      "  publicar:",
      "    needs: decidir",
      "    outputs:",
      "      release_tag: ${{ steps.version.outputs.tagged == 'true' && steps.meta.outputs.tag || '' }}",
      "      tagged: ${{ steps.version.outputs.tagged }}",
      "    steps:",
      "      - name: Conferir corrida na main antes de publicar",
      "        id: race",
      "        run: |",
      '          "moved=true" >> $GITHUB_OUTPUT',
      "      - name: Commitar versão e criar a tag",
      "        id: version",
      raceGate
        ? "        if: steps.plan.outputs.release == 'true' && steps.race.outputs.moved != 'true'"
        : "        if: steps.plan.outputs.release == 'true'",
      "        run: |",
      "          git tag -a --cleanup=verbatim $env:TAG -F $env:NOTES",
      "      - name: Publicar na GitHub Release",
      "        id: publish",
      taggedPublish
        ? "        if: github.ref_type == 'tag' || steps.version.outputs.tagged == 'true'"
        : "        if: github.ref_type == 'tag'",
      "        run: |",
      "          gh release create $tag",
      "  build-linux:",
      "    needs: publicar",
      "    if: >-",
      "      needs.publicar.result == 'success' &&",
      consumerClause
        ? "      needs.publicar.outputs.tagged == 'true'"
        : "      github.event_name == 'workflow_dispatch'",
      "    runs-on: ubuntu-22.04",
      "    steps:",
      "      - uses: actions/checkout@v4",
      "",
    ].join("\n");

  it("workflow com decisão de corrida e as três travas passa", () => {
    expect(guardProblems(raceWorkflow())).toEqual([]);
  });

  it("acusa o passo da tag sem a decisão, mesmo citada em outro ponto", () => {
    expect(guardProblems(raceWorkflow({ raceGate: false }))).toEqual([
      'publicar/version: falta "steps.race.outputs.moved" (corrida cancelada ainda taguearia)',
    ]);
  });

  it("acusa publicar sem a condição de tag criada", () => {
    expect(guardProblems(raceWorkflow({ taggedPublish: false }))).toEqual([
      'publicar/publish: falta "outputs.tagged == \'true\'"',
    ]);
  });

  it("menção em outputs: não satisfaz o if do job que depende", () => {
    expect(guardProblems(raceWorkflow({ consumerClause: false }))).toEqual([
      'build-linux: falta "needs.publicar.outputs.tagged == \'true\'" (corrida cancelada não gera tag)',
    ]);
  });

  it("workflow sem decisão de corrida (anterior à #81) não é acusado", () => {
    const semTrava = raceWorkflow().replace(
      / {6}- name: Conferir corrida[\s\S]*?"moved=true" >> \$GITHUB_OUTPUT\n/,
      ""
    );
    expect(semTrava).not.toContain("id: race");
    expect(guardProblems(semTrava)).toEqual([]);
  });

  it("job desligado com if: false não é cobrado", () => {
    const yaml = raceWorkflow({ consumerClause: false }).replace(
      /  build-linux:\n {4}needs: publicar\n {4}if: >-\n(?: {6}.*\n)+/,
      "  build-linux:\n    if: false\n    needs: publicar\n"
    );
    expect(guardProblems(yaml)).toEqual([]);
  });
});

describe("pinagem das actions por SHA (issue #113)", () => {
  const SHA = "11d5960a326750d5838078e36cf38b85af677262";

  it("aceita action pinada por SHA com a versão só no comentário", () => {
    const yaml = [
      "jobs:",
      "  build:",
      "    steps:",
      `      - uses: actions/checkout@${SHA} # v4.4.0`,
      "      - uses: ./.github/actions/local",
      "      - uses: docker://alpine:3.20",
      "",
    ].join("\n");
    expect(actionPinProblems(yaml)).toEqual([]);
  });

  it("acusa tag móvel e uses sem ref", () => {
    const yaml = [
      "jobs:",
      "  build:",
      "    steps:",
      "      - uses: actions/checkout@v4",
      "      - uses: Swatinem/rust-cache@v2 # v2.9.3",
      "      - uses: actions/setup-node",
      "",
    ].join("\n");
    expect(actionPinProblems(yaml)).toEqual([
      "actions/checkout@v4: não está pinada por SHA de 40 hex",
      "Swatinem/rust-cache@v2: não está pinada por SHA de 40 hex",
      "actions/setup-node: uses sem ref (use @<sha> de 40 hex)",
    ]);
  });

  it("todo workflow real pina as actions por SHA de 40 hex", () => {
    const dir = join(cwd(), ".github", "workflows");
    const files = readdirSync(dir).filter(
      name => name.endsWith(".yml") || name.endsWith(".yaml")
    );
    expect(files.length).toBeGreaterThanOrEqual(3);
    for (const name of files) {
      expect(actionPinProblems(readFileSync(join(dir, name), "utf8"))).toEqual([]);
    }
  });

  it("o controle negativo pega o release.yml sem pinagem", () => {
    const dir = join(cwd(), ".github", "workflows");
    const text = readFileSync(join(dir, "release.yml"), "utf8");
    const unpinned = text.replace(/@[0-9a-f]{40}/g, "@v4");
    expect(actionPinProblems(unpinned).length).toBeGreaterThan(0);
  });
});
