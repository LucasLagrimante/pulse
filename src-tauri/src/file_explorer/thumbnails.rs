//! Miniaturas do Explorador (visualização em ícones).
//!
//! A imagem é decodificada e reduzida no Rust e vai como JPEG (ou PNG, quando
//! tem transparência) pequeno em `data:`; o original nunca atravessa o IPC.
//! `None` significa "sem miniatura para este arquivo": a interface mostra o ícone.

use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::time::Instant;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

use super::thumbnail_system::{self as system, Kind};

const MIN_SIDE: u32 = 32;
const MAX_SIDE: u32 = 384;
/// Arquivos maiores que isto ficam só com o ícone.
const MAX_SOURCE_BYTES: u64 = 40 * 1024 * 1024;
/// Teto de memória da decodificação (cobre fotos de ~60 MP).
const MAX_DECODE_ALLOC: u64 = 256 * 1024 * 1024;
/// SVG não é rasterizado: vai o próprio arquivo, apenas se for pequeno.
const MAX_SVG_BYTES: u64 = 256 * 1024;
const JPEG_QUALITY: u8 = 78;

pub fn thumbnail_sync(raw_path: &str, max_side: u32) -> Result<Option<String>, String> {
    if crate::explorer_network::is_network_uri(raw_path) {
        return Ok(None);
    }
    let path = super::normalize_input_path(raw_path);
    let path = Path::new(&path);
    let meta =
        fs::metadata(path).map_err(|e| format!("Item não encontrado '{}': {e}", path.display()))?;
    // FIFO, socket e dispositivo bloqueariam a thread ao abrir.
    if !meta.is_file() || meta.len() == 0 {
        return Ok(None);
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    let side = max_side.clamp(MIN_SIDE, MAX_SIDE);
    let kind = Kind::from_extension(&extension);
    let is_image = matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico"
    );
    if kind.is_none() && !is_image && extension != "svg" {
        return Ok(None);
    }
    if system::is_cloud_only(&meta) {
        return system::cached(path, side)
            .map(|image| encode(&fit(image, side)))
            .transpose();
    }
    // Vídeo e PDF não têm limite de tamanho: só um trecho do arquivo é lido.
    if let Some(kind) = kind {
        return system::render(path, side, kind)?
            .map(|image| encode(&fit(image, side)))
            .transpose();
    }

    if extension == "svg" {
        if meta.len() > MAX_SVG_BYTES {
            return Ok(None);
        }
        let bytes = fs::read(path).map_err(|e| format!("Falha ao ler o SVG: {e}"))?;
        return Ok(Some(data_url("image/svg+xml", &bytes)));
    }

    if meta.len() > MAX_SOURCE_BYTES {
        return Ok(None);
    }

    let mut reader = ImageReader::open(path)
        .map_err(|e| format!("Falha ao abrir a imagem: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Falha ao identificar a imagem: {e}"))?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);

    let mut decoder = reader
        .into_decoder()
        .map_err(|e| format!("Imagem não decodificável: {e}"))?;
    // `into_decoder` não aplica `max_alloc` ao buffer de saída: confere antes.
    if decoder.total_bytes() > MAX_DECODE_ALLOC {
        return Ok(None);
    }
    // Fotos de celular guardam a rotação no EXIF.
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("Imagem não decodificável: {e}"))?;

    image = fit(image, side);
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    encode(&image).map(Some)
}

/// Imagem menor que o alvo não é ampliada.
fn fit(image: DynamicImage, side: u32) -> DynamicImage {
    if image.width() > side || image.height() > side {
        image.thumbnail(side, side)
    } else {
        image
    }
}

fn encode(image: &DynamicImage) -> Result<String, String> {
    let mut out = Cursor::new(Vec::new());
    if image.color().has_alpha() {
        DynamicImage::ImageRgba8(image.to_rgba8())
            .write_to(&mut out, ImageFormat::Png)
            .map_err(|e| format!("Falha ao gerar a miniatura: {e}"))?;
        return Ok(data_url("image/png", out.get_ref()));
    }
    let rgb = image.to_rgb8();
    JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .encode_image(&rgb)
        .map_err(|e| format!("Falha ao gerar a miniatura: {e}"))?;
    Ok(data_url("image/jpeg", out.get_ref()))
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", BASE64.encode(bytes))
}

