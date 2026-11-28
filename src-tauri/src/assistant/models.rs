//! Catálogo e download dos modelos locais do assistente.
//!
//! Cada arquivo tem SHA-256 fixado aqui: o download só é aceito se o hash bater.
//! Nada é baixado sem o usuário pedir (botão "Baixar" no Pulse Assistente), e o
//! download não envia dados do usuário — é um GET público em GitHub/Hugging Face.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelKind {
    Vad,
    Stt,
    Tts,
    Embed,
}

pub struct RemoteFile {
    pub url: &'static str,
    /// Nome do arquivo no destino (para arquivos soltos).
    pub name: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

pub struct ModelSpec {
    pub id: &'static str,
    pub kind: ModelKind,
    pub label: &'static str,
    pub description: &'static str,
    /// Arquivo `.tar.bz2` (um único item) ou arquivos soltos.
    pub archive: bool,
    /// Pasta de topo dentro do `.tar.bz2`.
    pub archive_root: &'static str,
    pub files: &'static [RemoteFile],
}

impl ModelSpec {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }
}

pub static CATALOG: &[ModelSpec] = &[
    ModelSpec {
        id: "silero-vad",
        kind: ModelKind::Vad,
        label: "Silero VAD",
        description: "Detecta início e fim da fala (0,6 MB).",
        archive: false,
        archive_root: "",
        files: &[RemoteFile {
            url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx",
            name: "silero_vad.onnx",
            sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
            bytes: 643_854,
        }],
    },
    ModelSpec {
        id: "parakeet-ultra-int8",
        kind: ModelKind::Stt,
        label: "Parakeet Ultra (int8)",
        description: "Pós-treino do Parakeet v3 pela Moondream: menos erros em português \
            (4,2% no FLEURS). Mesmo motor, roda na CPU (670 MB).",
        archive: false,
        archive_root: "",
        files: &[
            RemoteFile {
                url: "https://huggingface.co/leogaudin/sherpa-onnx-nemo-parakeet-ultra-int8/resolve/f7bc472677ff70be95cdb0ef9df509fee6f5ec0b/encoder.int8.onnx",
                name: "encoder.int8.onnx",
                sha256: "8bd3b8dc07056def6dfd19910e9f90c9e1a4e7e20901f58bdfe2a570a8081a2a",
                bytes: 652_282_340,
            },
            RemoteFile {
                url: "https://huggingface.co/leogaudin/sherpa-onnx-nemo-parakeet-ultra-int8/resolve/f7bc472677ff70be95cdb0ef9df509fee6f5ec0b/decoder.int8.onnx",
                name: "decoder.int8.onnx",
                sha256: "94373c6405c8149d1c9d1e9862514e0e3e88dab1c7de18fac9d5df9c6ba5efdd",
                bytes: 11_845_275,
            },
            RemoteFile {
                url: "https://huggingface.co/leogaudin/sherpa-onnx-nemo-parakeet-ultra-int8/resolve/f7bc472677ff70be95cdb0ef9df509fee6f5ec0b/joiner.int8.onnx",
                name: "joiner.int8.onnx",
                sha256: "8a71aaccfdba3d451775507a889afd2257d2e754463fd81095a8c8f290f924c2",
                bytes: 6_355_277,
            },
            RemoteFile {
                url: "https://huggingface.co/leogaudin/sherpa-onnx-nemo-parakeet-ultra-int8/resolve/f7bc472677ff70be95cdb0ef9df509fee6f5ec0b/tokens.txt",
                name: "tokens.txt",
                sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
                bytes: 93_939,
            },
        ],
    },
    ModelSpec {
        id: "parakeet-ultra-fp32",
        kind: ModelKind::Stt,
        label: "Parakeet Ultra (precisão total)",
        description: "Mesmo Parakeet Ultra sem compressão: erra menos que o int8, \
            pede ~3 GB de RAM e CPU de 8+ núcleos (2,5 GB).",
        archive: false,
        archive_root: "",
        files: &[
            RemoteFile {
                url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-ultra/resolve/498006306bf134c16efde32386d42a9ee96005c9/encoder.onnx",
                name: "encoder.onnx",
                sha256: "609ff3ce430c94f7404e31ef6f6c0704fc190c03af1542fc53121332c05b3ae2",
                bytes: 41_838_396,
            },
            RemoteFile {
                url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-ultra/resolve/498006306bf134c16efde32386d42a9ee96005c9/encoder.weights",
                name: "encoder.weights",
                sha256: "1209bc92c87a2f596767ae080aec04702d94a2a41eaba4cee5a89f69a9c22c12",
                bytes: 2_435_420_160,
            },
            RemoteFile {
                url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-ultra/resolve/498006306bf134c16efde32386d42a9ee96005c9/decoder.onnx",
                name: "decoder.onnx",
                sha256: "b35bd094acefa4071a1eabe8680977429c30e9bfe4b3feb064a1fa880413852c",
                bytes: 47_233_744,
            },
            RemoteFile {
                url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-ultra/resolve/498006306bf134c16efde32386d42a9ee96005c9/joiner.onnx",
                name: "joiner.onnx",
                sha256: "bc237a184a0cb925cf34e4e6b8f50dbe186c72a2fdf66d0b2ff7f72221ddcbce",
                bytes: 25_286_331,
            },
            RemoteFile {
                url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-ultra/resolve/498006306bf134c16efde32386d42a9ee96005c9/tokens.txt",
                name: "tokens.txt",
                sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
                bytes: 93_939,
            },
        ],
    },
    ModelSpec {
        id: "whisper-turbo",
        kind: ModelKind::Stt,
        label: "Whisper Turbo (idioma fixo)",
        description: "Whisper large-v3-turbo da OpenAI: aceita forçar o português, o que \
            evita trocar palavras curtas por inglês. Mais lento que o Parakeet na CPU (564 MB).",
        archive: true,
        archive_root: "sherpa-onnx-whisper-turbo",
        files: &[RemoteFile {
            url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-whisper-turbo.tar.bz2",
            name: "",
            sha256: "b11acbbcd660b44a8e0df33724feb5aaa709cf65668f2823d59f656312544f22",
            bytes: 563_790_207,
        }],
    },
    ModelSpec {
        id: "supertonic-3",
        kind: ModelKind::Tts,
        label: "Supertonic 3",
        description: "Voz neural recente (2026), 10 vozes, a mais natural que roda na CPU (129 MB).",
        archive: true,
        archive_root: "sherpa-onnx-supertonic-3-tts-int8-2026-05-11",
        files: &[RemoteFile {
            url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/sherpa-onnx-supertonic-3-tts-int8-2026-05-11.tar.bz2",
            name: "",
            sha256: "82fa96f91c4ef8abaae3a14a3f4153facf88bed821d1f7331cec2700f432c427",
            bytes: 128_774_318,
        }],
    },
    ModelSpec {
        id: "kokoro-int8",
        kind: ModelKind::Tts,
        label: "Kokoro (pt-BR)",
        description: "Kokoro 82M com as vozes brasileiras Dora, Alex e Santa (132 MB).",
        archive: true,
        archive_root: "kokoro-int8-multi-lang-v1_0",
        files: &[RemoteFile {
            url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/kokoro-int8-multi-lang-v1_0.tar.bz2",
            name: "",
            sha256: "72c347230107ef8a31098ec4d468a605244beef5f1ed00db97efa13518800653",
            bytes: 132_353_410,
        }],
    },
    ModelSpec {
        id: "blink-multilingual-int8",
        kind: ModelKind::Embed,
        label: "Blink multilíngue 64M (int8)",
        description: "Embeddings estáticos para a busca semântica no vault (72 MB).",
        archive: false,
        archive_root: "",
        files: &[
            RemoteFile {
                url: "https://huggingface.co/minishlab/blink-multilingual-64M-int8/resolve/de97a396996d93b039aa48463ab34f5459657529/model.safetensors",
                name: "model.safetensors",
                sha256: "728507cfe6788644c6186c18d883c3804468cd14fa317d938a596c12b34df88d",
                bytes: 64_000_000,
            },
            RemoteFile {
                url: "https://huggingface.co/minishlab/blink-multilingual-64M-int8/resolve/de97a396996d93b039aa48463ab34f5459657529/tokenizer.json",
                name: "tokenizer.json",
                sha256: "5aaf584e194ef973233f483a720bfd9b2d8298690c6958bdded99bc2e3b4c4a2",
                bytes: 7_417_320,
            },
            RemoteFile {
                url: "https://huggingface.co/minishlab/blink-multilingual-64M-int8/resolve/de97a396996d93b039aa48463ab34f5459657529/config.json",
                name: "config.json",
                sha256: "07b3e49b8367ff035905f8aafeddbcdaad03199e56611158ba1fc68f619f5387",
                bytes: 84,
            },
        ],
    },
];

