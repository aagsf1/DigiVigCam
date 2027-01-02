//! O cofre só é lido ao abrir, e a lista enviada à tela nunca traz senhas.
use digivigcam::config::Config;
use digivigcam::ponte::{Central, Cofre};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[allow(clippy::type_complexity)]
#[derive(Clone, Default)]
struct Falso(Arc<(Mutex<HashMap<u32, String>>, AtomicUsize, AtomicUsize)>);
impl Cofre for Falso {
    fn ler(&self, id: u32) -> Option<String> {
        self.0 .1.fetch_add(1, Ordering::SeqCst);
        self.0 .0.lock().unwrap().get(&id).cloned()
    }
    fn gravar(&self, id: u32, s: &str) -> Result<(), String> {
        self.0 .2.fetch_add(1, Ordering::SeqCst);
        self.0 .0.lock().unwrap().insert(id, s.into());
        Ok(())
    }
    fn apagar(&self, id: u32) {
        self.0 .0.lock().unwrap().remove(&id);
    }
}

fn lista(ids: &[u32], senha: &str) -> String {
    let v: Vec<_> = ids.iter().map(|id| serde_json::json!({"id":id,"nome":"x","ip":"127.0.0.1","porta":1,"usuario":"ver","familia":"uniview","senha":senha})).collect();
    serde_json::to_string(&v).unwrap()
}

#[tokio::test]
async fn cofre_lido_so_ao_abrir() {
    let cofre = Falso::default();
    let salvo = Arc::new(Mutex::new(Config::default()));
    let abrir = |cfg: Config| {
        let s = salvo.clone();
        let gravar = move |c: &Config| {
            *s.lock().unwrap() = c.clone();
            Ok(())
        };
        Central::nova(cfg, Box::new(cofre.clone()), Box::new(gravar), std::env::temp_dir(), tokio::runtime::Handle::current())
    };
    let c = abrir(Config::default());
    assert_eq!(c.atender("POST", "/api/cameras", lista(&[1, 2, 3], "segredo").as_bytes()).await.codigo, 200);
    // A mesma senha digitada de novo não é regravada.
    assert_eq!(c.atender("POST", "/api/cameras", lista(&[1, 2, 3], "segredo").as_bytes()).await.codigo, 200);
    assert_eq!(cofre.0 .2.load(Ordering::SeqCst), 3);
    // Sem senha no formulário: mantém a guardada. A câmera 3 sai, e a senha dela também.
    assert_eq!(c.atender("POST", "/api/cameras", lista(&[1, 2], "").as_bytes()).await.codigo, 200);
    let r = String::from_utf8(c.atender("GET", "/api/cameras", b"").await.corpo).unwrap();
    assert_eq!(r.matches("\"temSenha\":true").count(), 2);
    assert!(!r.contains("segredo"));
    assert_eq!(cofre.0 .0.lock().unwrap().len(), 2);
    assert_eq!(cofre.0 .1.load(Ordering::SeqCst), 0);
    // Reabrir: uma leitura por câmera.
    let cfg = salvo.lock().unwrap().clone();
    let c = abrir(cfg);
    let r = String::from_utf8(c.atender("GET", "/api/cameras", b"").await.corpo).unwrap();
    assert_eq!(r.matches("\"temSenha\":true").count(), 2);
    assert_eq!(cofre.0 .1.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn login_recusado_so_se_repete_ao_salvar() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let porta = l.local_addr().unwrap().port();
    let logins = Arc::new(AtomicUsize::new(0));
    let n = logins.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let n = n.clone();
            tokio::spawn(async move {
                let mut b = vec![0; 4096];
                while let Ok(t @ 1..) = s.read(&mut b).await {
                    let p = String::from_utf8_lossy(&b[..t]).into_owned();
                    n.fetch_add(p.matches("Authorization:").count(), Ordering::SeqCst);
                    let cseq = p.lines().find(|l| l.starts_with("CSeq")).unwrap_or("CSeq: 1").to_string();
                    let r = format!("RTSP/1.0 401 Unauthorized\r\n{cseq}\r\nWWW-Authenticate: Digest realm=\"c\", nonce=\"1\"\r\n\r\n");
                    s.write_all(r.as_bytes()).await.unwrap();
                }
            });
        }
    });
    let c = Central::nova(Config::default(), Box::new(Falso::default()), Box::new(|_: &Config| Ok(())), std::env::temp_dir(), tokio::runtime::Handle::current());
    let corpo = lista(&[1], "errada").replace("\"porta\":1", &format!("\"porta\":{porta}"));
    let espera = || tokio::time::sleep(std::time::Duration::from_millis(300));
    c.atender("POST", "/api/cameras", corpo.as_bytes()).await;
    espera().await;
    assert_eq!(logins.load(Ordering::SeqCst), 1);
    for f in ["principal", "secundario", "principal"] {
        assert_eq!(c.atender("POST", &format!("/api/fluxo/1/{f}"), b"").await.codigo, 200);
        espera().await;
    }
    assert_eq!(logins.load(Ordering::SeqCst), 1);
    // Sem PTZ, o programa não consulta a câmera; marcar ou desmarcar não refaz a conexão.
    for tem in [false, true, false] {
        let mut v: serde_json::Value = serde_json::from_str(&corpo).unwrap();
        v[0]["ptz"] = tem.into();
        v[0]["senha"] = "".into();
        assert_eq!(c.atender("POST", "/api/cameras", v.to_string().as_bytes()).await.codigo, 200);
        let r: serde_json::Value = serde_json::from_slice(&c.atender("GET", "/api/cameras", b"").await.corpo).unwrap();
        assert_eq!(r[0]["ptz"], tem);
        // Um pedido de movimento sem consulta prévia não chega à câmera: 404 sem PTZ, 502 com PTZ.
        assert_eq!(c.atender("POST", "/api/ptz/1/0/0/0", b"").await.codigo, if tem { 502 } else { 404 });
    }
    espera().await;
    assert_eq!(logins.load(Ordering::SeqCst), 1);
    c.atender("POST", "/api/cameras", corpo.as_bytes()).await;
    espera().await;
    assert_eq!(logins.load(Ordering::SeqCst), 2);
}
