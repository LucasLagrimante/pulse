//! Impressão acústica do nome de chamada (comparação da voz, não do texto).
//!
//! O reconhecimento de fala erra a mesma palavra de formas diferentes ("Rei
//! Paus", "Rei Pois", "Rei Puls"), e nenhuma regra de texto cobre o que ainda
//! não foi visto. As gravações do treino guardam aqui apenas um vetor de
//! características (fbank log-mel com normalização por média/desvio) — nunca
//! o áudio. No modo de escuta contínua o segmento capturado é convertido no
//! mesmo vetor e comparado por DTW com o que foi treinado.
//!
//! O arquivo fica em `%LOCALAPPDATA%\Pulse` e é lido também pelo app (para
//! remover amostras apagadas). Compartilhado por `#[path]` com o app, então
//! não depende de sherpa-onnx, cpal nem Tauri.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::Path;

/// Amostragem fixa (o host já reamostra o microfone para 16 kHz).
pub const SAMPLE_RATE: usize = 16_000;
const FRAME: usize = 400; // 25 ms
const HOP: usize = 160; // 10 ms
const FFT: usize = 512;
const MEL_BANDS: usize = 40;
const MAGIC: &[u8; 4] = b"PWV1";
/// Teto de frames por amostra: 4 s já é muito para o nome de chamada.
const MAX_FRAMES: usize = 400;

/// Características de uma fala curta (frames × MEL_BANDS, achatado).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VoicePrint {
    pub frames: u32,
    pub dim: u32,
    pub data: Vec<f32>,
}

impl VoicePrint {
    fn frame(&self, i: usize) -> &[f32] {
        let dim = self.dim as usize;
        &self.data[i * dim..(i + 1) * dim]
    }

    pub fn is_valid(&self) -> bool {
        let frames = self.frames as usize;
        let dim = self.dim as usize;
        frames >= 20 && dim == MEL_BANDS && self.data.len() == frames * dim
    }
}

/// Uma amostra salva, ligada ao id que a interface usa na lista do treino.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredTemplate {
    pub id: String,
    pub print: VoicePrint,
}

/// Converte o áudio do segmento em características normalizadas.
/// Devolve `None` quando há fala curta demais para comparar.
pub fn extract(samples: &[f32]) -> Option<VoicePrint> {
    let mut samples = trim_silence(samples);
    if samples.len() < (SAMPLE_RATE * 300) / 1000 {
        return None;
    }
    let max_len = MAX_FRAMES * HOP + FRAME;
    if samples.len() > max_len {
        samples.truncate(max_len);
    }

    // Pré-ênfase: realça consoantes (o "p" de "Pulse") e reduz o rumor grave.
    let mut signal = Vec::with_capacity(samples.len());
    let mut previous = samples.first().copied().unwrap_or(0.0);
    for &s in &samples {
        signal.push(s - 0.97 * previous);
        previous = s;
    }

    let window: Vec<f32> = (0..FRAME)
        .map(|i| 0.54 - 0.46 * (2.0 * std::f32::consts::PI * i as f32 / FRAME as f32).cos())
        .collect();
    let filters = mel_filters();
    let mut rows: Vec<Vec<f32>> = Vec::new();
    let mut start = 0;
    while start + FRAME <= signal.len() && rows.len() < MAX_FRAMES {
        let mut frame = [0.0_f32; FFT];
        for (i, w) in window.iter().enumerate() {
            frame[i] = signal[start + i] * w;
        }
        let power = fft_power(&frame);
        let mut mel = [0.0_f32; MEL_BANDS];
        for (band, tris) in filters.iter().enumerate() {
            mel[band] = tris
                .iter()
                .map(|(bin, weight)| power[*bin] * weight)
                .sum::<f32>()
                .max(1e-10)
                .ln();
        }
        rows.push(mel.to_vec());
        start += HOP;
    }
    if rows.len() < 20 {
        return None;
    }

    // CMVN por dimensão: apaga diferença de volume, distância do microfone e
    // ruído de fundo constante — exatamente o que muda entre as gravações.
    let dim = MEL_BANDS;
    let frames = rows.len();
    let mut mean = vec![0.0_f32; dim];
    for row in &rows {
        for (d, v) in row.iter().enumerate() {
            mean[d] += v;
        }
    }
    for m in mean.iter_mut() {
        *m /= frames as f32;
    }
    let mut deviation = vec![0.0_f32; dim];
    for row in &rows {
        for (d, v) in row.iter().enumerate() {
            let delta = v - mean[d];
            deviation[d] += delta * delta;
        }
    }
    let mut data = Vec::with_capacity(frames * dim);
    for row in &rows {
        for (d, v) in row.iter().enumerate() {
            let std = (deviation[d] / frames as f32).sqrt().max(1e-4);
            data.push(((v - mean[d]) / std).clamp(-5.0, 5.0));
        }
    }
    Some(VoicePrint {
        frames: frames as u32,
        dim: dim as u32,
        data,
    })
}