pub fn find(id: &str) -> Option<&'static ModelSpec> {
    CATALOG.iter().find(|m| m.id == id)
}

pub fn models_root() -> PathBuf {
    crate::storage::paths::pulse_local_dir()
        .join("assistant")
        .join("models")
}

/// Pasta final do modelo (arquivos soltos ou conteúdo do `.tar.bz2`).
pub fn model_dir(spec: &ModelSpec) -> PathBuf {
    models_root().join(spec.id)
}

const MARKER: &str = ".pulse-verified";

pub fn is_installed(spec: &ModelSpec) -> bool {
    let marker = model_dir(spec).join(MARKER);
    fs::read_to_string(marker)
        .map(|content| {
            spec.files
                .iter()
                .all(|f| content.lines().any(|l| l.trim() == f.sha256))
        })
        .unwrap_or(false)
}

/// Caminho que o processo de voz recebe para cada tipo de modelo.
pub fn host_path(spec: &ModelSpec) -> Option<String> {
    if !is_installed(spec) {
        return None;
    }
    let dir = model_dir(spec);
    let path = match spec.kind {
        ModelKind::Vad => dir.join(spec.files[0].name),
        _ => dir,
    };
    Some(path.to_string_lossy().into_owned())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub id: String,
    pub downloaded: u64,
    pub total: u64,
    pub stage: String,
}

