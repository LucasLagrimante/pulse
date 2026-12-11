#!/usr/bin/env node
// Release padronizado do Pulse. Fluxo completo e regras de decisão na skill
// `.agents/skills/lancar-versao/SKILL.md`; este script faz as partes mecânicas
// e checáveis, sem commitar nem dar push (isso é da skill `commit`).
//
//   node scripts/release.mjs check [--from <tag>]     pré-condições + tipo DECIDIDO (com razões) + prévia das notas
//   node scripts/release.mjs plan [--event main|tag|dispatch] [--apply] [--tag ref] [--notes arquivo]
//        decisão de release do CI (release.yml): responde em JSON se o intervalo
//        merece release e qual versão; --apply grava a versão e as notas.
//   node scripts/release.mjs bump [tipo] [--confirmado] [--from <tag>]
//        sem tipo: usa o tipo decidido pelo classificador (padrão).
//        tipo diferente do decidido, ou major: exige --confirmado do usuário.
//        --from <tag>: base explícita (renumeração); a versão nova = base + tipo.
//   node scripts/release.mjs notes                       imprime as notas desde a última tag
//   node scripts/release.mjs verify [versão]             confere Release, asset, landing e release.json no ar
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { appendFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  RELEASE_TYPES,
  VERSION_FILES,
  bumpAll,
  bumpVersion,
  decideRelease,
  parseVersion,
  readVersions,
  renderReleaseNotes,
  classifyRelease,
} from "./lib/release-version.mjs";
import {
  REPO,
  matchReleaseAssets,
  verifyManifestHashes,
} from "./lib/release-assets.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const LIVE_RELEASE_JSON = "https://pulse.lagrimante.com.br/release.json";

const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
const fail = message => {
  console.error(`[release] ERRO: ${message}`);
  process.exit(1);
};

function readContents() {
  return Object.fromEntries(VERSION_FILES.map(file => [file, readFileSync(join(root, file), "utf8")]));
}

function currentVersion() {
  const versions = readVersions(readContents());
  const distinct = new Set(Object.values(versions));
  if (distinct.size !== 1) {
    fail(`versões divergentes entre os arquivos:\n${JSON.stringify(versions, null, 2)}`);
  }
  return [...distinct][0];
}

function lastTag() {
  try {
    return git("describe", "--tags", "--abbrev=0", "--match", "v[0-9]*");
  } catch {
    return null;
  }
}

function commitsSince(tag) {
  const range = tag ? `${tag}..HEAD` : "HEAD";
  const raw = git("log", range, "--format=%s%x1f%b%x1e");
  return raw
    .split("\x1e")
    .map(chunk => chunk.trim())
    .filter(Boolean)
    .map(chunk => {
      const [subject, body = ""] = chunk.split("\x1f");
      return { subject: subject.trim(), body };
    });
}

function preconditions({ requireClean }) {
  const problems = [];
  const branch = git("rev-parse", "--abbrev-ref", "HEAD");
  if (branch !== "main") problems.push(`branch atual é ${branch}; release só sai da main`);
  const status = git("status", "--porcelain");
  if (requireClean && status) problems.push(`árvore com alterações não commitadas:\n${status}`);
  try {
    git("fetch", "--quiet", "origin", "main", "--tags");
    const behind = Number(git("rev-list", "--count", "HEAD..origin/main"));
    if (behind > 0) problems.push(`main está ${behind} commit(s) atrás de origin/main; faça pull antes`);
  } catch (error) {
    problems.push(`não foi possível consultar origin: ${error.message.split("\n")[0]}`);
  }
  try {
    execFileSync("gh", ["auth", "status"], { stdio: "ignore" });
  } catch {
    problems.push("gh sem autenticação (gh auth login)");
  }
  return problems;
}

function argValue(name) {
  const index = process.argv.indexOf(name);
  return index >= 0 ? process.argv[index + 1] : undefined;
}

/** Arquivos adicionados desde a base, com o conteúdo atual (para achar módulos novos). */
function addedFilesSince(tag) {
  const range = tag ? `${tag}..HEAD` : "HEAD";
  const names = git("diff", "--name-only", "--diff-filter=A", range, "--", "src-tauri/src", "src")
    .split("\n")
    .filter(Boolean);
  return names.map(path => {
    try {
      return { path, content: git("show", `HEAD:${path}`) };
    } catch {
      return { path, content: "" };
    }
  });
}

function versionOfTag(tag) {
  return tag.replace(/^v/, "");
}

