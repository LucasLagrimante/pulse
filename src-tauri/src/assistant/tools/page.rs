//! Tool `ler_pagina`: baixa uma página pública da web e devolve o texto
//! (sem HTML) para o modelo ler o conteúdo de verdade, não só o link.
//!
//! Salvaguardas: só http(s), nunca endereço local/privado (nem por DNS ou
//! redirecionamento), até 1,5 MB, 12 s, e no máximo `MAX_CHARS` de texto.

use super::super::secrets;
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::time::Duration;

const MAX_BYTES: u64 = 1_500_000;
const MAX_CHARS: usize = 6_000;

/// IP que nunca pode ser alvo (rede local, loopback, link-local, etc.).
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1])) // CGNAT
                || o[0] >= 224
        }
        IpAddr::V6(v6) => {
            let seg = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || (seg[0] & 0xfe00) == 0xfc00 // ULA
                || (seg[0] & 0xffc0) == 0xfe80 // link-local
                || v6.to_ipv4_mapped().is_some_and(|v4| is_blocked_ip(IpAddr::V4(v4)))
        }
    }
}

/// Valida a URL antes de qualquer conexão (esquema, host e IPs resolvidos).
pub fn check_url(url: &reqwest::Url) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Só páginas http(s).".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("URLs com credenciais embutidas não são permitidas.".into());
    }
    let host = url
        .host_str()
        .ok_or("URL sem endereço.")?
        .to_ascii_lowercase();
    if host == "localhost"
        || host.ends_with(".local")
        || host.ends_with(".lan")
        || host.ends_with(".internal")
    {
        return Err("Endereço local não é permitido.".into());
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        return if is_blocked_ip(ip) {
            Err("Endereço de rede local não é permitido.".into())
        } else {
            Ok(())
        };
    }
    if !host.contains('.') {
        return Err("Endereço local não é permitido.".into());
    }
    let port = url.port_or_known_default().unwrap_or(443);
    let addrs: Vec<_> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|_| "Não encontrei esse site.".to_owned())?
        .collect();
    if addrs.is_empty() || addrs.iter().any(|a| is_blocked_ip(a.ip())) {
        return Err("Endereço de rede local não é permitido.".into());
    }
    Ok(())
}

fn decode_entities(text: &str) -> String {
    text.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

/// Remove um bloco `<tag ...> ... </tag>` inteiro (sem diferenciar caixa).
fn strip_blocks(html: &str, tag: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(html.len());
    let mut pos = 0;
    while let Some(start) = lower[pos..].find(&open).map(|i| i + pos) {
        out.push_str(&html[pos..start]);
        match lower[start..].find(&close) {
            Some(end) => pos = start + end + close.len(),
            None => {
                pos = html.len();
                break;
            }
        }
    }
    if pos < html.len() {
        out.push_str(&html[pos..]);
    }
    out
}

/// HTML → texto corrido legível (título primeiro, sem scripts/estilos).
pub fn html_to_text(html: &str) -> String {
    let mut cleaned = html.to_owned();
    for tag in [
        "script", "style", "noscript", "svg", "head", "nav", "footer", "form",
    ] {
        cleaned = strip_blocks(&cleaned, tag);
    }
    let title = {
        let lower = html.to_ascii_lowercase();
        lower
            .find("<title")
            .and_then(|s| lower[s..].find('>').map(|e| s + e + 1))
            .and_then(|s| {
                lower[s..]
                    .find("</title>")
                    .map(|e| html[s..s + e].trim().to_owned())
            })
            .unwrap_or_default()
    };
    let mut text = String::with_capacity(cleaned.len() / 2);
    let mut in_tag = false;
    let mut tag_name = String::new();
    for ch in cleaned.chars() {
        match ch {
            '<' => {
                in_tag = true;
                tag_name.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let name = tag_name.trim_start_matches('/').to_ascii_lowercase();
                if matches!(
                    name.as_str(),
                    "p" | "br"
                        | "div"
                        | "li"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "tr"
                        | "section"
                        | "article"
                ) {
                    text.push('\n');
                }
            }
            _ if in_tag => {
                if !ch.is_whitespace() && tag_name.len() < 12 {
                    tag_name.push(ch);
                } else if ch.is_whitespace() {
                    tag_name.push(' ');
                }
                if let Some(i) = tag_name.find(' ') {
                    tag_name.truncate(i);
                }
            }
            _ => text.push(ch),
        }
    }
    let text = decode_entities(&text);
    let lines: Vec<String> = text
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| l.chars().count() > 1)
        .collect();
    let body = lines.join("\n");
    let title = decode_entities(&title);
    if title.is_empty() {
        body
    } else {
        format!("{title}\n\n{body}")
    }
}

