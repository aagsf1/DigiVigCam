//! Só para desenvolvimento: abre a tela num navegador comum, em 127.0.0.1, com as senhas em memória.
//! Uso: cargo run --example servir -- cameras.json
//! SENHA_TESTE preenche a senha de todas as câmeras do arquivo (só para câmeras simuladas).
use digivigcam::{config::Config, ponte::{Central, Cofre}};
use std::{collections::HashMap, sync::Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Memoria(Mutex<HashMap<u32, String>>);
impl Cofre for Memoria {
    fn ler(&self, id: u32) -> Option<String> { self.0.lock().unwrap().get(&id).cloned() }
    fn gravar(&self, id: u32, s: &str) -> Result<(), String> { self.0.lock().unwrap().insert(id, s.into()); Ok(()) }
    fn apagar(&self, id: u32) { self.0.lock().unwrap().remove(&id); }
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let cfg: Config = std::env::args().nth(1).map(|a| serde_json::from_slice(&std::fs::read(a).unwrap()).unwrap()).unwrap_or_default();
    let senhas = std::env::var("SENHA_TESTE").map(|s| cfg.cameras.iter().map(|c| (c.id, s.clone())).collect()).unwrap_or_default();
    let c = Central::nova(cfg, Box::new(Memoria(Mutex::new(senhas))), Box::new(|_| Ok(())), std::env::temp_dir().join("digivigcam-gravacoes"), tokio::runtime::Handle::current());
    let l = tokio::net::TcpListener::bind("127.0.0.1:8123").await?;
    println!("http://127.0.0.1:8123/");
    loop {
        let (mut s, _) = l.accept().await?;
        let c = c.clone();
        tokio::spawn(async move {
            let mut b = Vec::new();
            let (fim, tam) = loop {
                if s.read_buf(&mut b).await.unwrap_or(0) == 0 { return }
                if let Some(p) = b.windows(4).position(|w| w == b"\r\n\r\n") {
                    let cab = String::from_utf8_lossy(&b[..p]).to_lowercase();
                    let t = cab.lines().find_map(|l| l.strip_prefix("content-length:")?.trim().parse().ok()).unwrap_or(0);
                    break (p + 4, t);
                }
            };
            while b.len() < fim + tam { if s.read_buf(&mut b).await.unwrap_or(0) == 0 { return } }
            let linha = String::from_utf8_lossy(&b[..fim]).lines().next().unwrap_or("").to_string();
            let mut p = linha.split(' ');
            let r = c.atender(p.next().unwrap_or(""), p.next().unwrap_or(""), &b[fim..]).await;
            let cab = format!("HTTP/1.1 {} -\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", r.codigo, r.tipo, r.corpo.len());
            let _ = s.write_all(cab.as_bytes()).await;
            let _ = s.write_all(&r.corpo).await;
        });
    }
}
