//! Bloqueio e redação local de credenciais e dados sensíveis do Pulse Assistente.
//!
//! Defesa em profundidade para garantir que **nunca** sejam lidos, indexados,
//! guardados em histórico ou enviados à nuvem de LLM (OpenRouter / busca web):
//! - Caminhos/arquivos/pastas de credenciais, chaves, tokens e documentos (CPF)
//! - Notas com frontmatter/tags marcados como sensíveis ou privados
//! - Conteúdo com CPF, chaves de API, tokens (JWT, Bearer, OAuth, provedores),
//!   chaves privadas PEM/PGP, URLs com senha, pares chave=valor sensíveis e
//!   cartões de crédito
//! - Capturas de tela quando a janela ativa é um cofre de senhas, arquivo `.env`
//!   ou tela sensível

use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

pub const REDACTED_CREDENTIAL: &str = "[CREDENCIAL BLOQUEADA]";
pub const REDACTED_CPF: &str = "[CPF BLOQUEADO]";
pub const REDACTED_PRIVATE_KEY: &str = "[CHAVE PRIVADA BLOQUEADA]";
pub const REDACTED_CARD: &str = "[CARTÃO BLOQUEADO]";

/// Versão do filtro aplicada ao índice local do vault. Incrementar força
/// reindexação limpa em bancos antigos para expurgar notas sensíveis legadas.
pub const VAULT_FILTER_VERSION: &str = "1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactResult {
    pub text: String,
    pub redactions: usize,
}

/// Remove acentos básicos e converte para ASCII minúsculo para casar nomes
/// de arquivos, pastas e janelas em português e inglês.
fn fold_ascii_lower(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped = match ch {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
            'ç' | 'Ç' => 'c',
            'ñ' | 'Ñ' => 'n',
            other => other.to_ascii_lowercase(),
        };
        out.push(mapped);
    }
    out
}

/// Extensões de arquivos que sempre representam credenciais, chaves ou cofres.
const BLOCKED_EXTENSIONS: &[&str] = &[
    "env",
    "pem",
    "key",
    "p12",
    "pfx",
    "kdbx",
    "jks",
    "keystore",
    "ppk",
    "ovpn",
    "credentials",
    "secret",
    "secrets",
    "gpg",
    "asc",
    "crt",
    "cer",
    "der",
    "netrc",
    "npmrc",
    "pypirc",
    "pgpass",
];

/// Tokens individuais em nomes de pasta ou arquivo que indicam credenciais
/// ou dados pessoais altamente sensíveis.
const SENSITIVE_PATH_TOKENS: &[&str] = &[
    "senha",
    "senhas",
    "password",
    "passwords",
    "passwd",
    "credencial",
    "credenciais",
    "credential",
    "credentials",
    "secret",
    "secrets",
    "segredo",
    "segredos",
    "token",
    "tokens",
    "apikey",
    "apikeys",
    "chaves",
    "keys",
    "keychain",
    "ssh",
    "gpg",
    "pgp",
    "seed",
    "mnemonic",
    "2fa",
    "totp",
    "otp",
    "recovery",
    "recuperacao",
    "cpf",
    "cartao",
    "cartoes",
    "env",
    "dotenv",
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "id_dsa",
];

/// Pares adjacentes de tokens em nomes de arquivo/pasta (ex.: `api-key`, `chave-privada`).
const SENSITIVE_PATH_PAIRS: &[(&str, &str)] = &[
    ("api", "key"),
    ("api", "chave"),
    ("private", "key"),
    ("secret", "key"),
    ("access", "key"),
    ("master", "key"),
    ("signing", "key"),
    ("ssh", "key"),
    ("chave", "privada"),
    ("chave", "secreta"),
    ("chave", "api"),
    ("chave", "acesso"),
    ("chave", "mestra"),
    ("backup", "codes"),
    ("codigos", "recuperacao"),
    ("seed", "phrase"),
    ("credit", "card"),
    ("documentos", "pessoais"),
    ("dados", "bancarios"),
    ("conta", "bancaria"),
];