fn truncate(text: &str) -> (String, bool) {
    if text.chars().count() <= MAX_CHARS {
        return (text.to_owned(), false);
    }
    (text.chars().take(MAX_CHARS).collect(), true)
}

/// Baixa a página e devolve (texto, truncado).
pub fn read_page(raw_url: &str) -> Result<(String, bool), String> {
    let url = reqwest::Url::parse(raw_url.trim()).map_err(|_| "URL inválida.".to_owned())?;
    check_url(&url)?;
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(12))
        // Cada salto do redirecionamento passa pela mesma validação.
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 4 {
                attempt.error("redirecionamentos demais")
            } else if check_url(attempt.url()).is_err() {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) PulseAssistant")
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .header("Accept", "text/html,text/plain;q=0.9")
        .header("Accept-Language", "pt-BR,pt;q=0.9,en;q=0.7")
        .send()
        .map_err(|_| "Não consegui abrir a página.".to_owned())?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("A página respondeu HTTP {status}."));
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_html = content_type.contains("html");
    if !(is_html || content_type.starts_with("text/") || content_type.is_empty()) {
        return Err("A página não é texto (PDF, imagem ou arquivo).".into());
    }
    let mut bytes = Vec::new();
    resp.take(MAX_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|_| "Falha ao ler a página.".to_owned())?;
    let raw = String::from_utf8_lossy(&bytes);
    let text = if is_html || raw.trim_start().starts_with('<') {
        html_to_text(&raw)
    } else {
        raw.into_owned()
    };
    let text = secrets::redact_text(&text).text;
    if text.trim().is_empty() {
        return Err("A página não tem texto legível (provavelmente depende de JavaScript).".into());
    }
    Ok(truncate(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_local_and_private_targets() {
        for raw in [
            "http://localhost:3000/x",
            "http://127.0.0.1/",
            "http://192.168.0.1/admin",
            "http://10.1.2.3/",
            "http://[::1]/",
            "http://169.254.169.254/latest/meta-data",
            "file:///C:/Windows/win.ini",
            "http://impressora/",
            "http://nas.local/",
        ] {
            let url = reqwest::Url::parse(raw).unwrap();
            assert!(check_url(&url).is_err(), "{raw} deveria ser bloqueado");
        }
        assert!(!is_blocked_ip("8.8.8.8".parse().unwrap()));
        assert!(is_blocked_ip("100.64.0.1".parse().unwrap()));
        assert!(is_blocked_ip("::ffff:192.168.1.1".parse().unwrap()));
    }

    #[test]
    fn html_becomes_readable_text() {
        let html = "<html><head><title>Guia &amp; Dicas</title><style>p{}</style></head>\
            <body><nav>menu</nav><script>alert(1)</script><h1>Missão</h1>\
            <p>Vá até a <b>sala 3</b>&nbsp;e fale com o NPC.</p><ul><li>Passo 1</li><li>Passo 2</li></ul></body></html>";
        let text = html_to_text(html);
        assert!(text.starts_with("Guia & Dicas"));
        assert!(text.contains("Vá até a sala 3 e fale com o NPC."));
        assert!(text.contains("Passo 1\nPasso 2"));
        assert!(!text.contains("alert"));
        assert!(!text.contains("menu"));
    }

    #[test]
    fn long_text_is_truncated() {
        let (t, cut) = truncate(&"a".repeat(MAX_CHARS + 10));
        assert!(cut);
        assert_eq!(t.chars().count(), MAX_CHARS);
    }
}
