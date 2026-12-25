fn main() {
    tauri_build::build();
    // O binário de teste do crate também importa símbolos de comctl32 (via
    // `windows`); sem o manifest com Common-Controls v6 o Windows carrega a
    // v5 e o exe de teste nem inicia (STATUS_ENTRYPOINT_NOT_FOUND).
    #[cfg(target_os = "windows")]
    {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests.manifest");
        println!("cargo:rerun-if-changed=tests.manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }
}