/** Base do release: `--from <tag>` (renumeração) ou a última tag alcançável. */
function analyze(type) {
  const fileVersion = currentVersion();
  const fromTag = argValue("--from");
  if (fromTag && !git("tag", "--list", fromTag)) fail(`tag base ${fromTag} não existe`);
  const tag = fromTag ?? lastTag();
  const baseVersion = tag ? versionOfTag(tag) : fileVersion;
  const commits = commitsSince(tag);
  const decision = classifyRelease(commits, addedFilesSince(tag));
  console.log(`Versão dos arquivos: ${fileVersion} · base: ${tag ?? "nenhuma"}${fromTag ? " (renumeração)" : ""} · ${commits.length} commit(s) desde a base`);
  if (!fromTag && tag && tag !== `v${fileVersion}`) {
    console.log(`ATENÇÃO: última tag ${tag} difere da versão dos arquivos (${fileVersion})`);
  }
  console.log(`Decisão: ${decision.type.toUpperCase()} → ${bumpVersion(baseVersion, decision.type)}`);
  for (const reason of decision.reasons) console.log(`  - ${reason}`);
  if (type && type !== decision.type) console.log(`Tipo pedido: ${type} → ${bumpVersion(baseVersion, type)} (diferente do decidido)`);
  return { fileVersion, baseVersion, tag, commits, decision };
}

function writeNotes(version, commits) {
  const dir = join(root, "src-tauri", "target", "release-notes");
  mkdirSync(dir, { recursive: true });
  const path = join(dir, `v${version}.md`);
  writeFileSync(path, renderReleaseNotes(version, commits));
  return path;
}

const [command, arg] = process.argv.slice(2);

/**
 * Resultado do `plan` em JSON (uma linha, para o workflow ler com
 * `ConvertFrom-Json`) e nos outputs do GitHub Actions quando há `GITHUB_OUTPUT`.
 */
function emitPlan(payload) {
  const pairs = Object.entries(payload)
    .filter(([, value]) => typeof value !== "object")
    .map(([key, value]) => `${key}=${String(value).replace(/\s*\n\s*/g, " ")}`);
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `${pairs.join("\n")}\n`);
  console.log(JSON.stringify(payload));
}