/// Retorna `true` se o caminho (pasta ou arquivo) parecer conter credenciais,
/// chaves, tokens ou documentos pessoais sensíveis.
pub fn is_sensitive_path(path: &str) -> bool {
    let normalized = fold_ascii_lower(path).replace('\\', "/");
    for segment in normalized.split('/').filter(|s| !s.is_empty()) {
        // Arquivos .env, .env.local, .env.production, .npmrc, .netrc, etc.
        if segment == ".env"
            || segment.starts_with(".env.")
            || segment == ".netrc"
            || segment == ".npmrc"
            || segment == ".pypirc"
            || segment == ".pgpass"
            || segment == ".aws"
            || segment == ".ssh"
            || segment == ".gnupg"
        {
            return true;
        }
        // Extensão bloqueada (mesmo em nomes compostos como `prod.env` ou `server.key`).
        if let Some((_, ext)) = segment.rsplit_once('.') {
            if BLOCKED_EXTENSIONS.contains(&ext) {
                return true;
            }
        }
        // Remove extensão `.md` para analisar os tokens do nome.
        let stem = segment.strip_suffix(".md").unwrap_or(segment);
        if stem == "id_rsa" || stem == "id_ed25519" || stem == "id_ecdsa" || stem == "id_dsa" {
            return true;
        }
        let tokens: Vec<&str> = stem
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();

        for (i, token) in tokens.iter().enumerate() {
            if SENSITIVE_PATH_TOKENS.contains(token) {
                // Evita falso positivo em `palavra-chave` / `palavras-chave`.
                if *token == "chaves" && i > 0 && matches!(tokens[i - 1], "palavra" | "palavras") {
                    continue;
                }
                return true;
            }
            if *token == "chave" {
                let prev = i.checked_sub(1).and_then(|idx| tokens.get(idx)).copied();
                let next = tokens.get(i + 1).copied();
                if matches!(prev, Some("palavra" | "palavras")) {
                    continue;
                }
                if tokens.len() == 1
                    || matches!(
                        next,
                        Some("api" | "privada" | "secreta" | "acesso" | "mestra" | "ssh" | "gpg")
                    )
                    || matches!(prev, Some("minha" | "minhas"))
                {
                    return true;
                }
            }
            if let Some(next) = tokens.get(i + 1) {
                if SENSITIVE_PATH_PAIRS
                    .iter()
                    .any(|(a, b)| a == token && b == next)
                {
                    return true;
                }
            }
        }
    }
    false
}

/// Verifica se o frontmatter YAML da nota marca o conteúdo como privado/sensível.
pub fn has_sensitive_frontmatter(markdown: &str) -> bool {
    let t = markdown.trim_start_matches('\u{feff}');
    let Some(rest) = t
        .strip_prefix("---\n")
        .or_else(|| t.strip_prefix("---\r\n"))
    else {
        return false;
    };
    let end = ["\n---\n", "\n---\r\n", "\r\n---\r\n"]
        .iter()
        .filter_map(|m| rest.find(m))
        .min()
        .or_else(|| {
            if rest.ends_with("\n---") {
                Some(rest.len() - 4)
            } else if rest.ends_with("\r\n---") {
                Some(rest.len() - 5)
            } else {
                None
            }
        });
    let Some(end) = end else {
        return false;
    };
    let fm = fold_ascii_lower(&rest[..end]);
    for line in fm.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let val = v.trim().trim_matches(['"', '\'']);
            if matches!(
                key,
                "sensitive"
                    | "secret"
                    | "private"
                    | "confidential"
                    | "credenciais"
                    | "privado"
                    | "sensivel"
                    | "no_ai"
                    | "no-ai"
                    | "ai_ignore"
            ) && matches!(val, "true" | "yes" | "sim" | "1")
            {
                return true;
            }
            if matches!(key, "tags" | "tag") && contains_sensitive_tag(val) {
                return true;
            }
        } else if let Some(item) = trimmed.strip_prefix('-') {
            if contains_sensitive_tag(item.trim()) {
                return true;
            }
        }
    }
    false
}

