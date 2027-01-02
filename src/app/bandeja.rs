//! Ícone perto do relógio, e a garantia de que só um DigiVigCam roda por vez.
use super::{inicio, Ev};
use digivigcam::vigia::Aviso;
use tao::event_loop::EventLoopProxy;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{Shell_NotifyIconW, NIF_INFO, NIIF_INFO, NIIF_WARNING, NIM_MODIFY, NOTIFYICONDATAW};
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

/// Texto que aparece ao pousar o mouse no ícone. O Windows mostra até 127 caracteres.
pub fn dica(gravando: bool, fora: &[String]) -> String {
    let mut t = String::from(if gravando { "DigiVigCam: gravando" } else { "DigiVigCam" });
    if !fora.is_empty() {
        t += &format!("\nFora do ar: {}", fora.join(", "));
    }
    if t.encode_utf16().count() > 127 {
        t = format!("{}\n{} câmeras fora do ar", t.lines().next().unwrap_or_default(), fora.len());
    }
    t
}

/// Copia o que couber, sempre com o zero no fim.
fn copiar(destino: &mut [u16], texto: &str) {
    let mut n = 0;
    for c in texto.chars() {
        if n + c.len_utf16() >= destino.len() {
            break;
        }
        n += c.encode_utf16(&mut destino[n..]).len();
    }
    destino[n] = 0;
}

/// Notificação comum do Windows, ligada ao ícone da bandeja. Devolve se o Windows a aceitou.
pub fn notificar(icone: &TrayIcon, aviso: &Aviso) -> bool {
    let mut d = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(icone.window_handle() as _),
        uFlags: NIF_INFO,
        dwInfoFlags: if aviso.queda { NIIF_WARNING } else { NIIF_INFO },
        ..Default::default()
    };
    copiar(&mut d.szInfoTitle, &aviso.titulo);
    copiar(&mut d.szInfo, &aviso.texto);
    // A tray-icon não informa o número que deu ao ícone, só que eles começam do zero ou do um.
    (0..4).any(|n| {
        d.uID = n;
        // SAFETY: a estrutura vale durante a chamada.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) }.as_bool()
    })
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
