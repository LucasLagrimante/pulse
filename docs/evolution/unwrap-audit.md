# Pânicos em código de produção — inventário (P1-1)

Levantamento feito em 2026-12-04, no worktree do ciclo, sobre `src-tauri/src/**`.
Alvo: `unwrap()`, `expect(...)` e `panic!` em caminho que roda no app, excluindo
testes e invariantes documentadas.

## Método

1. Varredura bruta por linha:
   `grep -rnE "\.unwrap\(\)|\.expect\(|panic!\(" src-tauri/src --include=*.rs` → **472**
   ocorrências.
2. Remoção dos blocos de teste (qualquer item precedido de `#[cfg(test)]`, incluindo
   `#[cfg(all(test, target_os = "linux"))]`) e dos arquivos que são spec por natureza
   (`*/tests.rs`): sobram **23** ocorrências em código de produção.
3. Cada uma foi lida no contexto da função; as falíveis viraram erro propagado, as
   demais ficaram como invariante explícita (tabela abaixo).

Resultado: **194 comandos `#[tauri::command]` e nenhum deles usa `unwrap`/`expect`/`panic!`**.
Nenhum `.lock().unwrap()` em produção — todos usam
`unwrap_or_else(|e| e.into_inner())`.

## Convertidos nesta rodada (10)

| Local | Antes | Agora |
| --- | --- | --- |
| `tray.rs` (`save_preferences`) | `file.parent().expect(...)` | `ok_or_else` com `Result<(), String>` |
| `assistant/usage_db.rs` (`with_conn`) | `guard.as_ref().expect("conexão aberta")` | `ok_or_else` → `Err` antes de chamar o closure |
| `assistant/vault/chunk.rs` (`flush`) | `sections.last_mut().expect("seção")` | `if let Some(section)`; teste novo cobre documento vazio |
| `custom_dock/linux_controls.rs` (`split_terse`) | `fields.last_mut().unwrap()` (2x) | `if let Some(field)` |
| `custom_dock/linux_windows.rs` (`with_connection`) | `guard.as_ref().expect("sessão aberta")` | `ok_or_else("Sessão X11 indisponível")` |
| `uninstall/footprint.rs` (`measure_one_unix`) | `parsed.as_ref().unwrap().key` (3x) | `match` em `Option<&ParsedId>` com guardas por `source` |
| `splash.rs` (`show`) | `.lock().unwrap()` no handle do splash | `.lock().unwrap_or_else(|e| e.into_inner())` |

Nenhuma mensagem muda de sentido: as que existiam foram preservadas, e as novas
descrevem a condição em português, no mesmo formato dos outros `Err` do backend.

## Restantes: invariantes documentadas (13)

| Local | Ocorrências | Por que não é caminho falível |
| --- | --- | --- |
| `assistant/secrets.rs` (`patterns()`) | 11 | `Regex::new` sobre literais constantes, compilados uma vez em `OnceLock`. Um literal inválido é erro de programação detectado no primeiro scan, em qualquer plataforma — não depende de entrada do usuário nem do sistema. |
| `subscription_usage.rs` (`strip_terminal`) | 1 | Mesmo caso: regex ANSI sobre literal constante (função hoje `#[allow(dead_code)]`). |
| `lib.rs` | 1 | `expect` no `Builder::run(...)` do bootstrap. Se falhar, não existe janela para mostrar erro; abortar é o comportamento correto. |

## Regra para código novo

- Comando Tauri devolve `Result<_, String>` com motivo legível; erro operacional passa
  por `debug::record_failure` (modo debug) para aparecer no log estruturado.
- `expect` só é aceitável em literal constante (regex/tabela) ou no bootstrap do
  `Builder`, e nesse caso o motivo vai no texto do `expect`.
- Mutex: `lock().unwrap_or_else(|e| e.into_inner())` — envenenamento não pode derrubar
  o app.
- Coleção que "sempre tem um elemento": prefira `if let Some(..)`/`ok_or_else` a provar
  a invariante com `unwrap`.
