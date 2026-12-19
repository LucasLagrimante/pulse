// Guarda de segurança do workflow de release (`release.yml`).
//
// `workflow_run` dispara quando o `ci` termina — inclusive o `ci` de um
// `pull_request` — e o filtro `branches` casa pelo NOME da branch, não pela
// origem. Um fork pode chamar a branch de `main` e, se o job do release fizer
// checkout de `workflow_run.head_sha`, executa código de terceiro com
// `contents: write` e secrets ("pwn request"). A defesa é exigir, no próprio
// `if` do job, `event == 'push'` e `head_repository.full_name == github.repository`.
//
// Este módulo lê o YAML como texto (sem dependência nova): qualquer job que cite
// `head_sha` precisa carregar as duas cláusulas na condição. Job de workflow
// disparado por `workflow_run` que roda `npm ci`/`npm install` ou carrega token
// de outro repositório precisa da cláusula de origem — é o caso do
// `landing-sync.yml`, que recebe `LP_SYNC_TOKEN` (`Contents: write` no
// `pulse-lp`) e instalaria dependências do ref do run. É a varredura: o job novo
// nasce protegido ou o teste cai.
//
// A mesma varredura cobre a trava da corrida entre merges (issue #81): quando o
// workflow tem a decisão (`id: race`), ela precisa aparecer no `if` do passo que
// cria a tag — presença em qualquer outro lugar do job não conta.

const GUARD_PUSH = "github.event.workflow_run.event == 'push'";
const GUARD_REPO =
  "github.event.workflow_run.head_repository.full_name == github.repository";

/** Remove comentários (`# …`) para que prosa não satisfaça as cláusulas. */
export function stripYamlComments(text) {
  return text
    .split(/\r?\n/)
    .map(line => {
      const idx = line.indexOf("#");
      if (idx === -1) return line;
      return line.slice(0, idx);
    })
    .join("\n");
}

/**
 * Divide o YAML em blocos de job (`jobs:` → chaves com dois espaços).
 * Devolve `[{ name, body }]`; cada body já sem comentários.
 */