fn contains_sensitive_tag(text: &str) -> bool {
    for raw in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_') {
        let tok = raw.trim_matches(['#', '-', '_']);
        if matches!(
            tok,
            "senha"
                | "senhas"
                | "password"
                | "passwords"
                | "credencial"
                | "credenciais"
                | "credentials"
                | "secret"
                | "secrets"
                | "segredo"
                | "segredos"
                | "private"
                | "privado"
                | "sensivel"
                | "sensitive"
                | "confidential"
                | "cpf"
                | "tokens"
                | "chaves"
                | "api-key"
                | "api_key"
                | "no-ai"
                | "no_ai"
        ) {
            return true;
        }
    }
    false
}

/// Retorna `true` se o título da janela em primeiro plano indicar um cofre de
/// senhas, arquivo de segredos ou aplicativo bancário, bloqueando o print.
pub fn is_sensitive_window_title(title: &str) -> bool {
    let lower = fold_ascii_lower(title);
    if lower.trim().is_empty() {
        return false;
    }
    const BLOCKED_WINDOW_PATTERNS: &[&str] = &[
        "1password",
        "bitwarden",
        "keepass",
        "lastpass",
        "dashlane",
        "proton pass",
        "nordpass",
        "enpass",
        "roboform",
        "password manager",
        "gerenciador de credenciais",
        "credential manager",
        "cofre de senhas",
        "keychain",
        "authy",
        "google authenticator",
        "microsoft authenticator",
        ".env",
        "id_rsa",
        "id_ed25519",
        "credentials.json",
        "secrets.json",
        "secrets.yaml",
        "secrets.yml",
        "internet banking",
        "nubank",
        "banco do brasil",
        "caixa economica",
        "bradesco",
        "santander",
        "itau",
        "btg pactual",
        "mercado pago",
    ];
    BLOCKED_WINDOW_PATTERNS.iter().any(|p| lower.contains(p))
}

/// Valida os dois dígitos verificadores de um CPF de 11 dígitos.
pub fn is_valid_cpf_digits(digits: &str) -> bool {
    let bytes = digits.as_bytes();
    if bytes.len() != 11 || !bytes.iter().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if bytes.iter().all(|&b| b == bytes[0]) {
        return false;
    }
    let d: Vec<u32> = bytes.iter().map(|&b| (b - b'0') as u32).collect();
    let sum1: u32 = (0..9).map(|i| d[i] * (10 - i as u32)).sum();
    let check1 = (sum1 * 10) % 11 % 10;
    if check1 != d[9] {
        return false;
    }
    let sum2: u32 = (0..10).map(|i| d[i] * (11 - i as u32)).sum();
    let check2 = (sum2 * 10) % 11 % 10;
    check2 == d[10]
}

/// Algoritmo de Luhn para validar números candidatos a cartão de crédito.
fn is_valid_luhn(digits: &str) -> bool {
    let bytes = digits.as_bytes();
    if !(13..=19).contains(&bytes.len()) || !bytes.iter().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if bytes.iter().all(|&b| b == bytes[0]) {
        return false;
    }
    let mut sum = 0u32;
    let mut double = false;
    for &b in bytes.iter().rev() {
        let mut n = (b - b'0') as u32;
        if double {
            n *= 2;
            if n > 9 {
                n -= 9;
            }
        }
        sum += n;
        double = !double;
    }
    sum.is_multiple_of(10)
}

