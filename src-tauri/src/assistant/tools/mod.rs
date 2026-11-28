//! Tools oferecidas ao modelo e sua execução local.

pub mod apps;
pub mod page;
pub mod screen;
pub mod web;

use super::config::AssistantConfig;
use serde_json::{json, Value};

pub const RESPOND: &str = "responder";
pub const OPEN_APP: &str = "abrir_app";
pub const WEB_SEARCH: &str = "buscar_web";
pub const READ_PAGE: &str = "ler_pagina";
pub const VAULT_SEARCH: &str = "vault_buscar";
pub const VAULT_READ: &str = "vault_ler";
pub const VAULT_CREATE: &str = "vault_criar_nota";

fn function(name: &str, description: &str, parameters: Value) -> Value {
    json!({
        "type": "function",
        "function": { "name": name, "description": description, "parameters": parameters },
    })
}

/// Definições das tools disponíveis para este pedido.
pub fn definitions(vault_enabled: bool) -> Vec<Value> {
    let mut tools = vec![
        function(
            RESPOND,
            "Entrega a resposta final ao usuário. Use SEMPRE para responder, uma única vez, no fim.",
            json!({
                "type": "object",
                "properties": {
                    "falado": {"type": "string", "description":
                        "Versão para ouvir: 1 a 2 frases naturais, sem markdown, sem listas, sem URLs, até 280 caracteres."},
                    "exibido": {"type": "string", "description":
                        "Versão para ler na tela: markdown curto, no máximo 2 parágrafos ou 1 parágrafo + lista de até 4 itens, até 700 caracteres."}
                },
                "required": ["falado", "exibido"]
            }),
        ),
        function(
            OPEN_APP,
            "Abre um aplicativo instalado no computador pelo nome (ex.: Spotify, Discord, Steam).",
            json!({
                "type": "object",
                "properties": {"nome": {"type": "string", "description": "Nome do aplicativo."}},
                "required": ["nome"]
            }),
        ),
        function(
            WEB_SEARCH,
            "Pesquisa na web informação atual ou que você não sabe com segurança (guias de jogos, notícias, preços). Tem custo: use só quando necessário.",
            json!({
                "type": "object",
                "properties": {"consulta": {"type": "string", "description": "Consulta de busca objetiva."}},
                "required": ["consulta"]
            }),
        ),
        function(
            READ_PAGE,
            "Abre uma página da web (URL vinda de buscar_web ou dita pelo usuário) e devolve o texto dela. Use quando o resumo da busca não trouxe o detalhe necessário.",
            json!({
                "type": "object",
                "properties": {"url": {"type": "string", "description": "URL completa http(s)."}},
                "required": ["url"]
            }),
        ),
    ];
    if vault_enabled {
        tools.push(function(
            VAULT_SEARCH,
            "Busca nas notas do vault Obsidian do usuário (segundo cérebro). Devolve trechos com o caminho da nota.",
            json!({
                "type": "object",
                "properties": {
                    "consulta": {"type": "string"},
                    "quantidade": {"type": "integer", "minimum": 1, "maximum": 8}
                },
                "required": ["consulta"]
            }),
        ));
        tools.push(function(
            VAULT_READ,
            "Lê uma nota do vault pelo caminho relativo devolvido por vault_buscar.",
            json!({
                "type": "object",
                "properties": {"caminho": {"type": "string"}},
                "required": ["caminho"]
            }),
        ));
        tools.push(function(
            VAULT_CREATE,
            "Cria uma nota NOVA no vault (nunca sobrescreve). Use quando o usuário pedir para salvar, criar manual, resumo ou anotação no vault. O conteúdo pode ser completo e longo; a resposta falada continua curta.",
            json!({
                "type": "object",
                "properties": {
                    "titulo": {"type": "string"},
                    "conteudo": {"type": "string", "description": "Markdown completo da nota."},
                    "pasta": {"type": "string", "description": "Pasta relativa opcional; padrão do usuário se omitida."}
                },
                "required": ["titulo", "conteudo"]
            }),
        ));
    }
    tools
}

#[derive(Debug, Default)]
pub struct ToolOutcome {
    /// Texto devolvido ao modelo.
    pub content: String,
    /// Rótulo curto exibido no overlay ("Buscando na web…").
    pub chip: String,
    pub ok: bool,
    pub web_results: i64,
    pub usage: Option<super::llm::Usage>,
    pub provider: Option<String>,
    /// Nota criada (caminho relativo), para o botão "Abrir no Obsidian".
    pub note: Option<String>,
}

