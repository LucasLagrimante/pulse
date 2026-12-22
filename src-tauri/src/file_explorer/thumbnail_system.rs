//! Miniaturas que dependem do sistema operacional: vídeo, PDF e HEIC.
//!
//! Windows: PDF pelo renderizador nativo (`Windows.Data.Pdf`); vídeo e HEIC pelo
//! Shell, como o Explorer (HEIC e alguns codecs pedem extensões da Store).
//! Linux: ferramentas do sistema, quando instaladas. `None` = fica o ícone.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Video,
    Pdf,
    Heic,
}

impl Kind {
    /// `extension` já em minúsculas. Espelha a lista de `src/explorer/model.ts`.
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension {
            "mp4" | "m4v" | "mov" | "mkv" | "avi" | "webm" | "wmv" | "mpg" | "mpeg" | "3gp" => {
                Some(Self::Video)
            }
            "pdf" => Some(Self::Pdf),
            "heic" | "heif" => Some(Self::Heic),
            _ => None,
        }
    }
}

#[cfg(windows)]
pub use self::windows_impl::{cached, is_cloud_only, render};

#[cfg(not(windows))]
pub use self::unix_impl::{cached, is_cloud_only, render};

#[cfg(windows)]
mod windows_impl {
    use std::fs::Metadata;
    use std::os::windows::fs::MetadataExt;
    use std::path::Path;

    use image::{DynamicImage, RgbImage};
    use windows::core::HSTRING;
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_INCACHEONLY,
        SIIGBF_THUMBNAILONLY,
    };

    use super::Kind;

    // OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS
    const CLOUD_ONLY_ATTRIBUTES: u32 = 0x1000 | 0x0004_0000 | 0x0040_0000;

    /// Arquivo "somente online": ler o conteúdo forçaria o download.
    pub fn is_cloud_only(meta: &Metadata) -> bool {
        meta.file_attributes() & CLOUD_ONLY_ATTRIBUTES != 0
    }

    struct Com(bool);

    impl Com {
        fn init() -> Self {
            // `false` quando a thread já está em outro modo: usa como está.
            Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct Bitmap(HBITMAP);

    impl Drop for Bitmap {
        fn drop(&mut self) {
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }

    pub fn render(path: &Path, side: u32, kind: Kind) -> Result<Option<DynamicImage>, String> {
        let _com = Com::init();
        match kind {
            Kind::Pdf => pdf_first_page(path, side)
                .map(Some)
                .map_err(|e| format!("Falha ao renderizar o PDF: {e}")),
            Kind::Video | Kind::Heic => shell_thumbnail(path, side, SIIGBF_THUMBNAILONLY)
                .map(Some)
                .map_err(|e| format!("O Windows não gerou a miniatura: {e}")),
        }
    }

    /// Só o que o Windows (ou o provedor da nuvem) já tem em cache: não baixa nada.
    pub fn cached(path: &Path, side: u32) -> Option<DynamicImage> {
        let _com = Com::init();
        shell_thumbnail(path, side, SIIGBF_THUMBNAILONLY | SIIGBF_INCACHEONLY).ok()
    }

    fn shell_path(path: &Path) -> HSTRING {
        // O Shell não aceita barra normal no nome de análise.
        HSTRING::from(path.to_string_lossy().replace('/', "\\"))
    }

    fn shell_thumbnail(path: &Path, side: u32, flags: SIIGBF) -> Result<DynamicImage, String> {
        let size = SIZE {
            cx: side as i32,
            cy: side as i32,
        };
        let bitmap = unsafe {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(&shell_path(path), None).map_err(|e| e.to_string())?;
            Bitmap(factory.GetImage(size, flags).map_err(|e| e.to_string())?)
        };
        let (width, height, bgra) =
            crate::custom_dock::icons::read_hbitmap_bits(bitmap.0).ok_or("bitmap ilegível")?;
        // O canal alfa de quadros de vídeo vem zerado: a miniatura é opaca.
        let rgb = bgra
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|px| [px[2], px[1], px[0]])
            .collect();
        RgbImage::from_raw(width, height, rgb)
            .map(DynamicImage::ImageRgb8)
            .ok_or_else(|| "bitmap com tamanho inconsistente".to_string())
    }

    fn pdf_first_page(path: &Path, side: u32) -> Result<DynamicImage, String> {
        let bytes = render_pdf_page(path, side).map_err(|e| e.to_string())?;
        image::load_from_memory(&bytes).map_err(|e| e.to_string())
    }

    fn render_pdf_page(path: &Path, side: u32) -> windows::core::Result<Vec<u8>> {
        let file = StorageFile::GetFileFromPathAsync(&shell_path(path))?.get()?;
        let page = PdfDocument::LoadFromFileAsync(&file)?.get()?.GetPage(0)?;
        let size = page.Size()?;
        let scale = side as f32 / size.Width.max(size.Height).max(1.0);
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth((size.Width * scale).round().max(1.0) as u32)?;
        options.SetDestinationHeight((size.Height * scale).round().max(1.0) as u32)?;

        let stream = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&stream, &options)?
            .get()?;
        let length = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(length)?.get()?;
        let mut bytes = vec![0; length as usize];
        reader.ReadBytes(&mut bytes)?;
        Ok(bytes)
    }
}

