/**
 * Regra de sombra cortada (P0-6) como código puro e testável.
 *
 * O detector de sombra vive fora do app (script headless), mas o **critério** de aceite é
 * regra de produto: reserva = `|offset| + blur (+spread)` da maior sombra não-inset do filho,
 * e ela só pode ser coberta por `padding` do container que corta — ou por
 * `overflow-clip-margin`, e **só** quando os dois eixos são `clip` (se um eixo rola, o `clip`
 * computa para `hidden` e a margem é ignorada).
 *
 * Fica aqui, com testes, porque o custo real de errar essa regra é falso limpo: um detector
 * sem controle negativo aprovou "0 sombras cortadas" enquanto a tela caía no error boundary.
 * Ver `docs/evolution/shadow-clipping.md`.
 */

/** Abaixo disso a sombra não é percebida como profundidade e não entra na conta. */
export const MIN_RESERVE_PX = 4;

/** AGENTS.md §4.5: reserva = |offset| + blur **com 2px de folga**. */
export const SLACK_PX = 2;

/** Tela abaixo disso (ou `crash`) não representa a UI: medição inválida, não "limpa". */
export const MIN_SCREEN_CHARS = 200;

const LENGTH = /^-?(?:\d+\.?\d*|\.\d+)(?:px)?$/i;

/**
 * Remove funções de cor/valor (`rgba(...)`, `color-mix(in srgb, …)`, `var(--x)`) preservando
 * a estrutura de vírgulas de fora delas. Sem isso, `rgba(0,0,0,.4)` vira três "sombras".
 */
export function stripFunctions(value) {
  let out = "";
  let depth = 0;
  for (const char of String(value ?? "")) {
    if (char === "(") {
      if (depth === 0) out = out.replace(/[A-Za-z-]+$/, ""); // descarta o nome da função (rgba, var…)
      depth += 1;
    }
    if (char === ")") {
      depth = Math.max(0, depth - 1);
      continue;
    }
    if (depth === 0) out += char;
  }
  return out;
}

/** Divide a lista de `box-shadow` por vírgulas de topo. */
export function splitShadowList(value) {
  const parts = [];
  let current = "";
  let depth = 0;
  for (const char of String(value ?? "")) {
    if (char === "(") depth += 1;
    if (char === ")") depth = Math.max(0, depth - 1);
    if (char === "," && depth === 0) {
      parts.push(current);
      current = "";
      continue;
    }
    current += char;
  }
  if (current.trim()) parts.push(current);
  return parts.map((part) => part.trim()).filter(Boolean);
}

/** Números de uma camada, já sem a cor. Aceita `0` sem unidade, como o CSS aceita. */
export function numbersOf(layer) {
  return String(layer ?? "")
    .split(/\s+/)
    .map((token) => token.trim())
    .filter((token) => LENGTH.test(token))
    .map((token) => Number.parseFloat(token));
}

/**
 * Reserva de uma lista de sombras: a maior entre as camadas **não-inset** (o bisel interno do
 * neumorfismo não projeta nada para fora e não precisa de espaço).
 *
 * `reserve` = `blur + max(|offsetX|, |offsetY|) + max(spread, 0)`. `null` quando a lista não tem
 * camada projetada mensurável — inclusive `none`, só `inset` e camadas com cor não resolvida.
 */