/// Corta o silêncio das pontas: o VAD e o atalho deixam sobra que desalinha
/// o DTW (e a sobra é diferente em cada gravação).
fn trim_silence(samples: &[f32]) -> Vec<f32> {
    if samples.len() < HOP {
        return samples.to_vec();
    }
    let rms: Vec<f32> = samples
        .chunks(HOP)
        .map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let peak = rms.iter().copied().fold(0.0_f32, f32::max);
    if peak < 1e-4 {
        return Vec::new();
    }
    let floor = (peak * 0.10).max(1e-4);
    let first = rms.iter().position(|v| *v >= floor);
    let last = rms.iter().rposition(|v| *v >= floor);
    let (Some(first), Some(last)) = (first, last) else {
        return Vec::new();
    };
    let margin = 3;
    let start = first.saturating_sub(margin) * HOP;
    let end = ((last + 1 + margin) * HOP).min(samples.len());
    samples[start..end].to_vec()
}

/// Filtros triangulares mel (20 Hz a 7600 Hz) sobre os bins da FFT.
fn mel_filters() -> Vec<Vec<(usize, f32)>> {
    let hz_to_mel = |hz: f32| 2595.0 * (1.0 + hz / 700.0).log10();
    let mel_to_hz = |mel: f32| 700.0 * (10.0_f32.powf(mel / 2595.0) - 1.0);
    let low = hz_to_mel(20.0);
    let high = hz_to_mel(7_600.0);
    let points: Vec<f32> = (0..MEL_BANDS + 2)
        .map(|i| mel_to_hz(low + (high - low) * i as f32 / (MEL_BANDS + 1) as f32))
        .collect();
    let bin_hz = SAMPLE_RATE as f32 / FFT as f32;
    let mut filters = Vec::with_capacity(MEL_BANDS);
    for band in 0..MEL_BANDS {
        let (left, center, right) = (points[band], points[band + 1], points[band + 2]);
        let first_bin = (left / bin_hz).ceil() as usize;
        let last_bin = (right / bin_hz).floor().min((FFT / 2) as f32) as usize;
        let mut bins = Vec::new();
        for bin in first_bin..=last_bin {
            let hz = bin as f32 * bin_hz;
            let weight = if hz <= center {
                (hz - left) / (center - left).max(1e-6)
            } else {
                (right - hz) / (right - center).max(1e-6)
            };
            if weight > 0.0 {
                bins.push((bin, weight));
            }
        }
        filters.push(bins);
    }
    filters
}

/// FFT radix-2 (parte real + imaginária) e magnitude ao quadrado até Nyquist.
fn fft_power(input: &[f32]) -> Vec<f32> {
    let n = input.len();
    debug_assert!(n.is_power_of_two());
    let mut re = input.to_vec();
    let mut im = vec![0.0_f32; n];
    // Reordenação por inversão de bits.
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * std::f32::consts::PI / len as f32;
        let (wr, wi) = (angle.cos(), angle.sin());
        let mut i = 0;
        while i < n {
            let (mut cr, mut ci) = (1.0_f32, 0.0_f32);
            for k in 0..len / 2 {
                let (br, bi) = (re[i + k + len / 2], im[i + k + len / 2]);
                let tr = br * cr - bi * ci;
                let ti = br * ci + bi * cr;
                let (ar, ai) = (re[i + k], im[i + k]);
                re[i + k] = ar + tr;
                im[i + k] = ai + ti;
                re[i + k + len / 2] = ar - tr;
                im[i + k + len / 2] = ai - ti;
                let next_r = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = next_r;
            }
            i += len;
        }
        len <<= 1;
    }
    (0..=n / 2).map(|i| re[i] * re[i] + im[i] * im[i]).collect()
}

