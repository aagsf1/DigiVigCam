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

/// O tempo do vigia anda 1 s por passo; o da rede, 20 ms.
async fn passar(c: &Central, t: &mut Instant, segundos: u64) -> Vec<String> {
    let mut v = vec![];
    for _ in 0..segundos {
        *t += Duration::from_secs(1);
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
    assert!(passar(&c, &mut t, 120).await.is_empty());
    let n = conexoes.load(Ordering::SeqCst);
    assert!((18..=26).contains(&n), "{n} conexões em 2 min");
    // O computador dorme por 8 horas.
    t += Duration::from_secs(8 * 3600);
    assert!(passar(&c, &mut t, 60).await.is_empty());
    // A câmera desliga.
    camera.abort();
    let _ = camera.await;
    assert_eq!(passar(&c, &mut t, 60).await, ["Portão está fora do ar"]);
    assert_eq!(c.vigiar(t).1, ["Portão"]);
    // Dormir com a câmera fora não a dá como de volta.
    t += Duration::from_secs(3600);
    assert!(passar(&c, &mut t, 60).await.is_empty());
    // Volta.
    let _camera = atender(TcpListener::bind(("127.0.0.1", porta)).await.unwrap());
    assert_eq!(passar(&c, &mut t, 60).await, ["Portão voltou"]);
    assert!(c.vigiar(t).1.is_empty());
    // Nada além da abertura da conexão, a não ser o que o vídeo da tela mandou antes de parar.
    assert!(recebidos.load(Ordering::SeqCst) <= 64);
}

const SDP: &str = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=x\r\nt=0 0\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1;profile-level-id=4d002a;sprop-parameter-sets=Z00AKp2oHgCJ+WbgICAoAAADAAgAAAMAfCA=,aO48gA==\r\na=control:trackID=1\r\n";

/// Câmera simulada que pede login e manda 10 quadros-chave por segundo dentro da conexão RTSP. Com `congelar`, as conexões
/// já abertas param de enviar sem fechar.
async fn filmar(mut s: tokio::net::TcpStream, congelar: Arc<AtomicUsize>) -> std::io::Result<()> {
    let aberta = congelar.load(Ordering::SeqCst);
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
        if tocando && congelar.load(Ordering::SeqCst) == aberta {
            seq += 1;
            let mut q = vec![b'$', 0, 0, 16, 0x80, 0xe0];
            q.extend(seq.to_be_bytes());
            q.extend((u32::from(seq) * 9000).to_be_bytes());
            q.extend([0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00]);
            s.write_all(&q).await?;
        }
    }
}

async fn camera(l: TcpListener, congelar: Arc<AtomicUsize>) {
    let mut abertas = tokio::task::JoinSet::new();
    while let Ok((s, _)) = l.accept().await {
        abertas.spawn(filmar(s, congelar.clone()));
    }
}

/// Programa aberto há um minuto, com uma câmera no ar.
async fn abrir(porta: u16, oculta: bool, gravando: bool) -> Arc<Central> {
    let pasta = std::env::temp_dir().join(format!("digivigcam-vigia-{}", std::process::id()));
    let continuas: &[u32] = if gravando { &[1] } else { &[] };
    let cfg: Config = serde_json::from_value(serde_json::json!({"cameras":[{"id":1,"nome":"Portão","ip":"127.0.0.1","porta":porta,"usuario":"ver","familia":"uniview"}],"gravacao":{"continuas":continuas,"pasta":pasta}})).unwrap();
    let c = Central::nova(cfg, Box::new(Nenhum), Box::new(|_: &Config| Ok(())), std::env::temp_dir(), tokio::runtime::Handle::current());
    let agora = Instant::now();
    for s in (0..=60).rev().step_by(10) {
        assert_eq!(c.vigiar(agora.checked_sub(Duration::from_secs(s)).unwrap()).0, []);
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    c.pausar(oculta);
    assert_eq!(c.gravando(), gravando);
    c
}

/// Vigia em tempo real até o primeiro aviso ou o limite.
async fn esperar_aviso(c: &Central, limite: u64) -> Option<(f32, digivigcam::vigia::Aviso)> {
    let inicio = Instant::now();
    while inicio.elapsed() < Duration::from_secs(limite) {
        if let Some(a) = c.vigiar(Instant::now()).0.pop() {
            return Some((inicio.elapsed().as_secs_f32(), a));
        }
        c.poupar();
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    None
}

/// Tempos reais, contados do fato, nas três situações de uma câmera.
#[tokio::test(flavor = "multi_thread")]
async fn queda_em_cerca_de_20_s_e_volta_em_cerca_de_10() {
    let caso = |oculta: bool, gravando: bool| async move {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let porta = l.local_addr().unwrap().port();
        let ligada = tokio::spawn(camera(l, Arc::default()));
        let c = abrir(porta, oculta, gravando).await;
        assert_eq!(esperar_aviso(&c, 6).await, None);
        ligada.abort();
        let _ = ligada.await;
        let (queda, a) = esperar_aviso(&c, 40).await.unwrap();
        assert!(a.titulo == "Portão está fora do ar" && a.texto.contains("gravação dela está parada") == gravando, "{a:?}");
        let _ligada = tokio::spawn(camera(TcpListener::bind(("127.0.0.1", porta)).await.unwrap(), Arc::default()));
        let (volta, a) = esperar_aviso(&c, 40).await.unwrap();
        println!("oculta={oculta} gravando={gravando}: queda em {queda:.1} s, volta em {volta:.1} s");
        assert_eq!(a.titulo, "Portão voltou");
        assert!((14.0..=22.0).contains(&queda) && volta <= 13.0, "queda {queda}, volta {volta}");
        c.encerrar();
    };
    tokio::join!(caso(false, false), caso(true, false), caso(true, true));
}

/// O vídeo para sem a conexão fechar, e o programa reconecta sozinho: o caso mais lento que não pode gerar aviso.
#[tokio::test(flavor = "multi_thread")]
async fn video_travado_que_se_resolve_sozinho_nao_avisa() {
    let caso = |oculta: bool, gravando: bool| async move {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let porta = l.local_addr().unwrap().port();
        let congelar = Arc::new(AtomicUsize::new(0));
        let _ligada = tokio::spawn(camera(l, congelar.clone()));
        let c = abrir(porta, oculta, gravando).await;
        congelar.fetch_add(1, Ordering::SeqCst);
        assert_eq!(esperar_aviso(&c, 26).await, None);
        c.encerrar();
    };
    tokio::join!(caso(false, false), caso(true, true));
}