switch (command) {
  // Decisão de release para o workflow: não commita nem cria tag (isso é do
  // release.yml, num único workspace). `--apply` grava a versão nos 6 arquivos
  // e as notas; sem ele, só responde se o intervalo merece release.
  case "plan": {
    const event = argValue("--event") ?? "main";
    const apply = process.argv.includes("--apply");

    if (event === "dispatch") {
      emitPlan({ event, release: true, type: "manual", version: currentVersion(), tag: "", reason: "workflow_dispatch só compila, não publica" });
      break;
    }
    if (event === "tag") {
      const version = currentVersion();
      emitPlan({ event, release: true, type: "manual", version, tag: argValue("--tag") ?? `v${version}`, reason: "tag manual publica exatamente como antes" });
      break;
    }
    if (event !== "main") fail(`evento inválido para plan: ${event} (use main | tag | dispatch)`);

    git("fetch", "--quiet", "--tags", "origin", "main");
    const head = git("rev-parse", "HEAD");
    const tip = git("rev-parse", "origin/main");
    if (head !== tip) {
      emitPlan({
        event,
        release: false,
        type: "",
        version: "",
        tag: "",
        reasons: `HEAD ${head.slice(0, 7)} não é o topo da main (${tip.slice(0, 7)}); a rodada mais nova decide`,
      });
      break;
    }

    const baseTag = lastTag();
    const baseVersion = baseTag ? versionOfTag(baseTag) : currentVersion();
    const commits = commitsSince(baseTag);
    const decision = decideRelease(commits, addedFilesSince(baseTag));
    const reasons = decision.reasons.join("; ");
    if (!decision.release) {
      emitPlan({ event, release: false, type: "", version: "", tag: "", base: baseTag ?? "", commits: commits.length, reasons });
      break;
    }

    const version = bumpVersion(baseVersion, decision.type);
    const tag = `v${version}`;
    if (git("tag", "--list", tag)) {
      emitPlan({ event, release: false, type: decision.type, version, tag, base: baseTag ?? "", commits: commits.length, reasons: `${tag} já existe` });
      break;
    }

    let notes = argValue("--notes") ?? "";
    if (apply) {
      const fileVersion = currentVersion();
      const bumped = bumpAll(readContents(), fileVersion, version);
      for (const [file, text] of Object.entries(bumped)) writeFileSync(join(root, file), text);
      if (notes) writeFileSync(notes, renderReleaseNotes(version, commits));
      else notes = writeNotes(version, commits);
    }
    emitPlan({ event, release: true, type: decision.type, version, tag, base: baseTag ?? "", commits: commits.length, notes, reasons });
    break;
  }

  case "check": {
    if (arg && RELEASE_TYPES.includes(arg)) console.log("(check ignora o tipo: a decisão vem do classificador)");
    const problems = preconditions({ requireClean: false });
    const { commits } = analyze();
    console.log(`\n--- prévia das notas ---\n${renderReleaseNotes("X.Y.Z", commits)}`);
    if (git("status", "--porcelain")) {
      console.log("Aviso: há alterações não commitadas; commite-as (skill commit) antes do bump.");
    }
    if (problems.length) fail(problems.join("\n"));
    console.log("Pré-condições OK.");
    break;
  }

  case "bump": {
    const requested = RELEASE_TYPES.includes(arg) ? arg : undefined;
    if (arg && !arg.startsWith("--") && !requested) fail(`tipo inválido: ${arg} (use ${RELEASE_TYPES.join(" | ")} ou omita)`);
    const problems = preconditions({ requireClean: true });
    if (problems.length) fail(problems.join("\n"));
    const { fileVersion, baseVersion, commits, decision } = analyze(requested);
    if (!commits.length) fail("nenhum commit desde a base; não há o que lançar");
    const type = requested ?? decision.type;
    const confirmed = process.argv.includes("--confirmado");
    if (type !== decision.type && !confirmed) {
      fail(`tipo ${type} difere do decidido (${decision.type}). Mostre as razões ao usuário e só repita com --confirmado se ele aprovar.`);
    }
    if (type === "major" && !confirmed) fail("major exige --confirmado do usuário, mesmo quando decidido pelo classificador.");
    if (argValue("--from") && !confirmed) fail("renumeração (--from) exige --confirmado do usuário.");
    const next = bumpVersion(baseVersion, type);
    if (git("tag", "--list", `v${next}`)) fail(`a tag v${next} já existe`);
    const bumped = bumpAll(readContents(), fileVersion, next);
    for (const [file, text] of Object.entries(bumped)) writeFileSync(join(root, file), text);
    const notesPath = writeNotes(next, commits);
    console.log(`\nVersão ${fileVersion} → ${next} (${type}) gravada em: ${VERSION_FILES.join(", ")}`);
    console.log(`Notas: ${notesPath}`);
    console.log(`\nPróximo: commit "chore(release): versão ${next}" (skill commit), depois`);
    console.log(`  git tag -a --cleanup=verbatim v${next} -F ${notesPath} && git push origin main && git push origin v${next}`);
    break;
  }

  case "notes": {
    const tag = lastTag();
    process.stdout.write(renderReleaseNotes(arg ?? "X.Y.Z", commitsSince(tag)));
    break;
  }

  case "verify": {
    const version = arg ?? currentVersion();
    const tag = `v${version}`;
    const problems = [];
    const [major, minor] = parseVersion(version);
    const requiresLinux = major > 1 || (major === 1 && minor >= 4);

    const release = JSON.parse(
      execFileSync("gh", ["release", "view", tag, "--repo", REPO, "--json", "assets,isDraft,isPrerelease,body"], {
        encoding: "utf8",
      }),
    );
    if (release.isDraft || release.isPrerelease) problems.push(`Release ${tag} está como rascunho/pré-release`);

    const assetNames = (release.assets || []).map(a => a.name);
    const matched = matchReleaseAssets(assetNames, version);
    if (!matched.windows) problems.push(`Release ${tag} sem o asset Windows Pulse_${version}_x64-setup.exe`);
    if (requiresLinux && !matched.linuxDeb) problems.push(`Release ${tag} sem o asset Linux .deb`);
    if (requiresLinux && !matched.linuxAppImage) problems.push(`Release ${tag} sem o asset Linux .AppImage`);

    const toCheck = [
      ["windows", matched.windows],
      ["linuxDeb", matched.linuxDeb],
      ["linuxAppImage", matched.linuxAppImage],
      ["macosDmg", matched.macosDmg],
    ].filter(([, name]) => Boolean(name));

    const downloadDir = mkdtempSync(join(tmpdir(), "pulse-verify-"));
    const expectedHashes = {};
    try {
      for (const [key, assetName] of toCheck) {
        execFileSync(
          "gh",
          ["release", "download", tag, "--repo", REPO, "--pattern", assetName, "--dir", downloadDir],
          { stdio: "ignore" },
        );
        expectedHashes[key] = createHash("sha256")
          .update(readFileSync(join(downloadDir, assetName)))
          .digest("hex");
      }
    } finally {
      rmSync(downloadDir, { recursive: true, force: true });
    }

    const local = JSON.parse(readFileSync(join(root, "landing", "public", "release.json"), "utf8"));
    for (const issue of verifyManifestHashes(local, version, expectedHashes, "landing/public/release.json")) {
      problems.push(`${issue}; rode npm run lp:sync:release`);
    }

    let live = null;
    try {
      const response = await fetch(`${LIVE_RELEASE_JSON}?v=${Date.now()}`, { headers: { "cache-control": "no-cache" } });
      live = await response.json();
    } catch (error) {
      problems.push(`não foi possível ler ${LIVE_RELEASE_JSON}: ${error.message}`);
    }
    if (live) {
      for (const issue of verifyManifestHashes(live, version, expectedHashes, LIVE_RELEASE_JSON)) {
        problems.push(`${issue} (deploy do pulse-lp pendente?)`);
      }
    }

    for (const [key, assetName] of toCheck) {
      console.log(`Release ${tag} [${key}]: ${assetName} · SHA-256 ${expectedHashes[key]}`);
    }
    if (!matched.macosDmg) {
      console.log(`Aviso: Release ${tag} sem .dmg macOS (build experimental opcional).`);
    }
    if (problems.length) fail(problems.join("\n"));
    console.log("Verificação OK: Release, landing local e release.json no ar consistentes.");
    break;
  }

  default:
    console.error("uso: node scripts/release.mjs <check [--from <tag>] | plan [--apply] [--event tag|main|dispatch] [--tag <t>] [--notes <arq>] | bump [tipo] [--confirmado] [--from <tag>] | notes | verify [versão]>");
    process.exit(2);
}