/// Distância média do alinhamento DTW entre duas características
/// (0 = idênticas; costuma ficar abaixo de 1 para a mesma palavra).
pub fn distance(a: &VoicePrint, b: &VoicePrint) -> f32 {
    if !a.is_valid() || !b.is_valid() {
        return f32::INFINITY;
    }
    let (n, m) = (a.frames as usize, b.frames as usize);
    let dim = a.dim as usize;
    let band = (n.max(m) / 4).max(4);
    let mut previous = vec![f32::INFINITY; m + 1];
    let mut current = vec![f32::INFINITY; m + 1];
    previous[0] = 0.0;
    for i in 1..=n {
        current.fill(f32::INFINITY);
        let low = i.saturating_sub(band).max(1);
        let high = (i + band).min(m);
        for j in low..=high {
            let fa = a.frame(i - 1);
            let fb = b.frame(j - 1);
            let mut cost = 0.0_f32;
            for d in 0..dim {
                let delta = fa[d] - fb[d];
                cost += delta * delta;
            }
            cost /= dim as f32;
            let best = previous[j].min(previous[j - 1]).min(current[j - 1]);
            current[j] = cost + best;
        }
        std::mem::swap(&mut previous, &mut current);
    }
    let total = previous[m];
    if total.is_finite() {
        (total / (n + m) as f32).sqrt()
    } else {
        f32::INFINITY
    }
}

/// Templates carregados do arquivo, prontos para comparar.
#[derive(Debug, Clone, Default)]
pub struct Templates {
    prints: Vec<VoicePrint>,
}

impl Templates {
    pub fn from_prints(prints: Vec<VoicePrint>) -> Self {
        Self {
            prints: prints.into_iter().filter(VoicePrint::is_valid).collect(),
        }
    }

    pub fn load(path: &Path) -> Self {
        Self::from_prints(load_all(path).into_iter().map(|t| t.print).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.prints.is_empty()
    }

    /// Menor distância entre o segmento e as gravações do treino.
    pub fn best(&self, print: &VoicePrint) -> Option<f32> {
        self.prints
            .iter()
            .map(|t| distance(t, print))
            .filter(|d| d.is_finite())
            .reduce(f32::min)
    }

    /// Limiar de aceitação. Com duas ou mais gravações, a própria variação
    /// entre elas define o quanto tolerar; com uma, usa um valor conservador.
    pub fn limit(&self) -> f32 {
        match self.prints.len() {
            0 => 0.0,
            1 => 0.9,
            _ => {
                let mut sum = 0.0_f32;
                let mut count = 0_u32;
                for i in 0..self.prints.len() {
                    for j in (i + 1)..self.prints.len() {
                        let d = distance(&self.prints[i], &self.prints[j]);
                        if d.is_finite() {
                            sum += d;
                            count += 1;
                        }
                    }
                }
                if count == 0 {
                    0.9
                } else {
                    (sum / count as f32 * 1.25).clamp(0.45, 1.1)
                }
            }
        }
    }

    /// Duração média das gravações, para não casar dentro de uma frase longa.
    pub fn mean_frames(&self) -> Option<f32> {
        if self.prints.is_empty() {
            return None;
        }
        let sum: usize = self.prints.iter().map(|p| p.frames as usize).sum();
        Some(sum as f32 / self.prints.len() as f32)
    }

    /// O segmento tem tamanho compatível com o nome treinado?
    pub fn length_fits(&self, print: &VoicePrint) -> bool {
        self.mean_frames()
            .map(|mean| {
                let ratio = print.frames as f32 / mean;
                (0.45..=2.2).contains(&ratio)
            })
            .unwrap_or(false)
    }
}

/// Lê todas as amostras do arquivo (vazio se ainda não existe).
pub fn load_all(path: &Path) -> Vec<StoredTemplate> {
    let Ok(mut file) = fs::File::open(path) else {
        return Vec::new();
    };
    let mut magic = [0_u8; 4];
    if file.read_exact(&mut magic).is_err() || &magic != MAGIC {
        return Vec::new();
    }
    let mut out = Vec::new();
    while let Some(item) = read_item(&mut file) {
        out.push(item);
    }
    out
}

/// Lê uma amostra; `None` no fim do arquivo ou em qualquer corrupção.
fn read_item(file: &mut fs::File) -> Option<StoredTemplate> {
    let id = String::from_utf8(read_blob(file)?).ok()?;
    let frames = read_u32(file)?;
    let dim = read_u32(file)?;
    let total = frames as usize * dim as usize;
    if total == 0 || total > MAX_FRAMES * MEL_BANDS {
        return None;
    }
    let mut data = Vec::with_capacity(total);
    for _ in 0..total {
        data.push(f32::from_bits(read_u32(file)?));
    }
    let print = VoicePrint { frames, dim, data };
    print.is_valid().then_some(StoredTemplate { id, print })
}

/// Grava/redefine uma amostra (mesma id substitui).
#[allow(dead_code)] // usado pelo app, não pelo processo de voz
pub fn save_one(path: &Path, id: &str, print: &VoicePrint) -> Result<(), String> {
    if !print.is_valid() {
        return Err("Amostra de voz inválida.".into());
    }
    let mut items = load_all(path);
    items.retain(|t| t.id != id);
    items.push(StoredTemplate {
        id: id.to_owned(),
        print: print.clone(),
    });
    write_all(path, &items)
}

/// Mantém só as amostras que ainda estão na lista do treino (apagar uma
/// gravação apaga junto a impressão dela).
#[allow(dead_code)] // usado pelo app, não pelo processo de voz
pub fn retain(path: &Path, ids: &[String]) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let mut items = load_all(path);
    items.retain(|t| ids.iter().any(|id| id == &t.id));
    write_all(path, &items)
}