fn http() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        // Download grande em conexão lenta: sem teto total, só ociosidade.
        .timeout(None)
        .user_agent("Pulse")
        .build()
        .map_err(|e| format!("Cliente HTTP indisponível: {e}"))
}

/// Baixa um arquivo para `dest`, calculando o SHA-256 em fluxo.
fn fetch_verified(
    client: &reqwest::blocking::Client,
    file: &RemoteFile,
    dest: &Path,
    progress: &mut dyn FnMut(u64),
) -> Result<(), String> {
    let mut resp = client
        .get(file.url)
        .send()
        .map_err(|e| format!("Falha ao baixar: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Servidor respondeu HTTP {}",
            resp.status().as_u16()
        ));
    }
    let part = dest.with_extension("part");
    let mut out = fs::File::create(&part).map_err(|e| format!("Falha ao gravar: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done: u64 = 0;
    loop {
        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("Download interrompido: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| format!("Falha ao gravar: {e}"))?;
        done += n as u64;
        progress(done);
    }
    drop(out);
    let got = hex(&hasher.finalize());
    if got != file.sha256 {
        let _ = fs::remove_file(&part);
        return Err(format!(
            "SHA-256 não confere (esperado {}…, obtido {}…). Arquivo descartado.",
            &file.sha256[..12],
            &got[..12]
        ));
    }
    fs::rename(&part, dest).map_err(|e| format!("Falha ao mover o arquivo: {e}"))
}

/// Baixa, verifica e instala um modelo. Bloqueante: chamar em `spawn_blocking`.
pub fn install(spec: &ModelSpec, progress: &mut dyn FnMut(DownloadProgress)) -> Result<(), String> {
    let client = http()?;
    let root = models_root();
    fs::create_dir_all(&root).map_err(|e| format!("Falha ao criar pasta de modelos: {e}"))?;
    let staging = root.join(format!(".{}.staging", spec.id));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;

    let total = spec.total_bytes();
    let mut base: u64 = 0;
    for file in spec.files {
        let target = if spec.archive {
            staging.join("download.tar.bz2")
        } else {
            staging.join(file.name)
        };
        let id = spec.id.to_owned();
        fetch_verified(&client, file, &target, &mut |done| {
            progress(DownloadProgress {
                id: id.clone(),
                downloaded: base + done,
                total,
                stage: "download".into(),
            })
        })?;
        base += file.bytes;
        if spec.archive {
            progress(DownloadProgress {
                id: spec.id.to_owned(),
                downloaded: total,
                total,
                stage: "extract".into(),
            });
            let reader = fs::File::open(&target).map_err(|e| e.to_string())?;
            let decoder = bzip2::read::BzDecoder::new(std::io::BufReader::new(reader));
            let mut archive = tar::Archive::new(decoder);
            // `unpack` do crate tar recusa caminhos absolutos e `..`.
            archive
                .unpack(&staging)
                .map_err(|e| format!("Falha ao extrair: {e}"))?;
            let _ = fs::remove_file(&target);
        }
    }

    // Conteúdo final: a pasta raiz do arquivo ou os arquivos soltos.
    let content = if spec.archive {
        staging.join(spec.archive_root)
    } else {
        staging.clone()
    };
    if !content.is_dir() {
        let _ = fs::remove_dir_all(&staging);
        return Err("O pacote baixado não tem a estrutura esperada.".into());
    }
    let marker: String = spec
        .files
        .iter()
        .map(|f| format!("{}\n", f.sha256))
        .collect();
    fs::write(content.join(MARKER), marker).map_err(|e| e.to_string())?;

    let final_dir = model_dir(spec);
    let _ = fs::remove_dir_all(&final_dir);
    fs::rename(&content, &final_dir).map_err(|e| format!("Falha ao instalar o modelo: {e}"))?;
    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

/// Remove um modelo instalado (só dentro da pasta de modelos do Pulse).
/// Modelos que saíram do catálogo (vozes Piper robóticas e o Parakeet v3,
/// superado pelo Ultra). A pasta deles é apagada para devolver o espaço.
pub const RETIRED: &[&str] = &["piper-faber", "piper-dii", "piper-miro", "parakeet-v3-int8"];

/// Apaga as pastas de modelos aposentados (só dentro da pasta de modelos).
pub fn prune_retired() -> usize {
    let root = models_root();
    RETIRED
        .iter()
        .map(|id| root.join(id))
        .filter(|dir| dir.starts_with(&root) && dir.is_dir())
        .filter(|dir| fs::remove_dir_all(dir).is_ok())
        .count()
}

pub fn remove(spec: &ModelSpec) -> Result<(), String> {
    let dir = model_dir(spec);
    if !dir.starts_with(models_root()) {
        return Err("Caminho de modelo inválido.".into());
    }
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("Falha ao remover o modelo: {e}"))?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    pub id: String,
    pub kind: ModelKind,
    pub label: String,
    pub description: String,
    pub bytes: u64,
    pub installed: bool,
}

pub fn statuses() -> Vec<ModelStatus> {
    CATALOG
        .iter()
        .map(|m| ModelStatus {
            id: m.id.to_owned(),
            kind: m.kind,
            label: m.label.to_owned(),
            description: m.description.to_owned(),
            bytes: m.total_bytes(),
            installed: is_installed(m),
        })
        .collect()
}

/// Primeiro modelo instalado de um tipo, respeitando a preferência.
pub fn installed_of(kind: ModelKind, preferred: Option<&str>) -> Option<&'static ModelSpec> {
    if let Some(id) = preferred {
        if let Some(spec) = find(id).filter(|m| m.kind == kind && is_installed(m)) {
            return Some(spec);
        }
    }
    CATALOG.iter().find(|m| m.kind == kind && is_installed(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_pinned_and_https() {
        let mut ids = std::collections::HashSet::new();
        for spec in CATALOG {
            assert!(ids.insert(spec.id), "id duplicado: {}", spec.id);
            assert!(!spec.files.is_empty());
            if spec.archive {
                assert_eq!(spec.files.len(), 1);
                assert!(!spec.archive_root.is_empty());
            }
            for f in spec.files {
                assert!(f.url.starts_with("https://"), "{}", f.url);
                assert_eq!(f.sha256.len(), 64, "{}", f.url);
                assert!(f.sha256.chars().all(|c| c.is_ascii_hexdigit()));
                if !spec.archive {
                    assert!(!f.name.is_empty() && !f.name.contains(['/', '\\']));
                }
                // Hugging Face sempre por commit fixo, nunca `main`.
                if f.url.contains("huggingface.co") {
                    assert!(!f.url.contains("/resolve/main/"));
                }
            }
        }
        for kind in [
            ModelKind::Vad,
            ModelKind::Stt,
            ModelKind::Tts,
            ModelKind::Embed,
        ] {
            assert!(CATALOG.iter().any(|m| m.kind == kind));
        }
    }

    #[test]
    fn hex_formats_lowercase() {
        assert_eq!(hex(&[0x00, 0xab, 0x10]), "00ab10");
    }

    #[test]
    fn retired_models_are_not_in_the_catalog() {
        for id in RETIRED {
            assert!(find(id).is_none(), "{id} ainda no catálogo");
        }
    }

    #[test]
    fn model_dir_stays_under_root() {
        for spec in CATALOG {
            assert!(model_dir(spec).starts_with(models_root()));
        }
    }
}
