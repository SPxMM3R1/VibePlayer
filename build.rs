fn main() {
    println!("cargo:rerun-if-changed=recursos/VibePlayer.ico");
    // El icono y los datos de versión del .exe necesitan el compilador de recursos de Microsoft; está en GitHub Actions.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("recursos/VibePlayer.ico")
            .set("ProductName", "VibePlayer")
            .set("FileDescription", "VibePlayer")
            .set_language(0x0C0A);
        if let Err(e) = r.compile() {
            println!("cargo:warning=Sin icono en el ejecutable: {e}")
        }
    }
}