#[tauri::command]
pub async fn explorer_thumbnail(path: String, max_side: u32) -> Result<Option<String>, String> {
    let started = Instant::now();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let thumb = thumbnail_sync(&path, max_side);
        std::thread::yield_now();
        thumb
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|inner| inner);
    // Uma pasta gera centenas de pedidos: só as falhas entram na auditoria.
    if result.is_err() {
        crate::debug::record_result(
            "file_explorer_thumbnail",
            started.elapsed().as_millis(),
            &result,
            "Falha ao gerar miniatura",
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};
    use std::path::PathBuf;

    fn workspace(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pulse_thumb_{label}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("criar diretório temporário de teste");
        dir
    }

    fn decode(url: &str) -> (String, DynamicImage) {
        let (head, body) = url.split_once(";base64,").expect("data URL");
        let bytes = BASE64.decode(body).expect("base64 válido");
        let image = image::load_from_memory(&bytes).expect("miniatura decodificável");
        (head.trim_start_matches("data:").to_string(), image)
    }

    #[test]
    fn reduces_large_images_keeping_aspect_ratio() {
        let dir = workspace("resize");
        for name in ["foto.png", "foto.jpg", "foto.bmp", "foto.gif", "foto.webp"] {
            let path = dir.join(name);
            RgbImage::from_pixel(800, 400, Rgb([10, 120, 200]))
                .save(&path)
                .expect("salvar imagem de teste");
            let url = thumbnail_sync(&path.to_string_lossy(), 200)
                .expect("sem erro")
                .expect("com miniatura");
            let (_, thumb) = decode(&url);
            assert_eq!((thumb.width(), thumb.height()), (200, 100), "{name}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn keeps_transparency_and_never_upscales() {
        let dir = workspace("alpha");
        let path = dir.join("icone.png");
        RgbaImage::from_pixel(20, 10, Rgba([0, 0, 0, 0]))
            .save(&path)
            .expect("salvar imagem de teste");
        let url = thumbnail_sync(&path.to_string_lossy(), 384)
            .expect("sem erro")
            .expect("com miniatura");
        let (mime, thumb) = decode(&url);
        assert_eq!(mime, "image/png");
        assert_eq!((thumb.width(), thumb.height()), (20, 10));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn returns_none_without_thumbnail_and_errors_on_broken_files() {
        let dir = workspace("none");
        let text = dir.join("notas.txt");
        fs::write(&text, b"texto").expect("escrever");
        let empty = dir.join("vazio.png");
        fs::write(&empty, b"").expect("escrever");
        let broken = dir.join("quebrada.png");
        fs::write(&broken, b"isto nao e uma imagem").expect("escrever");

        assert_eq!(thumbnail_sync(&text.to_string_lossy(), 96), Ok(None));
        assert_eq!(thumbnail_sync(&empty.to_string_lossy(), 96), Ok(None));
        assert_eq!(thumbnail_sync(&dir.to_string_lossy(), 96), Ok(None));
        assert_eq!(thumbnail_sync("smb://servidor/share/a.png", 96), Ok(None));
        assert!(thumbnail_sync(&broken.to_string_lossy(), 96).is_err());
        assert!(thumbnail_sync(&dir.join("sumiu.png").to_string_lossy(), 96).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn sends_small_svg_as_is() {
        let dir = workspace("svg");
        let path = dir.join("logo.svg");
        fs::write(&path, br#"<svg xmlns="http://www.w3.org/2000/svg"/>"#).expect("escrever");
        let url = thumbnail_sync(&path.to_string_lossy(), 96)
            .expect("sem erro")
            .expect("com miniatura");
        assert!(url.starts_with("data:image/svg+xml;base64,"));
        let _ = fs::remove_dir_all(dir);
    }

    /// PDF mínimo de uma página (200x100 pt), com a tabela `xref` correta.
    #[cfg(windows)]
    fn minimal_pdf() -> Vec<u8> {
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>>",
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf += &format!("{} 0 obj\n{body}\nendobj\n", index + 1);
        }
        let xref = pdf.len();
        pdf += "xref\n0 4\n0000000000 65535 f \n";
        for offset in offsets {
            pdf += &format!("{offset:010} 00000 n \n");
        }
        pdf += &format!("trailer\n<</Size 4/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n");
        pdf.into_bytes()
    }

    #[cfg(windows)]
    #[test]
    fn renders_the_first_pdf_page() {
        let dir = workspace("pdf");
        let path = dir.join("relatório.pdf");
        fs::write(&path, minimal_pdf()).expect("escrever");
        let url = thumbnail_sync(&path.to_string_lossy(), 200)
            .expect("sem erro")
            .expect("com miniatura");
        let (_, thumb) = decode(&url);
        assert_eq!((thumb.width(), thumb.height()), (200, 100));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn broken_video_and_pdf_never_return_a_thumbnail() {
        let dir = workspace("broken");
        for name in ["quebrado.pdf", "quebrado.mp4", "quebrado.heic"] {
            let path = dir.join(name);
            fs::write(&path, b"isto nao e o que a extensao diz").expect("escrever");
            // Erro (ou `None`, sem a ferramenta instalada): a interface mostra o ícone.
            let result = thumbnail_sync(&path.to_string_lossy(), 96);
            assert!(matches!(result, Ok(None) | Err(_)), "{name}: {result:?}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(windows)]
    #[test]
    fn online_only_files_are_not_read() {
        let dir = workspace("cloud");
        let path = dir.join("so_na_nuvem.png");
        RgbImage::from_pixel(400, 400, Rgb([1, 2, 3]))
            .save(&path)
            .expect("salvar imagem de teste");
        // Atributo OFFLINE, o mesmo que marca arquivos fora do disco.
        let marked = std::process::Command::new("attrib")
            .arg("+O")
            .arg(&path)
            .status()
            .expect("attrib");
        assert!(marked.success());
        assert_eq!(thumbnail_sync(&path.to_string_lossy(), 96), Ok(None));
        let _ = fs::remove_dir_all(dir);
    }

    /// Conferência manual com arquivos reais (codecs variam de máquina para máquina):
    /// `PULSE_THUMB_SAMPLES=a.mp4;b.heic cargo test --lib real_samples -- --ignored`
    #[test]
    #[ignore]
    fn real_samples() {
        let samples = std::env::var("PULSE_THUMB_SAMPLES").expect("PULSE_THUMB_SAMPLES");
        for sample in samples.split(';').filter(|s| !s.is_empty()) {
            let url = thumbnail_sync(sample, 256)
                .expect("sem erro")
                .expect("com miniatura");
            let (mime, thumb) = decode(&url);
            println!("{sample}: {mime} {}x{}", thumb.width(), thumb.height());
        }
    }
}
