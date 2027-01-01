//! Câmeras falsas por ONVIF e pelo protocolo do VMS: conferem o login e anotam os comandos recebidos.
use base64::prelude::{Engine, BASE64_STANDARD};
use digivigcam::config::{Camera, Familia};
use digivigcam::onvif::Movimento;
use digivigcam::ptz::{Portas, Ptz};
use sha1::{Digest, Sha1};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

type Visto = Arc<Mutex<Vec<String>>>;

fn entre<'a>(s: &'a str, a: &str, b: &str) -> &'a str {
    s.split_once(a).and_then(|(_, r)| r.split_once(b)).map_or("", |(v, _)| v)
}

fn md5(s: String) -> String {
    md5::Md5::digest(s).iter().map(|b| format!("{b:02x}")).collect()
}

/// Login do HTTP (Digest, qop=auth), conferido como a câmera faria.
fn digest_certo(pedido: &str) -> bool {
    let a = entre(pedido, "Authorization: ", "\r\n");
    let v = |n: &str| entre(&format!("{a},"), &format!("{n}="), ",").trim_matches('"').to_string();
    let uri = pedido.split(' ').nth(1).unwrap();
    let ha1 = md5("ver:cam:se&gredo".into());
    a.starts_with("Digest") && v("uri") == uri && v("response") == md5(format!("{ha1}:n1:{}:{}:auth:{}", v("nc"), v("cnonce"), md5(format!("POST:{uri}"))))
}

/// O login só vale com a hora da câmera, que está em 2020. Com `http`, ela exige o login do HTTP.
async fn onvif_falso(com_ptz: bool, http: bool) -> (u16, Visto) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let porta = l.local_addr().unwrap().port();
    let visto = Visto::default();
    let v = visto.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let v = v.clone();
            tokio::spawn(async move {
                let mut b = Vec::new();
                while !String::from_utf8_lossy(&b).ends_with("</s:Envelope>") {
                    if s.read_buf(&mut b).await.unwrap() == 0 {
                        return;
                    }
                }
                let t = String::from_utf8(b).unwrap();
                let x = entre(&t, "<s:Body>", "</s:Body>");
                let criado = entre(&t, "utility-1.0.xsd\">", "<");
                let nonce = BASE64_STANDARD.decode(entre(&t, "Base64Binary\">", "<")).unwrap();
                let certo = BASE64_STANDARD.encode(Sha1::new().chain_update(nonce).chain_update(criado).chain_update("se&gredo").finalize());
                let login = if http { digest_certo(&t) } else { t.contains(&certo) && criado.starts_with("2020-02-29T") };
                let (codigo, r) = if x.contains("GetSystemDateAndTime") {
                    (200, "<UTCDateTime><Time><Hour>10</Hour><Minute>0</Minute><Second>0</Second></Time><Date><Year>2020</Year><Month>2</Month><Day>29</Day></Date></UTCDateTime>".to_string())
                } else if http && !t.contains("Authorization: ") {
                    (401, String::new())
                } else if !login {
                    v.lock().unwrap().push("recusado".into());
                    (400, "<Fault>ter:NotAuthorized</Fault>".to_string())
                } else if x.contains("GetCapabilities") {
                    let ptz = if com_ptz { format!("<PTZ><XAddr>http://10.1.1.1:{porta}/p</XAddr></PTZ>") } else { String::new() };
                    (200, format!("<Capabilities><Media><XAddr>http://10.1.1.1:{porta}/m</XAddr></Media>{ptz}</Capabilities>"))
                } else if x.contains("GetProfiles") {
                    (200, "<R><Profiles token=\"a\"/><Profiles token=\"b\"><PTZConfiguration/></Profiles></R>".to_string())
                } else if x.contains("GetStreamUri") {
                    (200, format!("<R><MediaUri><Uri>rtsp://u:s@10.1.1.1:8554/{}?a=1&amp;b=2</Uri></MediaUri></R>", entre(x, "<ProfileToken>", "<")))
                } else if x.contains("GetNodes") {
                    (200, "<N><ContinuousPanTiltVelocitySpace/></N>".to_string())
                } else {
                    let nome = if x.starts_with("<Stop") { "parar".into() } else { format!("{} {}", entre(x, "<ProfileToken>", "<"), entre(x, "schema\" ", "/>")) };
                    v.lock().unwrap().push(nome);
                    (200, "<ok/>".to_string())
                };
                let r = format!("<?xml version=\"1.0\"?><e:Envelope xmlns:e=\"x\"><e:Body>{r}</e:Body></e:Envelope>");
                let _ = s.write_all(format!("HTTP/1.1 {codigo} x\r\nWWW-Authenticate: Digest realm=\"cam\", nonce=\"n1\", qop=\"auth\"\r\nContent-Length: {}\r\n\r\n{r}", r.len()).as_bytes()).await;
            });
        }
    });
    (porta, visto)
}