export function shadowReserve(boxShadow) {
  const layers = splitShadowList(boxShadow);
  let reserve = null;
  for (const layer of layers) {
    if (/\binset\b/i.test(layer)) continue;
    const bare = stripFunctions(layer);
    if (/var\(/i.test(layer)) continue;
    const [x = 0, y = 0, blur = 0, spread = 0] = numbersOf(bare);
    if (!Number.isFinite(x) || !Number.isFinite(y)) continue;
    const layerReserve = Math.abs(blur) + Math.max(Math.abs(x), Math.abs(y)) + Math.max(spread, 0);
    if (layerReserve < MIN_RESERVE_PX) continue;
    reserve = reserve === null ? layerReserve : Math.max(reserve, layerReserve);
  }
  return reserve;
}

/** Um container corta quando algum eixo computa `hidden`, `clip`, `auto` ou `scroll`. */
export function clipContainer(style = {}) {
  const axis = (explicit, shorthand) => String(explicit || shorthand || "visible").trim().toLowerCase();
  const overflowX = axis(style.overflowX, style.overflow);
  const overflowY = axis(style.overflowY, style.overflow);
  const renders = /^(hidden|clip|auto|scroll)$/;
  const scrolls = {
    left: /^(auto|scroll)$/.test(overflowX),
    right: /^(auto|scroll)$/.test(overflowX),
    top: /^(auto|scroll)$/.test(overflowY),
    bottom: /^(auto|scroll)$/.test(overflowY),
  };
  return {
    overflowX,
    overflowY,
    clips: renders.test(overflowX) || renders.test(overflowY),
    scrolls,
  };
}

/**
 * Crédito de `overflow-clip-margin`: só vale quando os **dois** eixos são `clip`. Com um eixo
 * rolando, o `clip` computa para `hidden` e a margem é ignorada pelo navegador.
 */
export function clipMargin(style = {}) {
  const { overflowX, overflowY } = clipContainer(style);
  if (overflowX !== "clip" || overflowY !== "clip") return 0;
  const value = String(style.overflowClipMargin ?? "").trim();
  const parsed = Number.parseFloat(value);
  return Number.isFinite(parsed) ? Math.abs(parsed) : 0;
}

/**
 * Avalia uma vizinhança: o filho com sombra contra o container que corta.
 *
 * - eixo que rola não corta sombra de forma estável (a borda do scroll anda com o usuário);
 * - `gap` negativo = o filho passa da borda → é conteúdo maior que o container
 *   (`overflowing`), não sombra cortada;
 * - `clipped` compara `gap + margem` com `reserva - folga`.
 */
export function evaluateNeighborhood({ gaps, reserve, style = {}, slack = SLACK_PX } = {}) {
  if (!reserve || reserve < MIN_RESERVE_PX) return { clipped: false, sides: [], overflowing: false };
  const container = clipContainer(style);
  if (!container.clips) return { clipped: false, sides: [], overflowing: false };
  const margin = clipMargin(style);
  const entries = Object.entries(gaps ?? {}).filter(([, gap]) => Number.isFinite(gap));
  const overflowing = entries.some(([, gap]) => gap < 0);
  // Filho que passa da borda do container é conteúdo maior que a janela/scroll — ali o corte é
  // a borda do scroll, que o usuário move. Conta em `overflowing`, nunca em `clipped`.
  if (overflowing) return { clipped: false, sides: [], overflowing: true };
  const threshold = reserve - Math.max(0, slack);
  const sides = entries
    .filter(([side, gap]) => !container.scrolls[side])
    .filter(([, gap]) => gap + margin < threshold)
    .map(([side]) => side);
  return { clipped: sides.length > 0, sides, overflowing };
}

/**
 * A tela medida vale como evidência? `clipped: []` de tela que caiu no error boundary ou que
 * não renderizou texto é falso limpo — o detector mediu o vazio.
 */
export function screenVerdict({ crash = false, chars = 0, minChars = MIN_SCREEN_CHARS } = {}) {
  if (crash) return { valid: false, reason: "tela caiu no error boundary" };
  if (!Number.isFinite(chars) || chars < minChars) {
    return { valid: false, reason: `tela com ${chars || 0} caracteres (mínimo ${minChars})` };
  }
  return { valid: true, reason: null };
}

/** Soma só as telas válidas e reporta as inválidas pelo nome — nunca um total otimista. */
export function summarizeScreens(report = {}) {
  const screens = {};
  let clipped = 0;
  let overflowing = 0;
  const invalid = [];
  for (const [name, screen] of Object.entries(report)) {
    if (!screen || typeof screen !== "object" || name === "fundo") continue;
    if (screen.skip) {
      invalid.push({ screen: name, reason: screen.skip });
      continue;
    }
    const verdict = screenVerdict({ crash: screen.crash, chars: screen.chars });
    if (!verdict.valid) {
      invalid.push({ screen: name, reason: verdict.reason });
      continue;
    }
    const screenClipped = Array.isArray(screen.clipped) ? screen.clipped.length : 0;
    const screenOverflowing = Array.isArray(screen.overflowing) ? screen.overflowing.length : 0;
    clipped += screenClipped;
    overflowing += screenOverflowing;
    screens[name] = { clipped: screenClipped, overflowing: screenOverflowing };
  }
  return { clipped, overflowing, screens, invalid };
}
