import { describe, expect, it } from "vitest";
import worker, { CONTENT_SECURITY_POLICY, SECURITY_HEADERS } from "../worker.js";

const HTML_HEADERS = {
  "Content-Type": "text/html; charset=utf-8",
  "Cache-Control": "public, max-age=0, must-revalidate",
};

function envWith(makeResponse) {
  return { ASSETS: { fetch: async () => makeResponse() } };
}

function request(pathname, headers = {}) {
  return new Request(`https://pulse.lagrimante.com.br${pathname}`, { headers });
}

const REQUIRED_HEADERS = [
  "content-security-policy",
  "strict-transport-security",
  "x-content-type-options",
  "x-frame-options",
  "referrer-policy",
  "permissions-policy",
];

function expectSecurityHeaders(response) {
  for (const name of REQUIRED_HEADERS) {
    expect(response.headers.get(name), name).not.toBeNull();
  }
  expect(response.headers.get("strict-transport-security")).toBe("max-age=31536000");
  expect(response.headers.get("x-content-type-options")).toBe("nosniff");
  expect(response.headers.get("x-frame-options")).toBe("DENY");
  expect(response.headers.get("referrer-policy")).toBe("strict-origin-when-cross-origin");
  expect(response.headers.get("permissions-policy")).toContain("camera=()");
}

describe("worker da landing: cabeçalhos de segurança", () => {
  it("aplica CSP, HSTS, nosniff, XFO, Referrer-Policy e Permissions-Policy no HTML", async () => {
    const response = await worker.fetch(request("/"), envWith(() => new Response("<!doctype html>", { status: 200, headers: HTML_HEADERS })));

    expect(response.status).toBe(200);
    expectSecurityHeaders(response);
    // O que o ASSETS devolveu continua lá.
    expect(response.headers.get("content-type")).toContain("text/html");
    expect(response.headers.get("cache-control")).toBe(HTML_HEADERS["Cache-Control"]);
    expect(response.headers.get("link")).toContain("/index.md");
  });

  it("controle negativo: uma resposta crua do ASSETS não traz os cabeçalhos", () => {
    const raw = new Response("<!doctype html>", { status: 200, headers: HTML_HEADERS });
    expect(raw.headers.get("content-security-policy")).toBeNull();
    expect(raw.headers.get("strict-transport-security")).toBeNull();
  });

  it("404 estático e 404 em Markdown também saem com os cabeçalhos", async () => {
    const missing = () => new Response("not found", { status: 404, headers: { "Content-Type": "text/html" } });

    const html404 = await worker.fetch(request("/nao-existe"), envWith(missing));
    expect(html404.status).toBe(404);
    expectSecurityHeaders(html404);

    const md404 = await worker.fetch(request("/nao-existe", { Accept: "text/markdown" }), envWith(missing));
    expect(md404.status).toBe(404);
    expect(md404.headers.get("content-type")).toContain("text/markdown");
    expectSecurityHeaders(md404);
  });

  it("negociação Markdown na raiz mantém os cabeçalhos", async () => {
    const response = await worker.fetch(request("/", { Accept: "text/markdown" }), envWith(() => new Response("# Pulse", { status: 200, headers: { "Content-Type": "text/markdown" } })));

    expect(response.status).toBe(200);
    expect(response.headers.get("content-type")).toContain("text/markdown");
    expect(response.headers.get("link")).toContain('rel="alternate"');
    expectSecurityHeaders(response);
  });

  it("redirect de download preserva o 302 e o Location", async () => {
    const response = await worker.fetch(request("/download/Pulse-latest-x64-setup.exe"), envWith(() => new Response("nao e json", { status: 200, headers: HTML_HEADERS })));

    expect(response.status).toBe(302);
    expect(response.headers.get("location")).toBe("https://github.com/LucasLagrimante/pulse/releases/latest");
    expectSecurityHeaders(response);
  });

  it("resposta 304 (sem corpo) não estoura ao reescrever os cabeçalhos", async () => {
    const response = await worker.fetch(request("/"), envWith(() => new Response(null, { status: 304, headers: { ETag: '"abc"' } })));

    expect(response.status).toBe(304);
    expect(response.headers.get("etag")).toBe('"abc"');
    expectSecurityHeaders(response);
  });

  it("CSP: nega inline em script, libera só o próprio host e o ticker, bloqueia enquadramento", () => {
    expect(CONTENT_SECURITY_POLICY).toContain("default-src 'self'");
    expect(CONTENT_SECURITY_POLICY).toContain("frame-ancestors 'none'");
    expect(CONTENT_SECURITY_POLICY).toContain("object-src 'none'");
    expect(CONTENT_SECURITY_POLICY).toContain("base-uri 'self'");

    const scriptSrc = CONTENT_SECURITY_POLICY.split("; ").find(directive => directive.startsWith("script-src "));
    expect(scriptSrc).toBeDefined();
    expect(scriptSrc).not.toContain("unsafe-inline");
    expect(scriptSrc).not.toContain("unsafe-eval");
    expect(scriptSrc).toContain("https://lagrimante.com.br");

    const styleSrc = CONTENT_SECURITY_POLICY.split("; ").find(directive => directive.startsWith("style-src "));
    expect(styleSrc).toContain("'unsafe-inline'");
    expect(styleSrc).toContain("https://lagrimante.com.br");
    expect(SECURITY_HEADERS["Content-Security-Policy"]).toBe(CONTENT_SECURITY_POLICY);
  });
});
