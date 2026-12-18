/**
 * Tema aplicado antes do primeiro paint: evita piscada ao carregar.
 *
 * Script externo (e não inline) para a landing caber numa CSP sem
 * 'unsafe-inline' em script-src. Referenciado no <head> como script clássico
 * bloqueante, então roda antes da pintura como o inline roda.
 */
(function () {
  try {
    var saved = localStorage.getItem("pulse-theme");
    if (saved !== "light" && saved !== "dark") {
      saved = window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
    }
    document.documentElement.setAttribute("data-theme", saved);
  } catch (e) {
    document.documentElement.setAttribute("data-theme", "dark");
  }
})();