/// Rótulo antes de executar (mostrado enquanto a tool roda).
pub fn pending_chip(name: &str, args: &Value) -> String {
    let arg = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    match name {
        OPEN_APP => format!("Abrindo {}", arg("nome")),
        WEB_SEARCH => "Buscando na web".into(),
        READ_PAGE => {
            let url = arg("url");
            let host = reqwest::Url::parse(&url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_else(|| "página".into());
            format!("Lendo {host}")
        }
        VAULT_SEARCH => "Procurando no vault".into(),
        VAULT_READ => "Lendo nota".into(),
        VAULT_CREATE => "Salvando no vault".into(),
        _ => "Trabalhando".into(),
    }
}

pub fn run(cfg: &AssistantConfig, or_key: &str, name: &str, args: &Value) -> ToolOutcome {
    let s = |k: &str| {
        args.get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    let embed: &dyn Fn(Vec<String>) -> Result<Vec<Vec<f32>>, String> = &super::embed_texts;
    let embed = super::embeddings_available().then_some(embed);
    match name {
        OPEN_APP => {
            let r = apps::open_app(&s("nome"));
            ToolOutcome {
                chip: r
                    .title
                    .as_ref()
                    .map(|t| format!("Abriu {t}"))
                    .unwrap_or_else(|| "App não encontrado".into()),
                ok: r.ok,
                content: r.message,
                ..Default::default()
            }
        }
        WEB_SEARCH => match web::search(cfg, or_key, &s("consulta")) {
            Ok(r) => ToolOutcome {
                content: r.text,
                chip: format!("{} resultados da web", r.results),
                ok: true,
                web_results: r.results,
                usage: r.usage,
                provider: r.provider,
                note: None,
            },
            Err(e) => ToolOutcome {
                content: format!("A busca falhou: {e}"),
                chip: "Busca falhou".into(),
                ..Default::default()
            },
        },
        READ_PAGE => match page::read_page(&s("url")) {
            Ok((text, truncated)) => ToolOutcome {
                content: if truncated {
                    format!("{text}\n\n[página truncada]")
                } else {
                    text
                },
                chip: "Página lida".into(),
                ok: true,
                ..Default::default()
            },
            Err(e) => ToolOutcome {
                content: format!("Não consegui ler a página: {e}"),
                chip: "Página indisponível".into(),
                ..Default::default()
            },
        },
        VAULT_SEARCH => {
            let k = args.get("quantidade").and_then(Value::as_u64).unwrap_or(4) as usize;
            match super::vault::search(&s("consulta"), k, embed) {
                Ok(hits) if hits.is_empty() => ToolOutcome {
                    content: "Nenhuma nota relevante encontrada.".into(),
                    chip: "Nada no vault".into(),
                    ok: true,
                    ..Default::default()
                },
                Ok(hits) => ToolOutcome {
                    chip: format!("{} trechos do vault", hits.len()),
                    content: hits
                        .iter()
                        .map(|h| format!("[{}] ({})\n{}", h.path, h.heading, h.snippet))
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                    ok: true,
                    ..Default::default()
                },
                Err(e) => ToolOutcome {
                    content: format!("Busca no vault indisponível: {e}"),
                    chip: "Vault indisponível".into(),
                    ..Default::default()
                },
            }
        }
        VAULT_READ => match super::vault::read(&s("caminho")) {
            Ok((text, truncated)) => ToolOutcome {
                content: if truncated {
                    format!("{text}\n\n[nota truncada]")
                } else {
                    text
                },
                chip: "Nota lida".into(),
                ok: true,
                ..Default::default()
            },
            Err(e) => ToolOutcome {
                content: e,
                chip: "Nota não lida".into(),
                ..Default::default()
            },
        },
        VAULT_CREATE => {
            let folder = s("pasta");
            match super::vault::create_note(
                &s("titulo"),
                &s("conteudo"),
                (!folder.is_empty()).then_some(folder.as_str()),
                embed,
            ) {
                Ok(rel) => ToolOutcome {
                    content: format!("Nota criada em {rel}."),
                    chip: "Salvo no vault".into(),
                    ok: true,
                    note: Some(rel),
                    ..Default::default()
                },
                Err(e) => ToolOutcome {
                    content: format!("Não foi possível criar a nota: {e}"),
                    chip: "Nota não criada".into(),
                    ..Default::default()
                },
            }
        }
        other => ToolOutcome {
            content: format!("Tool desconhecida: {other}"),
            chip: "Tool desconhecida".into(),
            ..Default::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_tools_only_when_enabled() {
        let names = |v: &[Value]| -> Vec<String> {
            v.iter()
                .map(|t| t["function"]["name"].as_str().unwrap().to_owned())
                .collect()
        };
        let without = names(&definitions(false));
        assert!(without.contains(&RESPOND.to_owned()));
        assert!(!without.iter().any(|n| n.starts_with("vault_")));
        let with = names(&definitions(true));
        assert!(with.contains(&VAULT_CREATE.to_owned()));
        // Nenhuma tool de captura: o print é decidido localmente pela intenção.
        assert!(!with
            .iter()
            .any(|n| n.contains("tela") || n.contains("screen")));
    }

    #[test]
    fn chips_are_human() {
        assert_eq!(
            pending_chip(OPEN_APP, &json!({"nome":"Spotify"})),
            "Abrindo Spotify"
        );
        assert_eq!(pending_chip(WEB_SEARCH, &json!({})), "Buscando na web");
    }
}
