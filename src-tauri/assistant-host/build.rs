//! Linux: o sherpa-onnx (feature `shared`) é linkado contra
//! `libsherpa-onnx-c-api.so`/`libonnxruntime.so`, que o Pulse empacota ao lado
//! do executável. O `rpath` que o build script do `sherpa-onnx-sys` emite vale
//! só para o próprio crate dele, então o binário precisa do seu `$ORIGIN`.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    }
}
