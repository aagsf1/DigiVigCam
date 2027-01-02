//! Senha recusada: avisa e para, sem insistir (insistir pode bloquear a conta na câmera).
use digivigcam::config::{Camera, Familia, Fluxo};
use digivigcam::video::{manter, Fila};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[tokio::test]
async fn senha_recusada_nao_e_repetida() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let porta = l.local_addr().unwrap().port();
    let tentativas = Arc::new(AtomicUsize::new(0));
    let n = tentativas.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let n = n.clone();
            tokio::spawn(async move {
                let (r, mut w) = s.into_split();
                let mut linhas = BufReader::new(r).lines();
                let mut seq = String::new();
                while let Ok(Some(l)) = linhas.next_line().await {
                    if let Some(v) = l.strip_prefix("CSeq: ") {
                        seq = v.to_string();
                    } else if l.starts_with("Authorization:") {
                        n.fetch_add(1, Ordering::SeqCst);
                    } else if l.is_empty() {
                        let r = format!("RTSP/1.0 401 Unauthorized\r\nCSeq: {seq}\r\nWWW-Authenticate: Digest realm=\"cam\", nonce=\"abc\"\r\n\r\n");
                        let _ = w.write_all(r.as_bytes()).await;
                    }
                }
            });
        }
    });
    let cam = Camera { id: 1, nome: "Teste".into(), ip: "127.0.0.1".parse().unwrap(), porta, usuario: "ver".into(), familia: Familia::Uniview, ptz: None, som: false };
    let fila = Arc::new(Fila::default());
    tokio::time::timeout(Duration::from_secs(5), manter(cam, Fluxo::Secundario, "segredo".into(), fila.clone())).await.expect("deveria parar");
    assert_eq!(tentativas.load(Ordering::SeqCst), 1);
    let pacote = fila.proximas(Duration::from_millis(10)).await;
    let texto = String::from_utf8_lossy(&pacote);
    assert!(texto.contains("recusou o usuário “ver”") && texto.contains("401 Unauthorized") && !texto.contains("segredo"), "{texto}");
}

/// Câmera do CareCam: login Basic e, nesta, sem vídeo secundário.
#[tokio::test]
async fn sem_secundario_o_mosaico_pede_o_principal() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let porta = l.local_addr().unwrap().port();
    let (tx, mut pedidos) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let tx = tx.clone();
            tokio::spawn(async move {
                let (r, mut w) = s.into_split();
                let mut linhas = BufReader::new(r).lines();
                let (mut seq, mut caminho, mut login) = (String::new(), String::new(), String::new());
                while let Ok(Some(l)) = linhas.next_line().await {
                    if l.starts_with("DESCRIBE ") {
                        caminho = l.split(' ').nth(1).unwrap().rsplit('/').next().unwrap().to_string();
                    } else if let Some(v) = l.strip_prefix("CSeq: ") {
                        seq = v.to_string();
                    } else if let Some(v) = l.strip_prefix("Authorization: ") {
                        login = v.to_string();
                    } else if l.is_empty() {
                        let r = if login.is_empty() {
                            format!("RTSP/1.0 401 Unauthorized\r\nCSeq: {seq}\r\nWWW-Authenticate: Basic realm=\"cam\"\r\n\r\n")
                        } else {
                            let _ = tx.send((caminho.clone(), login.clone()));
                            format!("RTSP/1.0 404 Not Found\r\nCSeq: {seq}\r\n\r\n")
                        };
                        let _ = w.write_all(r.as_bytes()).await;
                    }
                }
            });
        }
    });
    let cam = Camera { id: 1, nome: "Teste".into(), ip: "127.0.0.1".parse().unwrap(), porta, usuario: "ver".into(), familia: Familia::Ygtek, ptz: None, som: false };
    let t = tokio::spawn(manter(cam, Fluxo::Secundario, "certa".into(), Arc::new(Fila::default())));
    for esperado in ["profile1", "profile0", "profile1"] {
        let (caminho, login) = tokio::time::timeout(Duration::from_secs(5), pedidos.recv()).await.unwrap().unwrap();
        assert_eq!((caminho.as_str(), login.as_str()), (esperado, "Basic dmVyOmNlcnRh"));
    }
    t.abort();
}