export function jobBlocks(text) {
  const lines = stripYamlComments(text).split(/\r?\n/);
  const blocks = [];
  let current = null;
  let inJobs = false;
  for (const line of lines) {
    if (/^jobs:\s*$/.test(line)) {
      inJobs = true;
      continue;
    }
    if (!inJobs) continue;
    if (/^\S/.test(line)) {
      // voltou ao nível de topo (`permissions:` & cia) — fim de `jobs`
      if (current) blocks.push(current);
      current = null;
      inJobs = false;
      continue;
    }
    const header = line.match(/^ {2}([A-Za-z0-9_-]+):\s*(#.*)?$/);
    if (header) {
      if (current) blocks.push(current);
      current = { name: header[1], lines: [] };
      continue;
    }
    if (current) current.lines.push(line);
  }
  if (current) blocks.push(current);
  return blocks.map(({ name, lines }) => ({ name, body: lines.join("\n") }));
}

/**
 * Extrai o texto do item `if:` na indentação dada (aceita `>` / `>-` / `|`
 * dobrado). Job usa 4 espaços; passo, 8.
 */
function conditionAt(lines, indent) {
  const prefix = " ".repeat(indent);
  const start = lines.findIndex(line => line.startsWith(`${prefix}if:`));
  if (start === -1) return "";
  const first = lines[start].slice(prefix.length + 3).trim();
  if (!/^[>|][-+]?$/.test(first)) return first;
  // O conteúdo do escalar dobrado é indentado além da chave `if:`; a primeira
  // linha não vazia define a base e uma linha menos indentada encerra o bloco.
  const rest = lines.slice(start + 1);
  const base = rest
    .filter(line => line.trim() !== "")
    .map(line => line.match(/^ */)[0].length)
    .find(value => value > indent);
  if (base === undefined) return "";
  const parts = [];
  for (const line of rest) {
    if (line.trim() === "") continue;
    if (line.match(/^ */)[0].length < base) break;
    parts.push(line.trim());
  }
  return parts.join(" ");
}

/** Extrai o texto da condição `if:` do job. */
export function jobCondition(body) {
  return conditionAt(body.split(/\r?\n/), 4);
}

/**
 * Divide o corpo do job em passos (`      - `), cada um com `id` e condição
 * próprios. O `- ` vira 8 espaços para `id:`/`if:` do passo caírem na coluna
 * que `conditionAt` espera.
 */
export function stepBlocks(body) {
  const steps = [];
  let current = null;
  for (const raw of body.split(/\r?\n/)) {
    if (/^ {6}- /.test(raw)) {
      if (current) steps.push(current);
      current = [`        ${raw.slice(8)}`];
      continue;
    }
    if (!current) continue;
    if (/^ {0,5}\S/.test(raw)) {
      steps.push(current);
      current = null;
      continue;
    }
    current.push(raw);
  }
  if (current) steps.push(current);
  return steps.map(lines => {
    const text = lines.join("\n");
    const id = text.match(/^ {8}id:\s*([A-Za-z0-9_-]+)\s*$/m);
    return { id: id ? id[1] : "", condition: conditionAt(lines, 8), text };
  });
}

// A decisão da corrida (issue #81) só vale se ela realmente segurar o passo que
// commita a versão e cria a tag. A varredura de presença deixou passar o
// defeito: removido `steps.race.outputs.moved` do `if` do passo de versão,
// todos os testes continuavam verdes porque a string aparecia em outro lugar do
// job (o mesmo vale para `outputs.tagged == 'true'`, presente na linha de
// `outputs.release_tag`). Aqui a leitura é da CONDIÇÃO do passo certo e do `if`
// do job que depende dele, nunca do corpo inteiro.
const RACE_OUTPUT = "steps.race.outputs.moved";

/** Problemas na trava da corrida; vazio = a decisão gateia a tag de verdade. */
export function raceGateProblems(text) {
  const jobs = jobBlocks(text).map(({ name, body }) => ({
    name,
    body,
    steps: stepBlocks(body),
  }));
  const raceGate = jobs.some(job =>
    job.steps.some(step => step.id === "race" && step.text.includes("moved"))
  );
  // Release anterior à trava: nada a exigir (o workflow passa a ser vigiado
  // assim que a decisão de corrida entrar).
  if (!raceGate) return [];

  const problems = [];
  for (const job of jobs) {
    // 1. O passo que cria a tag consulta a decisão antes de commitar.
    const tagStep = job.steps.find(step => /git tag -a/.test(step.text));
    if (tagStep && !tagStep.condition.includes(RACE_OUTPUT)) {
      problems.push(
        `${job.name}/${tagStep.id || "tag"}: falta "${RACE_OUTPUT}" (corrida cancelada ainda taguearia)`
      );
    }
    // 2. Publicar a Release depende de a tag existir de fato.
    const publishStep = job.steps.find(step => /gh release create/.test(step.text));
    if (publishStep && !publishStep.condition.includes("outputs.tagged == 'true'")) {
      problems.push(
        `${job.name}/${publishStep.id || "publish"}: falta "outputs.tagged == 'true'"`
      );
    }
    if (!tagStep) continue;
    // 3. Quem depende do job que publica precisa olhar o output `tagged` no
    //    próprio `if` — a menção dentro de `outputs:` não conta.
    if (!/^ {6}tagged:/m.test(job.body)) continue;
    for (const consumer of jobs) {
      if (consumer === job) continue;
      const needs = consumer.body.match(/^ {4}needs:.*$/m);
      if (!needs || !needs[0].includes(job.name)) continue;
      // Job desligado de propósito (`if: false`, macOS sem hardware) não roda:
      // exigir a cláusula ali seria ruído para quem for reativar.
      if (jobCondition(consumer.body).trim() === "false") continue;
      const expected = `needs.${job.name}.outputs.tagged == 'true'`;
      if (!jobCondition(consumer.body).includes(expected)) {
        problems.push(
          `${consumer.name}: falta "${expected}" (corrida cancelada não gera tag)`
        );
      }
    }
  }
  return problems;
}

/** O workflow é disparado por `workflow_run` (conclusão de outro workflow)? */
export function runsOnWorkflowRun(text) {
  return stripYamlComments(text).includes("workflow_run:");
}

// Secret ausente tem de DERRUBAR o job. Com `::warning::` o run termina verde
// em ~8 s, a Release sai e a landing fica na versão anterior sem nenhum sinal
// (o site parou em 1.11.3 com a Release em 1.11.5). A regra olha o passo cuja
// CONDIÇÃO trata o token ausente: um `exit 1` em outro passo, ou um
// `::warning::` em outro ponto do arquivo, não satisfaz — é o mesmo furo da
// guarda por presença de texto.
const MISSING_TOKEN_STEP = /env\.LP_TOKEN\s*==\s*''/;

/** Problemas no tratamento do token ausente; vazio = o job falha de verdade. */
export function landingSyncTokenProblems(text) {
  const problems = [];
  for (const { name, body } of jobBlocks(text)) {
    for (const step of stepBlocks(body)) {
      if (!MISSING_TOKEN_STEP.test(step.condition)) continue;
      if (!/exit\s+1/.test(step.text)) {
        problems.push(
          `${name}/${step.id || "sem-token"}: token ausente sem "exit 1" (run verde sem sincronizar a landing)`
        );
      }
    }
  }
  return problems;
}

// O espelho da landing é onde "verde" não prova entrega: o default do script é
// `../pulse-lp` (irmão da raiz do repo), mas no runner `../` é o PAI do
// workspace e o checkout do `pulse-lp` cai em `$GITHUB_WORKSPACE/pulse-lp`. Sem
// `PULSE_LP_DIR`, o passo de sincronização escreve numa pasta inexistente, o
// `git add -A` do checkout real não vê diff e o commit anuncia "Landing já
// estava sincronizada" — foi assim que 1.11.4 → 1.11.9 saíram verdes com o site
// parado em 1.11.3. A regra olha o passo que roda `lp:sync`, não o arquivo todo.
const LANDING_SYNC_STEP = /lp:sync/;
const MIRROR_DIR_ENV = /PULSE_LP_DIR\s*:/;

/** Problemas no espelho da landing; vazio = o passo aponta o caminho certo. */
export function landingSyncMirrorProblems(text) {
  const problems = [];
  for (const { name, body } of jobBlocks(text)) {
    for (const step of stepBlocks(body)) {
      if (!LANDING_SYNC_STEP.test(step.text)) continue;
      if (!MIRROR_DIR_ENV.test(step.text)) {
        problems.push(
          `${name}/${step.id || "sync"}: passo de sincronização sem PULSE_LP_DIR (espelho escreve fora do checkout do CI)`
        );
      }
    }
  }
  return problems;
}

// Job que carrega token (`secrets.*`/`token:`) ou faz checkout de
// `workflow_run.head_branch` corre o mesmo risco de "pwn request" que um
// checkout de `head_sha`: executa código do ref do run com credencial de
// escrita. Job que só compila a ref do próprio repositório (`github.ref`,
// `release_tag`) fica de fora. Aqui `event == 'push'` não serve — a
// `landing-sync` roda atrás do `release`, cujo evento é `workflow_run`; a
// cláusula que vale é a da origem (`head_repository.full_name`).
const CARRIES_EXTERNAL_TOKEN =
  /secrets\.[A-Za-z0-9_]*(TOKEN|KEY)|workflow_run\.head_branch|^\s+token:/m;

/** Lista de problemas; vazio = workflow protegido. */
export function guardProblems(text) {
  const problems = [];
  const workflowRun = runsOnWorkflowRun(text);
  for (const { name, body } of jobBlocks(text)) {
    const condition = jobCondition(body);
    if (body.includes("workflow_run.head_sha")) {
      if (!condition.includes(GUARD_PUSH)) {
        problems.push(`${name}: falta "${GUARD_PUSH}"`);
      }
      if (!condition.includes(GUARD_REPO)) {
        problems.push(`${name}: falta "${GUARD_REPO}"`);
      }
      continue;
    }
    if (
      workflowRun &&
      CARRIES_EXTERNAL_TOKEN.test(body) &&
      !condition.includes(GUARD_REPO)
    ) {
      problems.push(
        `${name}: falta "${GUARD_REPO}" (roda código ou usa token no workflow_run)`
      );
    }
  }
  problems.push(...raceGateProblems(text));
  problems.push(...landingSyncTokenProblems(text));
  problems.push(...landingSyncMirrorProblems(text));
  return problems;
}

// Actions de terceiro rodam com o que o repositório delas entregar: `@v4` é
// uma tag móvel e um comprometimento da action executa no job com
// `contents: write` e `SIGNPATH_API_TOKEN` (issue #113). Pinagem por SHA de
// commit de 40 hex; a versão legível viaja só no comentário, que a leitura
// descarta. Action local (`./`) e `docker://` não têm ref de git para pinar.
const COMMIT_SHA = /^[0-9a-f]{40}$/;

/** Problemas de pinagem de actions; vazio = todo `uses:` externo está em SHA. */
export function actionPinProblems(text) {
  const problems = [];
  for (const line of stripYamlComments(text).split(/\r?\n/)) {
    const match = line.match(/^\s*(?:-\s+)?uses:\s*["']?([^\s"']+)["']?\s*$/);
    if (!match) continue;
    const ref = match[1];
    if (ref.startsWith("./") || ref.startsWith("docker://")) continue;
    const at = ref.lastIndexOf("@");
    if (at === -1) {
      problems.push(`${ref}: uses sem ref (use @<sha> de 40 hex)`);
      continue;
    }
    const action = ref.slice(0, at);
    const pin = ref.slice(at + 1);
    if (!COMMIT_SHA.test(pin)) {
      problems.push(`${action}@${pin}: não está pinada por SHA de 40 hex`);
    }
  }
  return problems;
}
