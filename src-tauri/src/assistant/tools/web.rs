//! Tool `buscar_web`: plugin web do OpenRouter (padrão) ou Brave Search com
//! chave própria do usuário (camada gratuita). Só roda quando o modelo pede.

use super::super::config::AssistantConfig;
use super::super::{llm, secrets};
use serde_json::{json, Value};
use std::time::Duration;

pub const BRAVE_SERVICE: &str = "Pulse";
pub const BRAVE_ACCOUNT: &str = "brave-search-api-key";
const MAX_RESULTS: u32 = 5;
/// Trecho máximo por fonte devolvido ao modelo.
const SNIPPET_CHARS: usize = 700;

pub struct WebResult {
    pub text: String,
    pub results: i64,
    pub usage: Option<llm::Usage>,
    pub provider: Option<String>,
}

pub fn brave_key() -> Option<String> {
    keyring::Entry::new(BRAVE_SERVICE, BRAVE_ACCOUNT)
        .ok()?
        .get_password()
        .ok()
        .map(|k| k.trim().to_owned())
        .filter(|k| !k.is_empty())
}

pub fn search(cfg: &AssistantConfig, or_key: &str, query: &str) -> Result<WebResult, String> {
    let query: String = query.trim().chars().take(200).collect();
    if query.is_empty() {
        return Err("Consulta vazia.".into());
    }
    if secrets::contains_sensitive(&query) {
        return Err(
            "Busca bloqueada: a consulta contém credenciais, chaves, tokens ou CPF.".into(),
        );
    }
    let mut result = if cfg.web_search == "brave" {
        if let Some(key) = brave_key() {
            brave(&key, &query)?
        } else {
            openrouter(cfg, or_key, &query)?
        }
    } else {
        openrouter(cfg, or_key, &query)?
    };
    result.text = secrets::redact_text(&result.text).text;
    Ok(result)
}

fn openrouter(cfg: &AssistantConfig, key: &str, query: &str) -> Result<WebResult, String> {
    let messages = vec![
        json!({"role": "system", "content":
            "Você é um pesquisador. Responda à consulta usando SÓ o conteúdo encontrado na web, em \
             português do Brasil: traga os fatos concretos (números, datas, nomes, passos, preços), \
             em até 8 tópicos objetivos, cada um com o nome do site entre parênteses. Nunca responda \
             só com links nem mande o usuário abrir um site. Se a busca não trouxe a informação, diga \
             exatamente o que faltou."}),
        json!({"role": "user", "content": query}),
    ];
    let body = llm::build_body(&llm::ChatRequest {
        model: &cfg.model,
        messages: &messages,
        tools: &[],
        privacy: &cfg.privacy,
        stream: false,
        max_tokens: 900,
        plugins: Some(json!([{ "id": "web", "max_results": MAX_RESULTS }])),
    });
    let acc = llm::complete(key, &body)?;
    let text = compose_web_text(&acc.content, &acc.citations, &acc.citation_snippets);
    if text.is_empty() {
        return Err("a busca não trouxe conteúdo para essa consulta.".into());
    }
    Ok(WebResult {
        results: acc.citations.len().max(1) as i64,
        text,
        usage: Some(acc.usage),
        provider: acc.provider,
    })
}

fn clip(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let cut: String = flat.chars().take(max).collect();
    format!("{}…", cut.trim_end())
}

/// Texto devolvido ao modelo: o resumo com fatos + trechos das fontes (o
/// conteúdo de verdade) + a lista de fontes. Sem resumo nem trechos, vazio.
pub fn compose_web_text(
    summary: &str,
    citations: &[(String, String)],
    snippets: &[(String, String)],
) -> String {
    let summary = summary.trim();
    let mut out = String::new();
    if !summary.is_empty() {
        out.push_str("Resumo da busca:\n");
        out.push_str(summary);
    }
    if !snippets.is_empty() {
        out.push_str("\n\nTrechos das fontes:\n");
        for (url, text) in snippets.iter().take(MAX_RESULTS as usize) {
            out.push_str(&format!("- [{url}] {}\n", clip(text, SNIPPET_CHARS)));
        }
    }
    if out.trim().is_empty() {
        return String::new();
    }
    if !citations.is_empty() {
        out.push_str("\n\nFontes (use `ler_pagina` com uma delas se precisar de detalhes):\n");
        for (url, title) in citations.iter().take(MAX_RESULTS as usize) {
            out.push_str(&format!(
                "- {} ({url})\n",
                if title.is_empty() { url } else { title }
            ));
        }
    }
    out.trim().to_owned()
}

/// Extrai título, URL e descrição da resposta da Brave Search API.
pub fn parse_brave(body: &Value) -> Vec<(String, String, String)> {
    body.get("web")
        .and_then(|w| w.get("results"))
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .take(5)
                .filter_map(|r| {
                    Some((
                        r.get("title")?.as_str()?.to_owned(),
                        r.get("url")?.as_str()?.to_owned(),
                        r.get("description")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .replace("<strong>", "")
                            .replace("</strong>", ""),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn brave(key: &str, query: &str) -> Result<WebResult, String> {
    let url = reqwest::Url::parse_with_params(
        "https://api.search.brave.com/res/v1/web/search",
        &[("q", query), ("count", "5")],
    )
    .map_err(|e| e.to_string())?;
    let resp = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?
        .get(url)
        .header("X-Subscription-Token", key)
        .header("Accept", "application/json")
        .send()
        .map_err(|_| "Sem conexão com a Brave Search.".to_owned())?;
    let status = resp.status().as_u16();
    if status == 401 || status == 403 {
        return Err("Chave da Brave Search inválida.".into());
    }
    if status == 429 {
        return Err("Limite da Brave Search atingido.".into());
    }
    if !(200..300).contains(&status) {
        return Err(format!("Brave Search respondeu HTTP {status}."));
    }
    let body: Value = resp
        .json()
        .map_err(|_| "Resposta inválida da Brave Search.".to_owned())?;
    let results = parse_brave(&body);
    let text = results
        .iter()
        .map(|(t, u, d)| format!("- {t} ({u}): {d}"))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(WebResult {
        results: results.len() as i64,
        text: if text.is_empty() {
            "Nenhum resultado.".into()
        } else {
            text
        },
        usage: None,
        provider: Some("Brave".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_text_keeps_content_not_only_links() {
        let cites = vec![("https://a.b/x".to_owned(), "Guia A".to_owned())];
        let snippets = vec![(
            "https://a.b/x".to_owned(),
            "O chefe fica na sala   3.".to_owned(),
        )];
        let text = compose_web_text("- Fato um (A)", &cites, &snippets);
        assert!(text.contains("Fato um"));
        assert!(text.contains("O chefe fica na sala 3."));
        assert!(text.contains("Guia A (https://a.b/x)"));
        // só links, sem conteúdo: vazio (vira erro honesto para o modelo)
        assert!(compose_web_text("  ", &cites, &[]).is_empty());
        let only_snippets = compose_web_text("", &cites, &snippets);
        assert!(only_snippets.starts_with("Trechos das fontes"));
    }

    #[test]
    fn parses_brave_results_without_html() {
        let body = json!({"web":{"results":[
            {"title":"Guia","url":"https://a.b","description":"Dica <strong>boa</strong>"},
            {"title":"Sem URL"}
        ]}});
        assert_eq!(
            parse_brave(&body),
            vec![(
                "Guia".to_owned(),
                "https://a.b".to_owned(),
                "Dica boa".to_owned()
            )]
        );
        assert!(parse_brave(&json!({})).is_empty());
    }
}
