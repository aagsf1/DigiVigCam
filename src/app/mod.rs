//! Aplicativo do Windows: uma janela com a tela em HTML dentro do WebView2.
mod bandeja;
mod cofre;
mod escolha;
mod inicio;

use digivigcam::config::Config;
use digivigcam::ponte::{Central, Cofre};
use digivigcam::vigia::Aviso;
use std::borrow::Cow;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{EventLoopBuilderExtWindows, IconExtWindows, WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Fullscreen, Icon, WindowBuilder};
use windows::core::{w, HSTRING};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_SYSTEM_REQUIRED};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, MSG, SW_SHOWNORMAL};
use wry::{http, WebContext, WebViewBuilder};

enum Ev {
    TelaCheia(bool),
    AbrirGravacoes,
    /// Mostra a janela de novo.
    Mostrar,
    /// Situação a cada segundo: se há gravação, avisos novos e câmeras fora do ar.
    Situacao(bool, Vec<Aviso>, Vec<String>),
    IniciarComWindows,
    Sair,
}

fn pasta(base: Option<PathBuf>) -> PathBuf {
    base.unwrap_or_else(std::env::temp_dir).join("DigiVigCam")
}

fn arquivo_config() -> PathBuf {
    pasta(dirs::config_dir()).join("config.json")
}

/// Um arquivo ilegível é preservado como .invalido em vez de ser sobrescrito.
fn ler_config() -> Config {
    let arq = arquivo_config();
    let Ok(texto) = std::fs::read_to_string(&arq) else { return Config::default() };
    match serde_json::from_str::<Config>(&texto) {
        Ok(c) if c.validar().is_ok() => c,
        _ => {
            let _ = std::fs::rename(&arq, arq.with_extension("json.invalido"));
            Config::default()
        }
    }
}

fn gravar_config(c: &Config) -> Result<(), String> {
    let arq = arquivo_config();
    let gravar = || -> std::io::Result<()> {
        if let Some(p) = arq.parent() {
            std::fs::create_dir_all(p)?;
        }
        let tmp = arq.with_extension("json.novo");
        std::fs::write(&tmp, serde_json::to_vec_pretty(c)?)?;
        std::fs::rename(&tmp, &arq)
    };
    gravar().map_err(|e| format!("Não foi possível salvar o cadastro: {e}"))
}

fn avisar(texto: &str) {
    // SAFETY: textos válidos durante a chamada.
    unsafe { MessageBoxW(None, &HSTRING::from(texto), w!("DigiVigCam"), MB_OK | MB_ICONERROR) };
}