struct Patterns {
    pem_block: Regex,
    pem_open: Regex,
    url_credentials: Regex,
    query_secret: Regex,
    known_tokens: Regex,
    auth_header: Regex,
    kv_secret: Regex,
    natural_secret: Regex,
    cpf_formatted: Regex,
    cpf_plain: Regex,
    card_candidate: Regex,
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    PATTERNS.get_or_init(|| Patterns {
        pem_block: Regex::new(
            r"(?s)-----BEGIN [A-Z0-9 ]*(?:PRIVATE KEY|PGP PRIVATE KEY BLOCK)-----.*?-----END [A-Z0-9 ]*(?:PRIVATE KEY|PGP PRIVATE KEY BLOCK)-----",
        )
        .expect("pem_block regex"),
        pem_open: Regex::new(
            r"(?s)-----BEGIN [A-Z0-9 ]*(?:PRIVATE KEY|PGP PRIVATE KEY BLOCK)-----.*",
        )
        .expect("pem_open regex"),
        url_credentials: Regex::new(r"(?i)(https?://)([^/\s:@]{1,128}:[^/\s@]{1,128})@")
            .expect("url_credentials regex"),
        query_secret: Regex::new(
            r#"(?i)([?&](?:api_?key|access_?token|refresh_?token|auth_?token|id_?token|token|secret|client_secret|password|passwd|pwd|key|auth|signature|sig)=)([^&\s"'<>]+)"#,
        )
        .expect("query_secret regex"),
        // Prefixos de alta precisão de provedores de nuvem, IA, git, pagamentos e JWT.
        known_tokens: Regex::new(concat!(
            r"(?:",
            r"\bsk-or-(?:v1-)?[A-Za-z0-9_-]{16,}\b|",
            r"\bsk-ant-[A-Za-z0-9_-]{20,}\b|",
            r"\bsk-(?:proj-|svcacct-|admin-)?[A-Za-z0-9_-]{20,}\b|",
            r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b|",
            r"\bAIza[0-9A-Za-z_-]{30,}\b|",
            r"\b(?:AKIA|ASIA|ABIA|ACCA)[0-9A-Z]{16}\b|",
            r"\bxox[baprs]-[0-9A-Za-z-]{10,}\b|",
            r"\b[rs]k_(?:live|test)_[0-9A-Za-z]{16,}\b|",
            r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b|",
            r"\bBSA[A-Za-z0-9_-]{20,}\b|",
            r"\bhf_[A-Za-z0-9]{20,}\b|",
            r"\bglpat-[A-Za-z0-9_-]{20,}\b|",
            r"\bnpm_[A-Za-z0-9]{20,}\b|",
            r"\bpypi-[A-Za-z0-9_-]{20,}\b|",
            r"\bSG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}\b|",
            r"\bsbp_[0-9a-fA-F]{30,}\b|",
            r"\bsb_secret_[A-Za-z0-9_-]{20,}\b|",
            r"\blin_api_[A-Za-z0-9]{20,}\b|",
            r"\b\d{8,10}:[A-Za-z0-9_-]{35}\b",
            r")",
        ))
        .expect("known_tokens regex"),
        auth_header: Regex::new(r"(?i)\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]{12,}")
            .expect("auth_header regex"),
        // Pares chave=valor, chave: valor, YAML, Markdown e JSON.
        kv_secret: Regex::new(concat!(
            r#"(?im)(["'`*\s]*"#,
            r#"(?:[A-Z0-9_.-]*?(?:api[_-]?key|apikey|secret(?:[_-]?key)?|client[_-]?secret|"#,
            r#"access[_-]?token|refresh[_-]?token|auth[_-]?token|id[_-]?token|bearer[_-]?token|"#,
            r#"session[_-]?token|oauth[_-]?token|token|password|passwd|pwd|passphrase|senha|"#,
            r#"private[_-]?key|signing[_-]?key|encryption[_-]?key|master[_-]?key|webhook[_-]?secret|"#,
            r#"database[_-]?url|connection[_-]?string|aws[_-]?secret[_-]?access[_-]?key|"#,
            r#"chave[_-]?(?:api|secreta|privada|acesso|mestra)|seed[_-]?phrase|"#,
            r#"recovery[_-]?codes?|codigos?[_-]?recuperacao|totp[_-]?secret|otp[_-]?secret|cpf))"#,
            r#"["'`*]*\s*[:=]\s*["'`]?)"#,
            r#"([^\s"'`,;}\]]{4,})"#,
        ))
        .expect("kv_secret regex"),
        // Frases naturais: "meu token é ...", "minha senha é ...", "meu cpf é ...".
        natural_secret: Regex::new(concat!(
            r"(?i)\b((?:meu|minha|o|a)?\s*",
            r"(?:cpf|senha|password|token|api\s*key|chave\s*(?:de\s*api|privada|secreta|de\s*acesso))\s*",
            r"(?:é|eh|e|:|=)\s*)",
            r#"(["'`]?)([^\s"'`,;!?]{5,})(["'`]?)"#,
        ))
        .expect("natural_secret regex"),
        cpf_formatted: Regex::new(r"\b\d{3}\.\d{3}\.\d{3}-\d{2}\b").expect("cpf_formatted regex"),
        cpf_plain: Regex::new(r"\b\d{11}\b").expect("cpf_plain regex"),
        card_candidate: Regex::new(r"\b(?:\d{4}[ -]){3}\d{4}\b").expect("card_candidate regex"),
    })
}

