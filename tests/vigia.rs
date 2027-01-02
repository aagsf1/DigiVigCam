//! Aviso de câmera fora do ar com a janela oculta: a câmera sem gravação é conferida só pela porta, sem login.
use digivigcam::config::Config;
use digivigcam::ponte::{Central, Cofre};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct Nenhum;
impl Cofre for Nenhum {
    fn ler(&self, _: u32) -> Option<String> {
        Some("x".into())
    }
    fn gravar(&self, _: u32, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn apagar(&self, _: u32) {}
}

/// O tempo do vigia anda 5 s por passo; o da rede, 20 ms.
async fn passar(c: &Central, t: &mut Instant, segundos: u64) -> Vec<String> {
    let mut v = vec![];
    for _ in 0..segundos / 5 {
        *t += Duration::from_secs(5);
        v.extend(c.vigiar(*t).0.into_iter().map(|a| a.titulo));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    v
}

#[tokio::test(flavor = "multi_thread")]
async fn janela_oculta_queda_volta_e_suspensao() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let porta = l.local_addr().unwrap().port();
    let (conexoes, recebidos) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let atender = |l: TcpListener| {
        let (n, r) = (conexoes.clone(), recebidos.clone());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                n.fetch_add(1, Ordering::SeqCst);
                r.fetch_add(s.read(&mut [0; 64]).await.unwrap_or(0), Ordering::SeqCst);
            }
        })
    };
    let cfg: Config = serde_json::from_value(serde_json::json!({"cameras":[{"id":1,"nome":"Portão","ip":"127.0.0.1","porta":porta,"usuario":"ver","familia":"uniview"}]})).unwrap();
    let c = Central::nova(cfg, Box::new(Nenhum), Box::new(|_: &Config| Ok(())), std::env::temp_dir(), tokio::runtime::Handle::current());
    // Logo ao abrir, antes de qualquer tentativa terminar: o vídeo da tela não é necessário e para.
    c.pausar(true);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let camera = atender(l);
    let mut t = Instant::now();
    assert!(passar(&c, &mut t, 600).await.is_empty());
    let n = conexoes.load(Ordering::SeqCst);
    assert!((28..=33).contains(&n), "{n} conexões em 10 min");
    // O computador dorme por 8 horas.
    t += Duration::from_secs(8 * 3600);
    assert!(passar(&c, &mut t, 300).await.is_empty());
    // A câmera desliga.
    camera.abort();
    let _ = camera.await;
    assert_eq!(passar(&c, &mut t, 600).await, ["Portão está fora do ar"]);
    assert_eq!(c.vigiar(t).1, ["Portão"]);
    // Dormir com a câmera fora não a dá como de volta.
    t += Duration::from_secs(3600);
    assert!(passar(&c, &mut t, 300).await.is_empty());
    // Volta.
    let _camera = atender(TcpListener::bind(("127.0.0.1", porta)).await.unwrap());
    assert_eq!(passar(&c, &mut t, 300).await, ["Portão voltou"]);
    assert!(c.vigiar(t).1.is_empty());
    // Nada além da abertura da conexão, a não ser o que o vídeo da tela mandou antes de parar.
    assert!(recebidos.load(Ordering::SeqCst) <= 64);
}

const SDP: &str = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=x\r\nt=0 0\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1;profile-level-id=4d002a;sprop-parameter-sets=Z00AKp2oHgCJ+WbgICAoAAADAAgAAAMAfCA=,aO48gA==\r\na=control:trackID=1\r\n";

/// Câmera simulada que pede login e manda 10 quadros-chave por segundo dentro da conexão RTSP. Cai ao ser descartada.
async fn filmar(mut s: tokio::net::TcpStream) -> std::io::Result<()> {
    let (mut b, mut tocando, mut seq) = (Vec::new(), false, 0u16);
    loop {
        let lido = tokio::time::timeout(Duration::from_millis(100), s.read_buf(&mut b)).await;
        if matches!(lido, Ok(Ok(0) | Err(_))) {
            return Ok(());
        }
        while let Some(fim) = b.windows(4).position(|w| w == b"\r\n\r\n") {
            let p = String::from_utf8_lossy(&b[..fim]).into_owned();
            b.drain(..fim + 4);
            let campo = |n: &str| p.lines().find_map(|l| l.strip_prefix(n)).unwrap_or("").trim().to_string();
            let cseq = campo("CSeq:");
            let r = if p.starts_with("DESCRIBE") && campo("Authorization:").is_empty() {
                format!("RTSP/1.0 401 -\r\nCSeq: {cseq}\r\nWWW-Authenticate: Digest realm=\"c\", nonce=\"1\"\r\n\r\n")
            } else if p.starts_with("DESCRIBE") {
                format!("RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{SDP}", SDP.len())
            } else {
                tocando |= p.starts_with("PLAY");
                let transporte = if p.starts_with("SETUP") { format!("Transport: {}\r\n", campo("Transport:")) } else { String::new() };
                format!("RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nSession: 1\r\n{transporte}\r\n")
            };
            s.write_all(r.as_bytes()).await?;
        }
        if tocando {
            seq += 1;
            let mut q = vec![b'$', 0, 0, 16, 0x80, 0xe0];
            q.extend(seq.to_be_bytes());
            q.extend((u32::from(seq) * 9000).to_be_bytes());
            q.extend([0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00]);
            s.write_all(&q).await?;
        }
    }
}

async fn camera(l: TcpListener) {
    let mut abertas = tokio::task::JoinSet::new();
    while let Ok((s, _)) = l.accept().await {
        abertas.spawn(filmar(s));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn video_e_gravacao_contam_como_sinal() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let porta = l.local_addr().unwrap().port();
    let pasta = std::env::temp_dir().join(format!("digivigcam-vigia-{}", std::process::id()));
    let cfg: Config = serde_json::from_value(serde_json::json!({"cameras":[{"id":1,"nome":"Portão","ip":"127.0.0.1","porta":porta,"usuario":"ver","familia":"uniview"}],"gravacao":{"continuas":[1],"pasta":pasta}})).unwrap();
    let ligada = tokio::spawn(camera(l));
    let c = Central::nova(cfg, Box::new(Nenhum), Box::new(|_: &Config| Ok(())), std::env::temp_dir(), tokio::runtime::Handle::current());
    // Adianta o relógio do vigia até pouco antes do limite: só um sinal dos últimos segundos evita o aviso.
    let adiantar = |s: u64| {
        let agora = Instant::now();
        (1..=s / 2).flat_map(|n| c.vigiar(agora + Duration::from_secs(2 * n)).0).collect::<Vec<_>>()
    };
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(adiantar(58), []);
    // Janela oculta: segue só a conexão da gravação.
    c.pausar(true);
    c.poupar();
    assert!(c.gravando());
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(adiantar(58), []);
    ligada.abort();
    let _ = ligada.await;
    let v = adiantar(66);
    assert!(v.len() == 1 && v[0].titulo == "Portão está fora do ar" && v[0].texto.contains("gravação dela está parada"), "{v:?}");
    c.encerrar();
    let _ = std::fs::remove_dir_all(pasta);
}