async fn dvrip_falso() -> (u16, Visto) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let porta = l.local_addr().unwrap().port();
    let visto = Visto::default();
    let v = visto.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let mut cab = [0u8; 20];
            while s.read_exact(&mut cab).await.is_ok() {
                let tipo = u16::from_le_bytes([cab[14], cab[15]]);
                let mut b = vec![0; u32::from_le_bytes(cab[16..20].try_into().unwrap()) as usize];
                s.read_exact(&mut b).await.unwrap();
                let j: serde_json::Value = serde_json::from_slice(&b[..b.len() - 2]).unwrap();
                let c = &j["OPPTZControl"];
                v.lock().unwrap().push(if tipo == 1000 { "login".into() } else { format!("{} {}", c["Command"].as_str().unwrap(), c["Parameter"]["Preset"]) });
                let r = b"{ \"Ret\" : 100, \"SessionID\" : \"0x0000000A\" }\n\0";
                cab[14..16].copy_from_slice(&(tipo + 1).to_le_bytes());
                cab[16..20].copy_from_slice(&(r.len() as u32).to_le_bytes());
                s.write_all(&cab).await.unwrap();
                s.write_all(r).await.unwrap();
            }
        }
    });
    (porta, visto)
}

fn ptz(senha: &str, onvif: u16, dvrip: Option<u16>) -> Ptz {
    let cam = Camera { id: 1, nome: "x".into(), ip: "127.0.0.1".parse().unwrap(), porta: 554, usuario: "ver".into(), familia: Familia::Uniview, principal: String::new(), secundario: String::new() };
    Ptz::com_portas(cam, senha.into(), Portas { onvif: vec![onvif], dvrip })
}

const DIREITA: Movimento = Movimento { x: 0.5, y: 0.0, zoom: 0.0 };
const PARADO: Movimento = Movimento { x: 0.0, y: 0.0, zoom: 0.0 };

async fn ms(n: u64) {
    tokio::time::sleep(Duration::from_millis(n)).await;
}

#[tokio::test]
async fn onvif_move_e_para_ao_soltar() {
    for http in [false, true] {
        let (porta, visto) = onvif_falso(true, http).await;
        let p = ptz("se&gredo", porta, None);
        let r = p.recursos().await;
        assert!(r["move"] == true && r["zoom"] == false, "{r}");
        p.mover(DIREITA).await.unwrap();
        p.mover(DIREITA).await.unwrap();
        p.mover(PARADO).await.unwrap();
        ms(400).await;
        assert_eq!(*visto.lock().unwrap(), ["b x=\"0.50\" y=\"0.00\"", "parar"]);
    }
}

#[tokio::test]
async fn para_sozinha_se_a_tela_sumir() {
    let (porta, visto) = onvif_falso(true, false).await;
    let p = ptz("se&gredo", porta, None);
    p.recursos().await;
    p.mover(DIREITA).await.unwrap();
    ms(1300).await;
    assert_eq!(visto.lock().unwrap().last().unwrap(), "parar");
    // Também quando a câmera é removida do programa no meio do movimento.
    p.mover(DIREITA).await.unwrap();
    ms(50).await;
    drop(p);
    ms(400).await;
    assert_eq!(visto.lock().unwrap().iter().filter(|v| *v == "parar").count(), 2);
}

#[tokio::test]
async fn senha_recusada_nao_e_repetida() {
    let (porta, visto) = onvif_falso(true, false).await;
    let (outra, visto_outra) = dvrip_falso().await;
    let p = ptz("errada", porta, Some(outra));
    for _ in 0..3 {
        assert!(p.recursos().await["motivo"].as_str().unwrap().contains("recusou o login"));
    }
    assert_eq!(*visto.lock().unwrap(), ["recusado"]);
    assert!(visto_outra.lock().unwrap().is_empty());
}

#[tokio::test]
async fn camera_sem_ptz_nao_mostra_controles() {
    let (porta, _) = onvif_falso(false, false).await;
    assert_eq!(ptz("se&gredo", porta, None).recursos().await["move"], false);
}

#[tokio::test]
async fn sem_onvif_usa_o_protocolo_do_vms() {
    let (porta, visto) = dvrip_falso().await;
    let p = ptz("x", 1, Some(porta));
    assert_eq!(p.recursos().await["move"], true);
    p.mover(DIREITA).await.unwrap();
    p.mover(Movimento { x: 0.0, y: 1.0, zoom: 0.0 }).await.unwrap();
    p.mover(PARADO).await.unwrap();
    ms(400).await;
    assert_eq!(*visto.lock().unwrap(), ["login", "DirectionRight 65535", "DirectionRight -1", "DirectionUp 65535", "DirectionUp -1"]);
}

#[tokio::test]
async fn camera_informa_os_enderecos_do_video() {
    let ip = "127.0.0.1".parse().unwrap();
    for http in [false, true] {
        let (porta, _) = onvif_falso(false, http).await;
        // A primeira porta está fechada.
        let v = digivigcam::onvif::Onvif::novo(ip, "ver", "se&gredo").videos(&[1, porta]).await.unwrap();
        assert_eq!(v.map(String::from), ["rtsp://127.0.0.1:8554/a?a=1&b=2", "rtsp://127.0.0.1:8554/b?a=1&b=2"]);
        let r = digivigcam::onvif::Onvif::novo(ip, "ver", "errada").videos(&[porta]).await;
        assert_eq!(r, Err(digivigcam::onvif::Erro::Recusado));
    }
}
