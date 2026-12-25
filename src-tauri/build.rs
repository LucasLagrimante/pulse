fn main() {
    tauri_build::build();
    // O binário de teste do crate também importa símbolos de comctl32 (via
    // `windows`); sem o manifest com Common-Controls v6 o Windows carrega a
    // v5 e o exe de teste nem inicia (STATUS_ENTRYPOINT_NOT_FOUND).
    // Só vale no passo de teste: `rustc-link-arg` atinge todos os targets e o
    // app já recebe o RT_MANIFEST do `resource.lib` do tauri — dois manifests
    // fazem o CVTRES falhar (CVT1100). O `rust-check.sh` exporta a env no test.
    println!("cargo:rerun-if-env-changed=PULSE_TEST_MANIFEST");
    #[cfg(target_os = "windows")]
    if std::env::var_os("PULSE_TEST_MANIFEST").is_some() {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests.manifest");
        println!("cargo:rerun-if-changed=tests.manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }
}
