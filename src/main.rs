#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() {
    app::executar();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("O DigiVigCam é um aplicativo para Windows. Para testar a tela em outro sistema: cargo run --example servir");
}
