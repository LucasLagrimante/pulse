- **2026-12-04 · Contagem de `unwrap` por `grep` superestima a dívida em ~20x.** Em
  `src-tauri/src` a varredura bruta dava 472 ocorrências e o código de produção tinha 23: o resto
  estava em `#[cfg(test)]` — inclusive blocos `#[cfg(all(test, target_os = ...))]`, que uma busca
  por `#[cfg(test)]` literal não remove. Para medir dívida de pânico, apague primeiro os itens de
  teste por contagem de chaves, não por linha, senão o número assusta e esconde o que importa.
