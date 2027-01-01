//! O cofre só é lido ao abrir, e a lista enviada à tela nunca traz senhas.
use digivigcam::config::Config;
use digivigcam::ponte::{Central, Cofre};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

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