fn is_placeholder(val: &str) -> bool {
    let lower = val.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.starts_with('[')
        || lower.starts_with('<')
        || matches!(
            lower.as_str(),
            "true"
                | "false"
                | "null"
                | "none"
                | "undefined"
                | "vazio"
                | "nenhum"
                | "indisponivel"
                | "indisponível"
                | "example"
                | "exemplo"
                | "changeme"
                | "your_api_key"
                | "your-api-key"
                | "sua_chave"
                | "redacted"
                | "bloqueado"
                | "bloqueada"
        )
}

/// Redige credenciais, chaves, tokens, CPFs e cartões de crédito de um texto.
/// Preserva o restante do texto para que o assistente continue útil sem vazar segredos.
pub fn redact_text(input: &str) -> RedactResult {
    if input.is_empty() {
        return RedactResult {
            text: String::new(),
            redactions: 0,
        };
    }
    let p = patterns();
    let mut text = input.to_owned();
    let mut redactions = 0usize;

    // 1. Blocos de chave privada PEM/PGP (fechados e truncados).
    let next = p
        .pem_block
        .replace_all(&text, |_: &regex::Captures| {
            redactions += 1;
            REDACTED_PRIVATE_KEY
        })
        .into_owned();
    text = next;
    let next = p
        .pem_open
        .replace_all(&text, |_: &regex::Captures| {
            redactions += 1;
            REDACTED_PRIVATE_KEY
        })
        .into_owned();
    text = next;

    // 2. Credenciais embutidas em URLs (https://user:pass@host).
    let next = p
        .url_credentials
        .replace_all(&text, |caps: &regex::Captures| {
            redactions += 1;
            format!("{}{}@", &caps[1], REDACTED_CREDENTIAL)
        })
        .into_owned();
    text = next;

    // 3. Parâmetros de query string com segredos (?api_key=..., &token=...).
    let next = p
        .query_secret
        .replace_all(&text, |caps: &regex::Captures| {
            if is_placeholder(&caps[2]) {
                return caps[0].to_owned();
            }
            redactions += 1;
            format!("{}{}", &caps[1], REDACTED_CREDENTIAL)
        })
        .into_owned();
    text = next;

    // 4. Chaves e tokens com prefixo conhecido (OpenRouter, OpenAI, Anthropic, GitHub, AWS, JWT…).
    let next = p
        .known_tokens
        .replace_all(&text, |_: &regex::Captures| {
            redactions += 1;
            REDACTED_CREDENTIAL
        })
        .into_owned();
    text = next;

    // 5. Cabeçalhos Authorization Bearer / Basic.
    let next = p
        .auth_header
        .replace_all(&text, |caps: &regex::Captures| {
            redactions += 1;
            format!("{} {}", &caps[1], REDACTED_CREDENTIAL)
        })
        .into_owned();
    text = next;

    // 6. Pares chave=valor / chave: valor sensíveis (.env, YAML, Markdown, JSON).
    let next = p
        .kv_secret
        .replace_all(&text, |caps: &regex::Captures| {
            let val = &caps[2];
            if is_placeholder(val) {
                return caps[0].to_owned();
            }
            redactions += 1;
            let prefix_lower = fold_ascii_lower(&caps[1]);
            let tag = if prefix_lower.contains("cpf") {
                REDACTED_CPF
            } else {
                REDACTED_CREDENTIAL
            };
            format!("{}{}", &caps[1], tag)
        })
        .into_owned();
    text = next;

    // 7. Frases naturais com segredo explícito ("meu cpf é ...", "minha senha é ...").
    let next = p
        .natural_secret
        .replace_all(&text, |caps: &regex::Captures| {
            let val = &caps[3];
            if is_placeholder(val) {
                return caps[0].to_owned();
            }
            redactions += 1;
            let prefix_lower = fold_ascii_lower(&caps[1]);
            let tag = if prefix_lower.contains("cpf") {
                REDACTED_CPF
            } else {
                REDACTED_CREDENTIAL
            };
            format!("{}{}{}{}", &caps[1], &caps[2], tag, &caps[4])
        })
        .into_owned();
    text = next;

    // 8. CPF formatado (NNN.NNN.NNN-NN).
    let next = p
        .cpf_formatted
        .replace_all(&text, |_: &regex::Captures| {
            redactions += 1;
            REDACTED_CPF
        })
        .into_owned();
    text = next;

    // 9. CPF de 11 dígitos corridos com dígitos verificadores válidos.
    let next = p
        .cpf_plain
        .replace_all(&text, |caps: &regex::Captures| {
            let candidate = &caps[0];
            if is_valid_cpf_digits(candidate) {
                redactions += 1;
                REDACTED_CPF.to_owned()
            } else {
                candidate.to_owned()
            }
        })
        .into_owned();
    text = next;

    // 10. Número de cartão de crédito (16 dígitos agrupados com Luhn válido).
    let next = p
        .card_candidate
        .replace_all(&text, |caps: &regex::Captures| {
            let raw = &caps[0];
            let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
            if is_valid_luhn(&digits) {
                redactions += 1;
                REDACTED_CARD.to_owned()
            } else {
                raw.to_owned()
            }
        })
        .into_owned();
    text = next;

    RedactResult { text, redactions }
}