/// `oculto`: começa só na bandeja.
fn iniciar(oculto: bool) -> Result<(), String> {
    let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    let central = Central::nova(ler_config(), Box::new(cofre::CofreWindows), Box::new(gravar_config), pasta(dirs::video_dir()), rt.handle().clone());

    let dono = central.clone();
    // O instalador e uma segunda abertura do programa falam com este por mensagens próprias do Windows.
    let (abrir, sair) = (bandeja::mensagem(bandeja::ABRIR), bandeja::mensagem(bandeja::SAIR));
    let destino = Rc::new(RefCell::new(None::<EventLoopProxy<Ev>>));
    let d = destino.clone();
    let eventos = EventLoopBuilder::<Ev>::with_user_event()
        .with_msg_hook(move |m| {
            // SAFETY: o tao passa um MSG válido durante a chamada.
            let n = unsafe { (*m.cast::<MSG>()).message };
            if n == 0 || (n != abrir && n != sair) {
                return false;
            }
            if let Some(p) = d.borrow().as_ref() {
                let _ = p.send_event(if n == abrir { Ev::Mostrar } else { Ev::Sair });
            }
            true
        })
        .build();
    let proxy = eventos.create_proxy();
    *destino.borrow_mut() = Some(proxy.clone());

    // Gravando, o computador não entra em suspensão sozinho; a tela pode apagar normalmente.
    let (vigia, p) = (central.clone(), proxy.clone());
    std::thread::spawn(move || loop {
        let gravando = vigia.gravando();
        vigia.poupar();
        if gravando {
            // SAFETY: sem ponteiros; só reinicia a contagem de inatividade do Windows.
            unsafe { SetThreadExecutionState(ES_SYSTEM_REQUIRED) };
        }
        let (avisos, fora) = vigia.vigiar(std::time::Instant::now());
        if p.send_event(Ev::Situacao(gravando, avisos, fora)).is_err() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    });
    // Sem o ícone não haveria como voltar à janela: nesse caso, o X encerra o programa.
    let mut icone = bandeja::criar(&proxy);
    let oculto = oculto && icone.is_some();
    dono.pausar(oculto);
    let janela = WindowBuilder::new()
        .with_title("DigiVigCam")
        // O instalador encontra a janela por esta classe, para pedir que ela feche.
        .with_window_classname("DigiVigCamJanela")
        .with_window_icon(Icon::from_resource(1, None).ok())
        .with_inner_size(LogicalSize::new(1280.0, 760.0))
        .with_min_inner_size(LogicalSize::new(640.0, 420.0))
        .with_visible(!oculto)
        .build(&eventos)
        .map_err(|e| e.to_string())?;

    let dona = janela.hwnd() as isize;
    dono.definir_escolha(Box::new(move |nome| escolha::salvar_como(dona, nome)));

    let mut contexto = WebContext::new(Some(pasta(dirs::data_local_dir()).join("webview")));
    let alca = rt.handle().clone();
    let construtor = WebViewBuilder::new_with_web_context(&mut contexto);
    #[cfg(feature = "teste-janela")]
    let construtor = wry::WebViewBuilderExtWindows::with_additional_browser_args(construtor, "--remote-debugging-port=9222");
    let webview = construtor
        .with_asynchronous_custom_protocol("cam".into(), move |_, pedido, resposta| {
            let central = central.clone();
            alca.spawn(async move {
                let r = central.atender(pedido.method().as_str(), pedido.uri().path(), pedido.body()).await;
                let r = http::Response::builder()
                    .status(r.codigo)
                    .header("Content-Type", r.tipo)
                    .header("Cache-Control", "no-store")
                    .body(Cow::<[u8]>::Owned(r.corpo))
                    .unwrap_or_default();
                resposta.respond(r);
            });
        })
        .with_ipc_handler(move |pedido| {
            let _ = match pedido.body().as_str() {
                "tela-cheia" => proxy.send_event(Ev::TelaCheia(true)),
                "gravacoes" => proxy.send_event(Ev::AbrirGravacoes),
                "janela" => proxy.send_event(Ev::TelaCheia(false)),
                _ => Ok(()),
            };
        })
        // A janela só mostra a própria tela; qualquer outro endereço é recusado.
        .with_navigation_handler(|url| url.starts_with("http://cam.localhost/") || url.starts_with("cam://"))
        .with_url("cam://localhost/")
        .build(&janela)
        .map_err(|e| format!("Não foi possível abrir o WebView2: {e}"))?;

    if oculto {
        let _ = webview.set_visible(false);
    }

    let mut dica = String::new();
    eventos.run(move |ev, _, fluxo| {
        // Mantém a janela, o WebView e o Tokio vivos enquanto o programa roda.
        let _ = (&webview, &rt);
        *fluxo = ControlFlow::Wait;
        match ev {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                janela.set_visible(false);
                if icone.is_some() {
                    let _ = webview.evaluate_script("soltarPtz(); encherMosaico(false)");
                    let _ = webview.set_visible(false);
                    dono.pausar(true);
                } else {
                    dono.encerrar();
                    *fluxo = ControlFlow::Exit;
                }
            }
            Event::UserEvent(Ev::Mostrar) => {
                dono.pausar(false);
                let _ = webview.set_visible(true);
                janela.set_visible(true);
                janela.set_minimized(false);
                janela.set_focus();
            }
            Event::UserEvent(Ev::Situacao(gravando, avisos, fora)) => {
                if let Some((i, _)) = &icone {
                    let nova = bandeja::dica(gravando, &fora);
                    if nova != dica && i.set_tooltip(Some(&nova)).is_ok() {
                        dica = nova;
                    }
                    for a in &avisos {
                        let _mostrado = bandeja::notificar(i, a);
                        #[cfg(feature = "teste-janela")]
                        let _ = webview.evaluate_script(&format!("(window.avisos??=[]).push({:?})", format!("{_mostrado}|{}|{}", a.titulo, a.texto)));
                    }
                }
            }
            Event::UserEvent(Ev::IniciarComWindows) => {
                if let Some((_, item)) = &icone {
                    let r = inicio::definir(item.is_checked());
                    item.set_checked(inicio::ativo());
                    if let Err(e) = r {
                        avisar(e);
                    }
                }
            }
            Event::UserEvent(Ev::Sair) => {
                icone.take();
                janela.set_visible(false);
                dono.encerrar();
                *fluxo = ControlFlow::Exit;
            }
            Event::UserEvent(Ev::AbrirGravacoes) => {
                let pasta = dono.pasta();
                let _ = std::fs::create_dir_all(&pasta);
                // SAFETY: textos válidos durante a chamada.
                unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(pasta.as_path()), None, None, SW_SHOWNORMAL) };
            }
            Event::UserEvent(Ev::TelaCheia(sim)) => {
                janela.set_fullscreen(sim.then_some(Fullscreen::Borderless(None)));
            }
            _ => {}
        }
    })
}

/// Usado pelo desinstalador quando a pessoa pede para apagar tudo: senhas, cadastro e dados da tela.
fn apagar_dados() {
    for c in ler_config().cameras {
        cofre::CofreWindows.apagar(c.id);
    }
    let _ = std::fs::remove_dir_all(pasta(dirs::config_dir()));
    let _ = std::fs::remove_dir_all(pasta(dirs::data_local_dir()));
}

pub fn executar() {
    let argumento = std::env::args().nth(1);
    let oculto = argumento.as_deref() == Some(inicio::ARGUMENTO);
    if argumento.as_deref() == Some("--apagar-dados") {
        return apagar_dados();
    }
    if !bandeja::unica() {
        if !oculto {
            bandeja::chamar_aberto();
        }
        return;
    }
    if let Err(e) = iniciar(oculto) {
        avisar(&e);
    }
}
