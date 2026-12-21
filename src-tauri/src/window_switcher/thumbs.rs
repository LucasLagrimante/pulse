//! Miniaturas das janelas para o Pulse Alt+Tab: cache, redução e JPEG.
//!
//! A captura em si é da plataforma (`XGetImage` no X11, `PrintWindow` no
//! Windows) e entrega pixels BGRX de 32 bits a [`from_bgrx`]. Janela
//! minimizada não tem pixels: fica a última miniatura capturada, marcada como
//! antiga, ou o ícone do app. A imagem é reduzida no Rust e vai como JPEG pequeno.

use base64::Engine;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

/// Teto da miniatura em pixels físicos (cartão lógico de 200×120 em escala 2).
pub const MAX_WIDTH: u32 = 400;
pub const MAX_HEIGHT: u32 = 250;
/// Janelas gigantes (monitor 8K, várias telas) custam caro no `XGetImage`.
pub const MAX_SOURCE_PIXELS: u64 = 8_294_400 * 2;
const CACHE_CAP: usize = 64;
const JPEG_QUALITY: u8 = 72;

#[derive(Debug, Clone)]
struct Cached {
    data_url: String,
    width: u32,
    height: u32,
    at: Instant,
}

static CACHE: Mutex<Option<HashMap<u64, Cached>>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Thumbnail {
    pub id: u64,
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    /// Capturada antes desta abertura (ex.: janela minimizada agora).
    pub stale: bool,
    pub age_ms: u64,
}

fn to_thumbnail(id: u64, cached: &Cached, stale: bool) -> Thumbnail {
    Thumbnail {
        id,
        data_url: cached.data_url.clone(),
        width: cached.width,
        height: cached.height,
        stale,
        age_ms: u64::try_from(cached.at.elapsed().as_millis()).unwrap_or(u64::MAX),
    }
}

/// Miniaturas guardadas das janelas pedidas (todas marcadas como antigas).
pub fn cached_for(ids: &[u64]) -> Vec<Thumbnail> {
    let guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(cache) = guard.as_ref() else {
        return Vec::new();
    };
    ids.iter()
        .filter_map(|id| cache.get(id).map(|c| to_thumbnail(*id, c, true)))
        .collect()
}

/// Esquece janelas que já fecharam.
pub fn retain(ids: &[u64]) {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(cache) = guard.as_mut() {
        cache.retain(|id, _| ids.contains(id));
    }
}

fn store(id: u64, cached: Cached) {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(HashMap::new);
    if cache.len() >= CACHE_CAP && !cache.contains_key(&id) {
        if let Some(oldest) = cache.iter().min_by_key(|(_, c)| c.at).map(|(k, _)| *k) {
            cache.remove(&oldest);
        }
    }
    cache.insert(id, cached);
}

/// Tamanho reduzido mantendo a proporção, sem ampliar.
pub fn fit(width: u32, height: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let scale = (f64::from(max_w) / f64::from(width))
        .min(f64::from(max_h) / f64::from(height))
        .min(1.0);
    (
        ((f64::from(width) * scale).round() as u32).max(1),
        ((f64::from(height) * scale).round() as u32).max(1),
    )
}

/// Redução por média de blocos (amostra até 4×4 pontos por pixel de destino)
/// de BGRX 32 bits para RGB 24 bits.
pub fn downscale_bgrx(
    src: &[u8],
    width: u32,
    height: u32,
    pitch: usize,
    tw: u32,
    th: u32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity((tw * th * 3) as usize);
    let (w, h) = (width as usize, height as usize);
    for ty in 0..th as usize {
        let y0 = ty * h / th as usize;
        let y1 = ((ty + 1) * h / th as usize).max(y0 + 1).min(h);
        let ystep = ((y1 - y0) / 4).max(1);
        for tx in 0..tw as usize {
            let x0 = tx * w / tw as usize;
            let x1 = ((tx + 1) * w / tw as usize).max(x0 + 1).min(w);
            let xstep = ((x1 - x0) / 4).max(1);
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            let mut y = y0;
            while y < y1 {
                let row = y * pitch;
                let mut x = x0;
                while x < x1 {
                    let i = row + x * 4;
                    if let Some(px) = src.get(i..i + 3) {
                        b += u32::from(px[0]);
                        g += u32::from(px[1]);
                        r += u32::from(px[2]);
                        n += 1;
                    }
                    x += xstep;
                }
                y += ystep;
            }
            let n = n.max(1);
            out.extend_from_slice(&[(r / n) as u8, (g / n) as u8, (b / n) as u8]);
        }
    }
    out
}

fn encode_jpeg(rgb: &[u8], width: u32, height: u32) -> Result<String, String> {
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY)
        .encode(rgb, width, height, image::ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// Reduz, codifica e guarda pixels BGRX (32 bits, `pitch` bytes por linha)
/// recém-capturados da janela `id`.
pub fn from_bgrx(
    id: u64,
    src: &[u8],
    width: u32,
    height: u32,
    pitch: usize,
) -> Result<Thumbnail, String> {
    if width < 8 || height < 8 {
        return Err("tamanho fora do suportado".into());
    }
    let (tw, th) = fit(width, height, MAX_WIDTH, MAX_HEIGHT);
    let rgb = downscale_bgrx(src, width, height, pitch, tw, th);
    let cached = Cached {
        data_url: encode_jpeg(&rgb, tw, th)?,
        width: tw,
        height: th,
        at: Instant::now(),
    };
    let thumb = to_thumbnail(id, &cached, false);
    store(id, cached);
    Ok(thumb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_aspect_and_never_upscales() {
        assert_eq!(fit(1920, 1080, 400, 250), (400, 225));
        assert_eq!(fit(1000, 2000, 400, 250), (125, 250));
        assert_eq!(fit(200, 100, 400, 250), (200, 100));
        assert_eq!(fit(0, 100, 400, 250), (0, 0));
    }

    #[test]
    fn downscale_averages_bgrx_into_rgb() {
        // 2×2 BGRX: azul, vermelho / verde, branco → 1 pixel médio.
        let src = [
            255, 0, 0, 0, 0, 0, 255, 0, //
            0, 255, 0, 0, 255, 255, 255, 0,
        ];
        let out = downscale_bgrx(&src, 2, 2, 8, 1, 1);
        assert_eq!(out, vec![127, 127, 127]);
        // Sem redução: só troca BGR → RGB.
        let same = downscale_bgrx(&src, 2, 2, 8, 2, 2);
        assert_eq!(&same[..3], &[0, 0, 255]);
        assert_eq!(&same[3..6], &[255, 0, 0]);
    }
}