/// Atalho que verifica se o texto contém algum dado sensível.
pub fn contains_sensitive(input: &str) -> bool {
    redact_text(input).redactions > 0
}

fn sanitize_value_in_place(val: &mut Value, redactions: &mut usize) {
    match val {
        Value::String(s) => {
            // Preserva data URLs de imagem (já filtradas antes da captura).
            if s.starts_with("data:image/") {
                return;
            }
            let res = redact_text(s);
            if res.redactions > 0 {
                *s = res.text;
                *redactions += res.redactions;
            }
        }
        Value::Array(items) => {
            for item in items {
                sanitize_value_in_place(item, redactions);
            }
        }
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                // Não altera chaves de metadados estruturais do protocolo OpenRouter.
                if matches!(
                    k.as_str(),
                    "role" | "type" | "id" | "tool_call_id" | "model"
                ) {
                    continue;
                }
                sanitize_value_in_place(v, redactions);
            }
        }
        _ => {}
    }
}

/// Barreira obrigatória de saída: sanitiza todas as mensagens de um payload
/// OpenRouter (`body["messages"]`) antes de qualquer requisição HTTP sair.
pub fn sanitize_llm_body(body: &Value) -> (Value, usize) {
    let mut clean = body.clone();
    let mut redactions = 0usize;
    if let Some(messages) = clean.get_mut("messages") {
        sanitize_value_in_place(messages, &mut redactions);
    }
    (clean, redactions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn blocks_sensitive_paths_and_extensions() {
        for blocked in [
            "Privado/Senhas.md",
            "senhas.md",
            "Credenciais/aws.md",
            "Minhas Chaves/api.md",
            "api-key.md",
            "api_keys.md",
            "tokens.md",
            "CPF.md",
            "Documentos Pessoais/rg.md",
            "Segredos/prod.md",
            "recovery-codes.md",
            "2fa/backup.md",
            ".env",
            ".env.local",
            "config/prod.env",
            "ssh/id_rsa",
            "certs/server.pem",
            "wallet/seed-phrase.md",
            "Chave Privada.md",
            "bancos/cartao.md",
        ] {
            assert!(
                is_sensitive_path(blocked),
                "{blocked} deveria ser bloqueado"
            );
        }

        for allowed in [
            "Backup.md",
            "Projetos/Pulse.md",
            "Receita de Bolo.md",
            "SEO/Palavras-chave.md",
            "Estudos/Palavra-chave em Rust.md",
            "Jogos/Elden Ring.md",
        ] {
            assert!(
                !is_sensitive_path(allowed),
                "{allowed} não deveria ser bloqueado"
            );
        }
    }

    #[test]
    fn detects_sensitive_frontmatter() {
        assert!(has_sensitive_frontmatter(
            "---\nsensitive: true\n---\nTexto"
        ));
        assert!(has_sensitive_frontmatter("---\nprivate: true\n---\nTexto"));
        assert!(has_sensitive_frontmatter(
            "---\ntags: [pessoal, senhas]\n---\nTexto"
        ));
        assert!(has_sensitive_frontmatter(
            "---\ntags:\n  - credenciais\n---\nTexto"
        ));
        assert!(!has_sensitive_frontmatter(
            "---\ntags: [estudos, rust]\n---\nTexto normal"
        ));
        assert!(!has_sensitive_frontmatter("Sem frontmatter"));
    }

    #[test]
    fn blocks_sensitive_window_titles() {
        assert!(is_sensitive_window_title("Bitwarden — Cofre"));
        assert!(is_sensitive_window_title("1Password"));
        assert!(is_sensitive_window_title(".env — Visual Studio Code"));
        assert!(is_sensitive_window_title("Gerenciador de Credenciais"));
        assert!(is_sensitive_window_title("Nubank - Internet Banking"));
        assert!(!is_sensitive_window_title("Elden Ring"));
        assert!(!is_sensitive_window_title("Pulse — Visão geral"));
        assert!(!is_sensitive_window_title(
            "src/App.tsx — Visual Studio Code"
        ));
    }

    #[test]
    fn redacts_cpf_formatted_and_valid_plain() {
        let r = redact_text("Meu CPF é 123.456.789-00 e o outro 52998224725.");
        assert!(r.redactions >= 2);
        assert!(!r.text.contains("123.456.789-00"));
        assert!(!r.text.contains("52998224725"));
        assert!(r.text.contains(REDACTED_CPF));

        // 11 dígitos que não são CPF válido nem têm rótulo CPF permanecem.
        let non_cpf = redact_text("ID do pedido: 12345678900");
        assert_eq!(non_cpf.redactions, 0);
        assert!(non_cpf.text.contains("12345678900"));
    }

    #[test]
    fn redacts_known_api_keys_tokens_and_pem() {
        let fake_or = concat!("sk", "-or-v1-", "1234567890abcdef1234567890abcdef");
        let fake_oai = concat!("sk", "-proj-", "ABCDEFGHIJKLMNOPQRSTUVWXYZ123456");
        let fake_gh = concat!("ghp", "_", "1234567890abcdef1234567890abcdef1234");
        let fake_aws = concat!("AKIA", "IOSFODNN7EXAMPLE");
        let fake_jwt = concat!(
            "eyJ",
            "hbGciOiJIUzI1NiJ9.",
            "eyJ",
            "zdWIiOiIxMjM0NTY3ODkwIn0.",
            "dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"
        );
        let fake_url = concat!(
            "https://",
            "admin",
            ":",
            "supersecret",
            "@db.example.com/app"
        );
        let fake_pem_begin = concat!("-----BEGIN ", "RSA PRIVATE KEY-----");
        let fake_pem_end = concat!("-----END ", "RSA PRIVATE KEY-----");

        let sample = format!(
            "OpenRouter: {fake_or}\n\
OpenAI: {fake_oai}\n\
GitHub: {fake_gh}\n\
AWS: {fake_aws}\n\
JWT: {fake_jwt}\n\
Header: Bearer mySuperSecretBearerToken123456\n\
URL: {fake_url}\n\
Query: https://api.example.com/v1?api_key=abc123456789&page=2\n\
{fake_pem_begin}\n\
MIIEpAIBAAKCAQEA1234567890\n\
{fake_pem_end}"
        );

        let r = redact_text(&sample);
        assert!(r.redactions >= 9);
        assert!(!r.text.contains(fake_or));
        assert!(!r.text.contains(fake_oai));
        assert!(!r.text.contains(fake_gh));
        assert!(!r.text.contains(fake_aws));
        assert!(!r.text.contains(fake_jwt));
        assert!(!r.text.contains("mySuperSecretBearerToken123456"));
        assert!(!r.text.contains("supersecret"));
        assert!(!r.text.contains("abc123456789"));
        assert!(!r.text.contains("MIIEpAIBAAKCAQEA1234567890"));
        assert!(r.text.contains("page=2"));
        assert!(r.text.contains(REDACTED_PRIVATE_KEY));
    }

    #[test]
    fn redacts_key_value_and_natural_language_secrets() {
        let env_text = "DATABASE_URL=postgres://user:pass@host/db\nAPI_KEY=meu_segredo_super_longo\nSENHA: minhaSenha123\n";
        let r = redact_text(env_text);
        assert!(r.redactions >= 3);
        assert!(!r.text.contains("meu_segredo_super_longo"));
        assert!(!r.text.contains("minhaSenha123"));
        assert!(!r.text.contains("user:pass"));

        let natural = "Oi Pulse, minha senha é Segredo99 e meu token é tok_abc987654321";
        let r2 = redact_text(natural);
        assert!(r2.redactions >= 2);
        assert!(!r2.text.contains("Segredo99"));
        assert!(!r2.text.contains("tok_abc987654321"));
    }

    #[test]
    fn does_not_break_normal_portuguese_text() {
        let normal = "Como faço backup do Pulse versão 1.7.1? A palavra-chave é desempenho e o token do jogo custa 50 moedas.";
        let r = redact_text(normal);
        assert_eq!(r.redactions, 0);
        assert_eq!(r.text, normal);
    }

    #[test]
    fn sanitizes_llm_payload_preserving_images() {
        let fake_or = concat!("sk", "-or-v1-", "abcdef1234567890abcdef");
        let body = json!({
            "model": "anthropic/claude-haiku-5.5",
            "messages": [
                {"role": "system", "content": "Sistema normal"},
                {"role": "user", "content": [
                    {"type": "text", "text": format!("Meu CPF é 123.456.789-00 e chave {fake_or}")},
                    {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,/9j/4AAQSkZJRg=="}}
                ]},
                {"role": "tool", "tool_call_id": "call_1", "content": "password=segredo123"}
            ]
        });
        let (clean, count) = sanitize_llm_body(&body);
        assert!(count >= 3);
        let serialized = clean.to_string();
        assert!(!serialized.contains("123.456.789-00"));
        assert!(!serialized.contains(fake_or));
        assert!(!serialized.contains("segredo123"));
        assert!(serialized.contains("data:image/jpeg;base64,/9j/4AAQSkZJRg=="));
    }
}