/// Remove todas as impressões (troca do nome de chamada).
#[allow(dead_code)] // usado pelo app, não pelo processo de voz
pub fn clear(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    write_all(path, &[])
}

#[allow(dead_code)] // usado pelo app, não pelo processo de voz
fn write_all(path: &Path, items: &[StoredTemplate]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    for item in items {
        let id = item.id.as_bytes();
        out.extend_from_slice(&(id.len() as u32).to_le_bytes());
        out.extend_from_slice(id);
        out.extend_from_slice(&item.print.frames.to_le_bytes());
        out.extend_from_slice(&item.print.dim.to_le_bytes());
        for value in &item.print.data {
            out.extend_from_slice(&value.to_bits().to_le_bytes());
        }
    }
    let tmp = path.with_extension("bin.tmp");
    fs::write(&tmp, out).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn read_u32(file: &mut fs::File) -> Option<u32> {
    let mut buf = [0_u8; 4];
    file.read_exact(&mut buf).ok()?;
    Some(u32::from_le_bytes(buf))
}

fn read_blob(file: &mut fs::File) -> Option<Vec<u8>> {
    let len = read_u32(file)? as usize;
    if len == 0 || len > 64 {
        return None;
    }
    let mut buf = vec![0_u8; len];
    file.read_exact(&mut buf).ok()?;
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f32, seconds: f32, seed: f32) -> Vec<f32> {
        let n = (SAMPLE_RATE as f32 * seconds) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32;
                let envelope = (t * std::f32::consts::PI / seconds).sin().max(0.0);
                0.4 * envelope * ((2.0 * std::f32::consts::PI * freq * t) + seed).sin()
                    + 0.05 * ((2.0 * std::f32::consts::PI * 3.0 * freq * t) + seed).sin()
            })
            .collect()
    }

    #[test]
    fn fft_peaks_at_the_tone_frequency() {
        let mut buffer = vec![0.0_f32; FFT];
        for (i, value) in buffer.iter_mut().enumerate() {
            let t = i as f32 / SAMPLE_RATE as f32;
            *value = (2.0 * std::f32::consts::PI * 1_000.0 * t).sin();
        }
        let power = fft_power(&buffer);
        let peak = power
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
            .unwrap_or(0);
        // 1000 Hz / (16000/512) = bin 32.
        assert!((peak as i32 - 32).abs() <= 1, "pico no bin {peak}");
        assert_eq!(mel_filters().len(), MEL_BANDS);
    }

    #[test]
    fn same_sound_is_closer_than_a_different_one() {
        let base = extract(&tone(220.0, 0.6, 0.0)).expect("amostra");
        let again = extract(&tone(220.0, 0.55, 0.3)).expect("amostra");
        let other = extract(&tone(660.0, 0.6, 1.0)).expect("amostra");
        let same = distance(&base, &again);
        let different = distance(&base, &other);
        assert!(same < different, "same={same} different={different}");
        assert!(distance(&base, &base) < 0.01);
        let templates = Templates::from_prints(vec![base.clone(), again]);
        let limit = templates.limit();
        assert!(templates.best(&base).unwrap() <= limit);
        assert!(
            templates.best(&other).unwrap() > limit,
            "limite {limit} aceitou outra palavra"
        );
    }

    #[test]
    fn templates_roundtrip_through_the_store() {
        let dir = std::env::temp_dir().join(format!("pulse-voice-{}", std::process::id()));
        let path = dir.join("wake-voice.bin");
        let print = extract(&tone(300.0, 0.6, 0.0)).expect("amostra");
        save_one(&path, "a", &print).expect("salvar");
        save_one(&path, "b", &print).expect("salvar");
        let loaded = load_all(&path);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].print.frames, print.frames);
        retain(&path, &["b".to_owned()]).expect("reter");
        let loaded = load_all(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "b");
        clear(&path).expect("limpar");
        assert!(load_all(&path).is_empty());
        let _ = fs::remove_dir_all(dir);
    }
}
