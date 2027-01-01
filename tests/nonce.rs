//! Câmera que só aceita cada nonce uma vez: o login precisa continuar valendo em SETUP e PLAY,
//! sem que uma senha errada seja enviada mais de uma vez.
use digivigcam::config::{Camera, Familia, Fluxo};
use digivigcam::video::{manter, Fila};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const SDP: &str = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=x\r\nt=0 0\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 H265/90000\r\na=control:trackID=1\r\n";

/// Devolve os pedidos que chegaram com login, na ordem, e se foram aceitos.
async fn pedidos(senha_certa: bool) -> Vec<(String, bool)> {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let porta = l.local_addr().unwrap().port();
    let vistos = Arc::new(Mutex::new(Vec::new()));
    let v = vistos.clone();
    tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        let (r, mut w) = s.into_split();
        let mut linhas = BufReader::new(r).lines();
        let (mut metodo, mut seq, mut login, mut transporte) = Default::default();
        let mut n = 0u32;
        let mut valido = false;
        while let Ok(Some(l)) = linhas.next_line().await {
            if let Some(x) = l.strip_prefix("CSeq: ") {
                seq = x.to_string();
            } else if let Some(x) = l.strip_prefix("Authorization: ") {
                login = x.to_string();
            } else if let Some(x) = l.strip_prefix("Transport: ") {
                transporte = x.to_string();
            } else if !l.is_empty() {
                if l.ends_with("RTSP/1.0") {
                    metodo = l.split(' ').next().unwrap().to_string();
                }
            } else {
                assert!(login.is_empty() || login.find("nonce=") < login.find("uri="), "{login}");
                let ok = valido && senha_certa && login.contains(&format!("nonce=\"{n:032x}\""));
                if !login.is_empty() {
                    v.lock().unwrap().push((metodo.clone(), ok));
                }
                valido = !ok;
                let r = if !ok {
                    n += 1;
                    // Mesmo formato de uma câmera real, inclusive o espaço e as aspas em stale.
                    format!("RTSP/1.0 401 ClientUnAuthorized\r\nCSeq: {seq}\r\nWWW-Authenticate: Digest realm=\"cam\",nonce=\"{n:032x}\", stale=\"FALSE\"\r\n\r\n")
                } else if metodo == "DESCRIBE" {
                    format!("RTSP/1.0 200 OK\r\nCSeq: {seq}\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{SDP}", SDP.len())
                } else {
                    format!("RTSP/1.0 200 OK\r\nCSeq: {seq}\r\nSession: 1\r\nTransport: {transporte}\r\n\r\n")
                };
                w.write_all(r.as_bytes()).await.unwrap();
                login.clear();
            }
        }
    });
    let cam = Camera { id: 1, nome: "Teste".into(), ip: "127.0.0.1".parse().unwrap(), porta, usuario: "ver".into(), familia: Familia::Uniview, principal: String::new(), secundario: String::new() };
    let _ = tokio::time::timeout(Duration::from_millis(700), manter(cam, Fluxo::Principal, "segredo".into(), Arc::new(Fila::default()))).await;
    let r = vistos.lock().unwrap().clone();
    r
}

#[tokio::test]
async fn nonce_de_uso_unico_chega_ao_play() {
    let p = pedidos(true).await;
    assert!(p.contains(&("PLAY".into(), true)), "{p:?}");
}

#[tokio::test]
async fn senha_errada_e_enviada_uma_so_vez() {
    assert_eq!(pedidos(false).await, [("DESCRIBE".into(), false)]);
}
