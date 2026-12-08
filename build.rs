fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");

    #[cfg(target_os = "windows")]
    {
        if std::path::Path::new("assets/icon.ico").exists() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/icon.ico");
            res.compile().expect("No se pudo incrustar assets/icon.ico en el ejecutable");
        }
    }

    // Usar el estilo "fluent" para una apariencia nativa de Windows 11
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into());

    slint_build::compile_with_config("ui/app-window.slint", config)
        .expect("Error al compilar la interfaz Slint");
}
