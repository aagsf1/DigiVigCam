//! Ícone perto do relógio, e a garantia de que só um DigiVigCam roda por vez.
use super::{inicio, Ev};
use tao::event_loop::EventLoopProxy;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, LPARAM, WPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, PostMessageW, RegisterWindowMessageW, ASFW_ANY};

pub const ABRIR: &str = "DigiVigCam.Abrir";
/// Usada também pelo instalador (ver installer/digivigcam.nsi).
pub const SAIR: &str = "DigiVigCam.Sair";

/// Número que o Windows reserva para o nome; 0 se falhar.
pub fn mensagem(nome: &str) -> u32 {
    // SAFETY: texto válido durante a chamada.
    unsafe { RegisterWindowMessageW(&HSTRING::from(nome)) }
}

/// O ícone e o item "Iniciar com o Windows".
pub fn criar(proxy: &EventLoopProxy<Ev>) -> Option<(TrayIcon, CheckMenuItem)> {
    let p = proxy.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        let _ = match e.id.0.as_str() {
            "abrir" => p.send_event(Ev::Mostrar),
            "gravacoes" => p.send_event(Ev::AbrirGravacoes),
            "iniciar" => p.send_event(Ev::IniciarComWindows),
            "sair" => p.send_event(Ev::Sair),
            _ => Ok(()),
        };
    }));
    let p = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if matches!(e, TrayIconEvent::DoubleClick { .. }) {
            let _ = p.send_event(Ev::Mostrar);
        }
    }));
    let iniciar = CheckMenuItem::with_id("iniciar", "Iniciar com o Windows", true, inicio::ativo(), None);
    let menu = Menu::new();
    menu.append_items(&[
        &MenuItem::with_id("abrir", "Abrir o DigiVigCam", true, None),
        &MenuItem::with_id("gravacoes", "Abrir gravações", true, None),
        &PredefinedMenuItem::separator(),
        &iniciar,
        &MenuItem::with_id("sair", "Sair", true, None),
    ])
    .ok()?;
    let icone = Icon::from_resource(1, None).ok()?;
    let icone = TrayIconBuilder::new().with_tooltip("DigiVigCam").with_menu(Box::new(menu)).with_icon(icone).build().ok()?;
    Some((icone, iniciar))
}

pub fn unica() -> bool {
    // SAFETY: o mutex vale até o processo terminar; GetLastError vem logo depois da chamada.
    unsafe { CreateMutexW(None, true, w!("Local\\DigiVigCam.Instancia")).is_err() || GetLastError() != ERROR_ALREADY_EXISTS }
}

/// Mostra a janela do programa que já está rodando.
pub fn chamar_aberto() {
    // SAFETY: sem ponteiros além de textos constantes.
    unsafe {
        if let Ok(j) = FindWindowW(w!("DigiVigCamJanela"), PCWSTR::null()) {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = PostMessageW(Some(j), mensagem(ABRIR), WPARAM(0), LPARAM(0));
        }
    }
}
