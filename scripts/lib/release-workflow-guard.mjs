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

/** Extrai o texto da condição `if:` do job (aceita `>` / `>-` / `|` dobrado). */
export function jobCondition(body) {
  const lines = body.split(/\r?\n/);
  const start = lines.findIndex(line => /^ {4}if:/.test(line));
  if (start === -1) return "";
  const first = lines[start].replace(/^ {4}if:\s*/, "").trim();
  if (!/^[>|][-+]?$/.test(first)) return first;
  // O conteúdo do escalar dobrado é indentado além da chave `if:`; a primeira
  // linha não vazia define a base e uma linha menos indentada encerra o bloco.
  const rest = lines.slice(start + 1);
  const base = rest
    .filter(line => line.trim() !== "")
    .map(line => line.match(/^ */)[0].length)
    .find(indent => indent > 4);
  if (base === undefined) return "";
  const parts = [];
  for (const line of rest) {
    if (line.trim() === "") continue;
    if (line.match(/^ */)[0].length < base) break;
    parts.push(line.trim());
  }
  return parts.join(" ");
}

/** O workflow é disparado por `workflow_run` (conclusão de outro workflow)? */
export function runsOnWorkflowRun(text) {
  return stripYamlComments(text).includes("workflow_run:");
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
  return problems;
}