#[cfg(not(windows))]
mod unix_impl {
    use std::ffi::OsString;
    use std::fs::{self, Metadata};
    use std::os::unix::fs::DirBuilderExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use image::DynamicImage;

    use super::Kind;
    use crate::services::command;

    const TOOL_TIMEOUT: Duration = Duration::from_secs(10);

    pub fn is_cloud_only(_meta: &Metadata) -> bool {
        false
    }

    pub fn cached(_path: &Path, _side: u32) -> Option<DynamicImage> {
        None
    }

    /// Programa e argumentos; o resultado é sempre gravado em `<dir>/thumb.png`.
    pub(super) fn tool(
        kind: Kind,
        input: &Path,
        dir: &Path,
        side: u32,
    ) -> (&'static str, Vec<OsString>) {
        let output = dir.join("thumb.png");
        let side = OsString::from(side.to_string());
        let input = input.as_os_str().to_owned();
        match kind {
            Kind::Video => (
                "ffmpegthumbnailer",
                vec![
                    "-i".into(),
                    input,
                    "-o".into(),
                    output.into(),
                    "-s".into(),
                    side,
                ],
            ),
            Kind::Pdf => (
                "pdftoppm",
                vec![
                    "-f".into(),
                    "1".into(),
                    "-l".into(),
                    "1".into(),
                    "-singlefile".into(),
                    "-png".into(),
                    "-scale-to".into(),
                    side,
                    input,
                    // O pdftoppm acrescenta o `.png` ao prefixo.
                    dir.join("thumb").into(),
                ],
            ),
            Kind::Heic => (
                "heif-thumbnailer",
                vec!["-s".into(), side, input, output.into()],
            ),
        }
    }

    fn installed(program: &str) -> bool {
        std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(program).is_file()))
    }

    fn private_dir() -> Result<PathBuf, String> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pulse-thumb-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|e| format!("Falha ao criar a pasta temporária: {e}"))?;
        Ok(dir)
    }

    pub fn render(path: &Path, side: u32, kind: Kind) -> Result<Option<DynamicImage>, String> {
        let dir = private_dir()?;
        let (program, args) = tool(kind, path, &dir, side);
        let result = if installed(program) {
            run(program, args, &dir.join("thumb.png")).map(Some)
        } else {
            Ok(None)
        };
        let _ = fs::remove_dir_all(&dir);
        result
    }

    fn run(program: &str, args: Vec<OsString>, output: &Path) -> Result<DynamicImage, String> {
        let mut process = command::c_locale_command(program);
        process.args(args);
        let done = command::run(process, TOOL_TIMEOUT)?;
        if !done.success() {
            return Err(format!(
                "O {program} falhou: {}",
                done.first_error_line().unwrap_or_default()
            ));
        }
        image::open(output).map_err(|e| format!("O {program} não gerou imagem: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_extensions() {
        assert_eq!(Kind::from_extension("mp4"), Some(Kind::Video));
        assert_eq!(Kind::from_extension("mkv"), Some(Kind::Video));
        assert_eq!(Kind::from_extension("pdf"), Some(Kind::Pdf));
        assert_eq!(Kind::from_extension("heic"), Some(Kind::Heic));
        // `.ts` é código TypeScript, não vídeo.
        assert_eq!(Kind::from_extension("ts"), None);
        assert_eq!(Kind::from_extension("png"), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn external_tools_receive_the_file_as_a_single_argument() {
        use std::path::Path;

        let input = Path::new("/tmp/um arquivo; rm -rf.pdf");
        for kind in [Kind::Video, Kind::Pdf, Kind::Heic] {
            let (_, args) = super::unix_impl::tool(kind, input, Path::new("/tmp/saida"), 192);
            assert_eq!(
                args.iter().filter(|a| *a == input.as_os_str()).count(),
                1,
                "{kind:?}"
            );
            assert!(args.iter().any(|a| a == "192"), "{kind:?}");
        }
    }
}
