/**
 * pulse-lp · Worker de assets estáticos
 *
 * A landing page do Pulse é estática (Vite). O Worker existe para três motivos:
 *  1. servir a variante Markdown (`/index.md`) quando o cliente pede
 *     `Accept: text/markdown` — descoberta por agentes e rastreadores de IA;
 *  2. devolver um 404 de verdade (e amigável a agente) para caminhos inexistentes,
 *     em vez do soft-404 que um catch-all de SPA produziria;
 *  3. redirecionar `/download/*` (.exe, .deb, .AppImage, .dmg) para o asset da
 *     GitHub Release fixado em `release.json`, garantindo que o binário baixado
 *     corresponda sempre ao SHA-256 anunciado na página.
 */

const MARKDOWN_ACCEPT = /(?:^|,)\s*text\/markdown(?:\s*[;,][^,]*)?/i;
const SITE = "https://pulse.lagrimante.com.br";
const RELEASES_URL = "https://github.com/LucasLagrimante/pulse/releases";

// Cabeçalhos de segurança aplicados a toda resposta do Worker (o
// `run_worker_first` cobre "/*", então 200, 302, 404 e a variante Markdown
// saem todos com eles). A CSP permite só o próprio domínio e o componente de
// assinatura em lagrimante.com.br (CSS/JS/marcas do ticker); script inline não
// existe mais — o tema é aplicado por `/theme-init.js`.
export const CONTENT_SECURITY_POLICY = [
  "default-src 'self'",
  "base-uri 'self'",
  "object-src 'none'",
  "frame-ancestors 'none'",
  "form-action 'self'",
  "img-src 'self' data: https://lagrimante.com.br",
  "script-src 'self' https://lagrimante.com.br",
  "style-src 'self' 'unsafe-inline' https://lagrimante.com.br",
  "font-src 'self'",
  "connect-src 'self' https://lagrimante.com.br",
  "manifest-src 'self'",
  "upgrade-insecure-requests",
].join("; ");

export const SECURITY_HEADERS = Object.freeze({
  "Content-Security-Policy": CONTENT_SECURITY_POLICY,
  "Strict-Transport-Security": "max-age=31536000",
  "X-Content-Type-Options": "nosniff",
  "X-Frame-Options": "DENY",
  "Referrer-Policy": "strict-origin-when-cross-origin",
  "Permissions-Policy":
    "accelerometer=(), camera=(), geolocation=(), gyroscope=(), magnetometer=(), microphone=(), payment=(), usb=()",
});

const NULL_BODY_STATUS = new Set([101, 204, 205, 304]);

// Copia a resposta preservando o que o ASSETS devolveu (Content-Type,
// Cache-Control, ETag, Link, Vary) e sobrescreve só os cabeçalhos de segurança.
export function withSecurityHeaders(response) {
  const headers = new Headers(response.headers);
  for (const [name, value] of Object.entries(SECURITY_HEADERS)) headers.set(name, value);
  const body = NULL_BODY_STATUS.has(response.status) ? null : response.body;
  return new Response(body, { status: response.status, statusText: response.statusText, headers });
}

const NOT_FOUND_MARKDOWN = `# Pulse

## 404 — página não encontrada

O recurso solicitado não existe neste domínio.

- [Página inicial](${SITE}/)
- [Download (Windows e Linux)](${SITE}/#download)
- [Sitemap](${SITE}/sitemap.xml)
- [llms.txt](${SITE}/llms.txt)
- [Versão em Markdown](${SITE}/index.md)
`;

function resolveManifestAssetUrl(manifest, pathname) {
  const lower = pathname.toLowerCase();
  if (lower.endsWith(".exe")) return manifest?.installer?.assetUrl;
  if (lower.endsWith(".deb")) return manifest?.linux?.deb?.assetUrl;
  if (lower.endsWith(".appimage")) return manifest?.linux?.appimage?.assetUrl;
  if (lower.endsWith(".dmg")) return manifest?.macos?.dmg?.assetUrl;
  return null;
}

function isDownloadRoute(pathname) {
  if (!pathname.startsWith("/download/")) return false;
  const lower = pathname.toLowerCase();
  return (
    lower.endsWith(".exe") ||
    lower.endsWith(".deb") ||
    lower.endsWith(".appimage") ||
    lower.endsWith(".dmg")
  );
}

// Resolve a URL do instalador pela versão publicada em release.json; se o
// manifesto faltar ou o asset ainda não estiver publicado, cai na última Release.
async function installerRedirect(pathname, env) {
  let target = `${RELEASES_URL}/latest`;
  try {
    const manifestResponse = await env.ASSETS.fetch(new Request(`${SITE}/release.json`, { method: "GET" }));
    if (manifestResponse.ok) {
      const manifest = await manifestResponse.json();
      const assetUrl = resolveManifestAssetUrl(manifest, pathname);
      if (typeof assetUrl === "string" && assetUrl.startsWith(`${RELEASES_URL}/download/`)) {
        target = assetUrl;
      }
    }
  } catch {
    // Mantém o fallback para a página da última Release.
  }
  return new Response(null, {
    status: 302,
    headers: { Location: target, "Cache-Control": "public, max-age=300" },
  });
}

function markdownHeaders() {
  return {
    "Content-Type": "text/markdown; charset=utf-8",
    "Vary": "Accept, Accept-Encoding",
  };
}

export default {
  async fetch(request, env) {
    return withSecurityHeaders(await route(request, env));
  },
};

async function route(request, env) {
    const url = new URL(request.url);
    const accept = request.headers.get("Accept") || "";

    // Negociação de conteúdo: cliente que aceita Markdown recebe o index.md na raiz.
    if (url.pathname === "/" && MARKDOWN_ACCEPT.test(accept)) {
      const markdownResponse = await env.ASSETS.fetch(new Request(`${SITE}/index.md`, { method: "GET", headers: request.headers }));
      if (markdownResponse.ok) {
        const headers = new Headers(markdownResponse.headers);
        Object.entries(markdownHeaders()).forEach(([key, value]) => headers.set(key, value));
        headers.set("Link", `<${SITE}/index.md>; rel="alternate"; type="text/markdown"`);
        return new Response(markdownResponse.body, {
          status: 200,
          statusText: "OK",
          headers,
        });
      }
    }

    if (isDownloadRoute(url.pathname)) {
      return installerRedirect(url.pathname, env);
    }

    const response = await env.ASSETS.fetch(request);

    if (response.status === 404) {
      if (MARKDOWN_ACCEPT.test(accept)) {
        return new Response(NOT_FOUND_MARKDOWN, { status: 404, headers: markdownHeaders() });
      }
      return response;
    }

    // A raiz anuncia a variante Markdown para quem faz descoberta por header Link.
    if (url.pathname === "/") {
      const headers = new Headers(response.headers);
      headers.set("Link", `<${SITE}/index.md>; rel="alternate"; type="text/markdown"`);
      headers.set("Vary", "Accept, Accept-Encoding");
      return new Response(response.body, { status: response.status, statusText: response.statusText, headers });
    }

    return response;
}
