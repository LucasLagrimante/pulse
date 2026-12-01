//! Captura de tela para perguntas com imagem.
//!
//! DXGI Desktop Duplication do monitor da janela em primeiro plano: funciona
//! com jogos em janela sem borda e em tela cheia exclusiva, sem injetar nada
//! no jogo. A imagem fica só em memória (nunca vai para o disco), é reduzida a
//! no máximo 1280 px no lado maior e codificada em JPEG antes do envio.

#[cfg(windows)]
use super::super::secrets;
use base64::Engine;

pub const MAX_SIDE: u32 = 1280;
pub const JPEG_QUALITY: u8 = 70;

pub struct Capture {
    /// `data:image/jpeg;base64,...`
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    /// Título da janela em primeiro plano (contexto para o modelo).
    pub window_title: String,
}

/// Reduz mantendo a proporção para caber em `max_side`.
pub fn fit(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let largest = width.max(height);
    if largest <= max_side || largest == 0 {
        return (width, height);
    }
    let scale = max_side as f64 / largest as f64;
    (
        ((width as f64 * scale).round() as u32).max(1),
        ((height as f64 * scale).round() as u32).max(1),
    )
}

/// BGRA (com `pitch` por linha) → JPEG em data URL.
pub fn encode_bgra(
    bgra: &[u8],
    width: u32,
    height: u32,
    pitch: usize,
) -> Result<(String, u32, u32), String> {
    let mut rgb = image::RgbImage::new(width, height);
    for y in 0..height as usize {
        let row = &bgra[y * pitch..y * pitch + width as usize * 4];
        for x in 0..width as usize {
            let p = &row[x * 4..x * 4 + 4];
            rgb.put_pixel(x as u32, y as u32, image::Rgb([p[2], p[1], p[0]]));
        }
    }
    let (w, h) = fit(width, height, MAX_SIDE);
    let resized = if (w, h) != (width, height) {
        image::imageops::resize(&rgb, w, h, image::imageops::FilterType::Triangle)
    } else {
        rgb
    };
    let mut out = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY);
    encoder
        .encode_image(&resized)
        .map_err(|e| format!("Falha ao codificar a imagem: {e}"))?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&out);
    Ok((format!("data:image/jpeg;base64,{b64}"), w, h))
}

#[cfg(windows)]
pub fn capture_foreground_monitor() -> Result<Capture, String> {
    use windows::core::Interface;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
        D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1, IDXGIOutput1, IDXGIResource,
        DXGI_OUTDUPL_FRAME_INFO,
    };
    use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTOPRIMARY};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};

    unsafe {
        let fg = GetForegroundWindow();
        let monitor = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
        let mut title_buf = [0u16; 256];
        let n = GetWindowTextW(fg, &mut title_buf).max(0) as usize;
        let window_title = String::from_utf16_lossy(&title_buf[..n]);
        if secrets::is_sensitive_window_title(&window_title) {
            return Err(
                "Captura de tela bloqueada: a janela ativa exibe credenciais ou dados sensíveis."
                    .into(),
            );
        }
        let window_title = secrets::redact_text(&window_title).text;

        let factory: IDXGIFactory1 =
            CreateDXGIFactory1().map_err(|e| format!("DXGI indisponível: {e}"))?;
        // Procura a saída (monitor) e o adaptador que a controla: em notebooks
        // híbridos a GPU padrão pode não ser a dona do monitor.
        let mut found = None;
        let mut ai = 0;
        while let Ok(adapter) = factory.EnumAdapters1(ai) {
            let mut oi = 0;
            while let Ok(output) = adapter.EnumOutputs(oi) {
                if let Ok(desc) = output.GetDesc() {
                    if desc.Monitor == monitor {
                        found = Some((adapter.clone(), output));
                        break;
                    }
                }
                oi += 1;
            }
            if found.is_some() {
                break;
            }
            ai += 1;
        }
        let (adapter, output) = found.ok_or("Monitor da janela ativa não encontrado.")?;
        let adapter: IDXGIAdapter = adapter.cast().map_err(|e| e.to_string())?;

        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map_err(|e| format!("Direct3D indisponível: {e}"))?;
        let device = device.ok_or("Direct3D indisponível.")?;
        let context = context.ok_or("Direct3D indisponível.")?;

        let output1: IDXGIOutput1 = output.cast().map_err(|e| e.to_string())?;
        let dup = output1.DuplicateOutput(&device).map_err(|e| {
            format!("O Windows não permitiu capturar a tela agora (tela bloqueada ou UAC?): {e}")
        })?;

        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        let mut acquired = false;
        for _ in 0..6 {
            if dup.AcquireNextFrame(250, &mut info, &mut resource).is_ok() {
                // Quadro só com cursor (sem imagem nova) logo no início: tenta de novo.
                if info.LastPresentTime == 0 && resource.is_none() {
                    let _ = dup.ReleaseFrame();
                    continue;
                }
                acquired = true;
                break;
            }
        }
        if !acquired {
            return Err("Não foi possível obter um quadro da tela.".into());
        }
        let result = (|| -> Result<Capture, String> {
            let texture: ID3D11Texture2D = resource
                .as_ref()
                .ok_or("Quadro vazio.")?
                .cast()
                .map_err(|e| e.to_string())?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: desc.Width,
                Height: desc.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: desc.Format,
                SampleDesc: desc.SampleDesc,
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .map_err(|e| e.to_string())?;
            let staging = staging.ok_or("Textura de leitura indisponível.")?;
            context.CopyResource(&staging, &texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| e.to_string())?;
            let pitch = mapped.RowPitch as usize;
            let len = pitch * desc.Height as usize;
            let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, len).to_vec();
            context.Unmap(&staging, 0);
            let (data_url, width, height) = encode_bgra(&bytes, desc.Width, desc.Height, pitch)?;
            Ok(Capture {
                data_url,
                width,
                height,
                window_title: window_title.clone(),
            })
        })();
        let _ = dup.ReleaseFrame();
        result
    }
}

