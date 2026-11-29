import type { ReactNode } from "react";

/**
 * Markdown mínimo para o cartão do assistente: parágrafos, listas curtas,
 * **negrito**, *itálico*, `código` e [links](url) (só o texto — o overlay não
 * navega). Sem HTML cru e sem biblioteca: nada do modelo vira marcação ativa.
 */

export type InlineToken =
  | { type: "text"; value: string }
  | { type: "strong"; value: string }
  | { type: "em"; value: string }
  | { type: "code"; value: string }
  | { type: "link"; value: string; href: string };

export type Block = { type: "p"; text: string } | { type: "ul"; items: string[] };

const INLINE = /(\*\*[^*\n]+\*\*|`[^`\n]+`|\[[^\]\n]+\]\([^)\s]+\)|\*[^*\n]+\*|_[^_\n]+_)/g;

export function tokenizeInline(text: string): InlineToken[] {
  const out: InlineToken[] = [];
  let last = 0;
  for (const match of text.matchAll(INLINE)) {
    const raw = match[0];
    const start = match.index ?? 0;
    if (start > last) out.push({ type: "text", value: text.slice(last, start) });
    if (raw.startsWith("**")) out.push({ type: "strong", value: raw.slice(2, -2) });
    else if (raw.startsWith("`")) out.push({ type: "code", value: raw.slice(1, -1) });
    else if (raw.startsWith("[")) {
      const close = raw.indexOf("](");
      out.push({ type: "link", value: raw.slice(1, close), href: raw.slice(close + 2, -1) });
    } else out.push({ type: "em", value: raw.slice(1, -1) });
    last = start + raw.length;
  }
  if (last < text.length) out.push({ type: "text", value: text.slice(last) });
  return out;
}

export function parseBlocks(markdown: string): Block[] {
  const blocks: Block[] = [];
  let paragraph: string[] = [];
  let list: string[] = [];
  const flushParagraph = () => {
    if (paragraph.length) blocks.push({ type: "p", text: paragraph.join(" ") });
    paragraph = [];
  };
  const flushList = () => {
    if (list.length) blocks.push({ type: "ul", items: list });
    list = [];
  };
  for (const rawLine of markdown.replace(/\r/g, "").split("\n")) {
    const line = rawLine.trim();
    const item = /^(?:[-*•]|\d+[.)])\s+(.*)$/.exec(line);
    if (!line) {
      flushParagraph();
      flushList();
    } else if (item) {
      flushParagraph();
      list.push(item[1]);
    } else {
      flushList();
      // Títulos viram texto em negrito discreto: o cartão não tem hierarquia.
      const heading = /^#{1,6}\s+(.*)$/.exec(line);
      paragraph.push(heading ? `**${heading[1]}**` : line);
    }
  }
  flushParagraph();
  flushList();
  return blocks;
}

function renderInline(text: string): ReactNode[] {
  return tokenizeInline(text).map((token, i) => {
    switch (token.type) {
      case "strong":
        return <strong key={i}>{token.value}</strong>;
      case "em":
        return <em key={i}>{token.value}</em>;
      case "code":
        return <code key={i}>{token.value}</code>;
      case "link":
        return (
          <span key={i} className="mini-md-link" title={token.href}>
            {token.value}
          </span>
        );
      default:
        return <span key={i}>{token.value}</span>;
    }
  });
}

export function MiniMarkdown({ text, className = "" }: { text: string; className?: string }) {
  const blocks = parseBlocks(text);
  return (
    <div className={`mini-md ${className}`.trim()}>
      {blocks.map((block, i) =>
        block.type === "p" ? (
          <p key={i}>{renderInline(block.text)}</p>
        ) : (
          <ul key={i}>
            {block.items.map((item, j) => (
              <li key={j}>{renderInline(item)}</li>
            ))}
          </ul>
        ),
      )}
    </div>
  );
}
