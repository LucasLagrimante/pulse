//! Divide notas Markdown em trechos para o índice.
//!
//! Cada trecho fica sob o cabeçalho mais próximo, com cerca de `TARGET`
//! caracteres e um parágrafo de sobreposição com o anterior. O frontmatter
//! YAML é removido (vira só o título, se houver).

pub const TARGET: usize = 800;
pub const HARD_MAX: usize = 1_600;

#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub heading: String,
    pub text: String,
}

/// Remove o bloco `---` inicial (frontmatter) e devolve o corpo.
pub fn strip_frontmatter(text: &str) -> &str {
    let t = text.trim_start_matches('\u{feff}');
    if let Some(rest) = t
        .strip_prefix("---\n")
        .or_else(|| t.strip_prefix("---\r\n"))
    {
        for marker in ["\n---\n", "\n---\r\n", "\r\n---\r\n"] {
            if let Some(end) = rest.find(marker) {
                return &rest[end + marker.len()..];
            }
        }
        // Nota só com frontmatter.
        if rest.ends_with("\n---") || rest.ends_with("\r\n---") {
            return "";
        }
    }
    t
}

fn heading_text(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
        Some(trimmed[hashes..].trim().to_owned())
    } else {
        None
    }
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

/// Corta um parágrafo gigante em pedaços de até `HARD_MAX` caracteres.
fn split_long(p: &str) -> Vec<String> {
    if char_len(p) <= HARD_MAX {
        return vec![p.to_owned()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    for word in p.split_whitespace() {
        if char_len(&current) + char_len(word) + 1 > HARD_MAX && !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

pub fn chunk_markdown(title: &str, text: &str) -> Vec<Chunk> {
    let body = strip_frontmatter(text).replace("\r\n", "\n");
    // Seções por cabeçalho.
    let mut sections: Vec<(String, Vec<String>)> = vec![(title.to_owned(), Vec::new())];
    let mut para = String::new();
    let mut in_code = false;
    let flush = |para: &mut String, sections: &mut Vec<(String, Vec<String>)>| {
        let p = para.trim();
        if !p.is_empty() {
            if let Some(section) = sections.last_mut() {
                for piece in split_long(p) {
                    section.1.push(piece);
                }
            }
        }
        para.clear();
    };
    for line in body.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        }
        if !in_code {
            if let Some(h) = heading_text(line) {
                flush(&mut para, &mut sections);
                let heading = if h.is_empty() { title.to_owned() } else { h };
                sections.push((heading, Vec::new()));
                continue;
            }
            if line.trim().is_empty() {
                flush(&mut para, &mut sections);
                continue;
            }
        }
        if !para.is_empty() {
            para.push('\n');
        }
        para.push_str(line);
    }
    flush(&mut para, &mut sections);

    let mut chunks = Vec::new();
    for (heading, paragraphs) in sections {
        if paragraphs.is_empty() {
            continue;
        }
        let mut current: Vec<String> = Vec::new();
        let mut size = 0;
        for p in paragraphs {
            let len = char_len(&p);
            if size + len > TARGET && !current.is_empty() {
                chunks.push(Chunk {
                    heading: heading.clone(),
                    text: current.join("\n\n"),
                });
                // Sobreposição: o último parágrafo abre o próximo trecho.
                let last = current.pop().unwrap_or_default();
                size = if char_len(&last) + len <= HARD_MAX {
                    let l = char_len(&last);
                    current = vec![last];
                    l
                } else {
                    current.clear();
                    0
                };
            }
            size += len;
            current.push(p);
        }
        if !current.is_empty() {
            chunks.push(Chunk {
                heading: heading.clone(),
                text: current.join("\n\n"),
            });
        }
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_frontmatter() {
        assert_eq!(strip_frontmatter("---\ntags: [a]\n---\nCorpo"), "Corpo");
        assert_eq!(strip_frontmatter("Sem frontmatter"), "Sem frontmatter");
    }

    #[test]
    fn chunks_follow_headings() {
        let md = "---\nx: 1\n---\nIntro curta.\n\n# Instalação\nPasso um.\n\nPasso dois.\n\n## Uso\nRode o app.";
        let c = chunk_markdown("Manual", md);
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].heading, "Manual");
        assert_eq!(c[0].text, "Intro curta.");
        assert_eq!(c[1].heading, "Instalação");
        assert_eq!(c[1].text, "Passo um.\n\nPasso dois.");
        assert_eq!(c[2].heading, "Uso");
    }

    #[test]
    fn hash_inside_code_block_is_not_heading() {
        let md = "# Script\n```bash\n# comentário\necho oi\n```";
        let c = chunk_markdown("T", md);
        assert_eq!(c.len(), 1);
        assert!(c[0].text.contains("# comentário"));
    }

    #[test]
    fn long_sections_split_with_overlap() {
        let para = "palavra ".repeat(60); // ~480 chars
        let md = format!("# Longo\n{p}\n\n{p}\n\n{p}", p = para.trim());
        let c = chunk_markdown("T", &md);
        assert!(c.len() >= 2);
        for chunk in &c {
            assert!(char_len(&chunk.text) <= HARD_MAX);
        }
        // O último parágrafo de um trecho reaparece no seguinte.
        let last_of_first = c[0].text.split("\n\n").last().unwrap();
        assert!(c[1].text.starts_with(last_of_first));
    }

    #[test]
    fn empty_document_yields_no_chunk_and_never_panics() {
        for md in ["", "\n\n  \n", "\n\t\n"] {
            assert!(
                chunk_markdown("", md).is_empty(),
                "entrada {md:?} inventou trecho sem título"
            );
            assert!(
                chunk_markdown("Manual", md).is_empty(),
                "entrada {md:?} inventou trecho com título"
            );
        }
        // Documento patológico não pode devolver trecho vazio: o texto é o que
        // indexa a busca, e um trecho em branco só ocupa espaço.
        for md in ["```\n", "$", "#\n", "\u{0}", "---\n---\n"] {
            assert!(chunk_markdown("T", md)
                .iter()
                .all(|c| !c.text.trim().is_empty()));
        }
    }

    #[test]
    fn giant_paragraph_is_split() {
        let md = "x ".repeat(3_000);
        let c = chunk_markdown("T", &md);
        assert!(c.len() >= 3);
        assert!(c.iter().all(|ch| char_len(&ch.text) <= HARD_MAX));
    }
}