/// Linux (X11): `XGetImage` da janela raiz recortado ao monitor sob o
/// cursor. Só leitura de pixels do servidor X, sem arquivo temporário. O
/// overlay do assistente pode aparecer no canto do print (o X11 não tem o
/// equivalente ao `WDA_EXCLUDEFROMCAPTURE`).
#[cfg(target_os = "linux")]
pub fn capture_foreground_monitor() -> Result<Capture, String> {
    use super::super::x11::{self, Connection};
    use x11_dl::xlib;

    if x11::wayland_session() {
        return Err(
            "Captura de tela do assistente no Linux exige sessão X11 (no Wayland o servidor X só enxerga janelas XWayland)."
                .into(),
        );
    }
    let conn = Connection::open()?;
    let root = conn.root();
    let mut attrs: xlib::XWindowAttributes = unsafe { std::mem::zeroed() };
    // SAFETY: conexão válida; `attrs` é saída.
    unsafe { (conn.x.XGetWindowAttributes)(conn.display, root, &mut attrs) };
    let (rx, ry, rw, rh) = monitor_rect().unwrap_or((0, 0, attrs.width, attrs.height));
    let (x, y, w, h) = clip_rect((rx, ry, rw, rh), (attrs.width, attrs.height))
        .ok_or("Monitor fora da área da tela.")?;
    let window_title = active_window_title(&conn).unwrap_or_default();

    // SAFETY: retângulo dentro da raiz; a imagem é destruída abaixo.
    let (image, error) = unsafe {
        x11::trapped(&conn.x, conn.display, || {
            (conn.x.XGetImage)(
                conn.display,
                root,
                x,
                y,
                w as u32,
                h as u32,
                (conn.x.XAllPlanes)(),
                xlib::ZPixmap,
            )
        })
    };
    if image.is_null() || error.is_some() {
        return Err(format!(
            "O servidor X recusou a captura{}.",
            error.map(|c| format!(" (erro {c})")).unwrap_or_default()
        ));
    }
    // SAFETY: `image` não é nulo e vive até o XDestroyImage.
    let result = unsafe {
        let img = &*image;
        let bgra_layout = img.bits_per_pixel == 32
            && img.byte_order == xlib::LSBFirst
            && img.red_mask == 0x00ff_0000
            && img.green_mask == 0x0000_ff00
            && img.blue_mask == 0x0000_00ff;
        if !bgra_layout || img.data.is_null() {
            Err(format!(
                "Formato de tela não suportado ({} bits por pixel).",
                img.bits_per_pixel
            ))
        } else {
            let pitch = img.bytes_per_line as usize;
            let len = pitch * img.height as usize;
            let bytes = std::slice::from_raw_parts(img.data as *const u8, len);
            encode_bgra(bytes, img.width as u32, img.height as u32, pitch)
        }
    };
    unsafe {
        (conn.x.XDestroyImage)(image);
    }
    let (data_url, width, height) = result?;
    Ok(Capture {
        data_url,
        width,
        height,
        window_title,
    })
}

