//! Embute ícone, versão e manifesto no .exe (só quando o destino é Windows).
fn main() {
    println!("cargo:rerun-if-changed=assets/digivigcam.manifest");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set_manifest_file("assets/digivigcam.manifest")
            .set("ProductName", "DigiVigCam")
            .set("FileDescription", "DigiVigCam - câmeras da casa em um só programa")
            .set("CompanyName", "Ary S. Filho")
            .set("LegalCopyright", "Copyright (c) 2026 Ary S. Filho. Licença MIT.")
            .set("OriginalFilename", "digivigcam.exe");
        if let Err(e) = res.compile() {
            // Sem o compilador de recursos (verificação feita fora do Windows) o programa ainda compila.
            println!("cargo:warning=recursos do Windows não embutidos: {e}");
        }
    }
}