/// Monitor sob o cursor (coordenadas físicas = coordenadas da raiz do X).
#[cfg(target_os = "linux")]
fn monitor_rect() -> Option<(i32, i32, i32, i32)> {
    let app = super::super::session::app_handle()?;
    let monitor = app
        .cursor_position()
        .ok()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let pos = monitor.position();
    let size = monitor.size();
    Some((pos.x, pos.y, size.width as i32, size.height as i32))
}

/// Título da janela ativa (`_NET_ACTIVE_WINDOW` → `_NET_WM_NAME`/`WM_NAME`).
#[cfg(target_os = "linux")]
fn active_window_title(conn: &super::super::x11::Connection) -> Option<String> {
    use x11_dl::xlib;
    let active = conn.property(
        conn.root(),
        conn.atom("_NET_ACTIVE_WINDOW"),
        xlib::XA_WINDOW,
        1,
    )?;
    let window = active
        .get(..std::mem::size_of::<std::os::raw::c_ulong>())
        .map(|b| std::os::raw::c_ulong::from_ne_bytes(b.try_into().unwrap_or_default()))?;
    if window == 0 {
        return None;
    }
    let utf8 = conn.atom("UTF8_STRING");
    let name = conn
        .property(window, conn.atom("_NET_WM_NAME"), utf8, 256)
        .filter(|b| !b.is_empty())
        .or_else(|| conn.property(window, xlib::XA_WM_NAME, xlib::XA_STRING, 256))?;
    let title = String::from_utf8_lossy(&name).trim().to_owned();
    (!title.is_empty()).then_some(title)
}

/// Recorta o retângulo à tela; `None` se não sobrar área.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn clip_rect(rect: (i32, i32, i32, i32), screen: (i32, i32)) -> Option<(i32, i32, i32, i32)> {
    let (x, y, w, h) = rect;
    let left = x.max(0);
    let top = y.max(0);
    let right = (x + w).min(screen.0);
    let bottom = (y + h).min(screen.1);
    (right > left && bottom > top).then_some((left, top, right - left, bottom - top))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn capture_foreground_monitor() -> Result<Capture, String> {
    Err("Captura de tela do assistente disponível apenas no Windows e no Linux (X11).".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_aspect_ratio() {
        assert_eq!(fit(2560, 1440, 1280), (1280, 720));
        assert_eq!(fit(1440, 2560, 1280), (720, 1280));
        assert_eq!(fit(800, 600, 1280), (800, 600));
        assert_eq!(fit(0, 0, 1280), (0, 0));
    }

    #[test]
    fn clips_capture_rect_to_screen() {
        assert_eq!(
            clip_rect((1920, 0, 2560, 1440), (4480, 1440)),
            Some((1920, 0, 2560, 1440))
        );
        assert_eq!(
            clip_rect((-10, -10, 100, 100), (1920, 1080)),
            Some((0, 0, 90, 90))
        );
        assert_eq!(clip_rect((2000, 0, 100, 100), (1920, 1080)), None);
    }

    #[test]
    fn encodes_bgra_with_padding() {
        // 3x2 pixels, pitch com 4 bytes de sobra por linha.
        let (w, h, pitch) = (3u32, 2u32, 16usize);
        let mut buf = vec![0u8; pitch * h as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = y * pitch + x * 4;
                buf[i..i + 4].copy_from_slice(&[255, 0, 0, 255]); // azul em BGRA
            }
        }
        let (url, ow, oh) = encode_bgra(&buf, w, h, pitch).unwrap();
        assert!(url.starts_with("data:image/jpeg;base64,"));
        assert_eq!((ow, oh), (3, 2));
    }
}
