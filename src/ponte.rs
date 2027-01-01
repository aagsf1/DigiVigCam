//! Ponte entre a tela (HTML) e o programa. A tela faz pedidos no formato HTTP, mas nada passa pela
//! rede: no Windows, o WebView2 os entrega direto ao programa por um protocolo próprio.
use crate::config::{Camera, Config, Fluxo};
use crate::onvif::Movimento;
use crate::ptz::Ptz;
use crate::video::{manter, Fila};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

const TELA: &str = include_str!("../ui/index.html");

/// Onde as senhas ficam: no Windows, o Gerenciador de Credenciais do usuário.
pub trait Cofre: Send + Sync {
    fn ler(&self, id: u32) -> Option<String>;
    fn gravar(&self, id: u32, senha: &str) -> Result<(), String>;
    fn apagar(&self, id: u32);
}

type Gravar = Box<dyn Fn(&Config) -> Result<(), String> + Send + Sync>;

struct Canal {
    fila: Arc<Fila>,
    fluxo: Fluxo,
    tarefa: Option<JoinHandle<()>>,
    ptz: Option<Arc<Ptz>>,
}

impl Drop for Canal {
    fn drop(&mut self) {
        if let Some(t) = &self.tarefa {
            t.abort();
        }
    }
}

struct Interno {
    cfg: Config,
    /// Lidas do cofre uma única vez, ao abrir; depois disso ele só é usado para gravar e apagar.
    senhas: HashMap<u32, String>,
    canais: HashMap<u32, Canal>,
}

pub struct Central {
    interno: Mutex<Interno>,
    cofre: Box<dyn Cofre>,
    gravar: Gravar,
    rt: Handle,
}

pub struct Resposta {
    pub codigo: u16,
    pub tipo: &'static str,
    pub corpo: Vec<u8>,
}

impl Resposta {
    fn json(v: serde_json::Value) -> Self {
        Self { codigo: 200, tipo: "application/json", corpo: v.to_string().into_bytes() }
    }
    fn erro(codigo: u16, texto: &str) -> Self {
        Self { codigo, tipo: "application/json", corpo: json!({ "erro": texto }).to_string().into_bytes() }
    }
}

#[derive(Deserialize)]
struct Salvar {
    #[serde(flatten)]
    camera: Camera,
    /// Ausente ou vazia: mantém a senha já guardada.
    #[serde(default)]
    senha: String,
}

impl Central {
    pub fn nova(cfg: Config, cofre: Box<dyn Cofre>, gravar: Gravar, rt: Handle) -> Arc<Self> {
        let senhas = cfg.cameras.iter().filter_map(|c| Some((c.id, cofre.ler(c.id)?))).collect();
        let c = Arc::new(Self { interno: Mutex::new(Interno { cfg, senhas, canais: HashMap::new() }), cofre, gravar, rt });
        let cams = c.trava().cfg.cameras.clone();
        for cam in cams {
            c.ligar(&mut c.trava(), &cam, Fluxo::Secundario, true);
        }
        c
    }

    fn trava(&self) -> MutexGuard<'_, Interno> {
        self.interno.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// (Re)inicia a câmera, aproveitando a fila que a tela já lê.
    fn ligar(&self, i: &mut Interno, cam: &Camera, fluxo: Fluxo, login_novo: bool) {
        let anterior = i.canais.remove(&cam.id);
        // Trocar só o vídeo não refaz a consulta de movimento.
        let ptz = anterior.as_ref().filter(|_| !login_novo).and_then(|c| c.ptz.clone());
        let ptz = ptz.or_else(|| Some(Arc::new(Ptz::novo(cam.clone(), i.senhas.get(&cam.id)?.clone()))));
        let fila = anterior.map(|c| c.fila.clone()).unwrap_or_default();
        let tarefa = match i.senhas.get(&cam.id).cloned() {
            Some(senha) => Some(self.rt.spawn(manter(cam.clone(), fluxo, senha, fila.clone()))),
            None => {
                fila.estado("senha", "Falta a senha. Informe em Câmeras.");
                None
            }
        };
        i.canais.insert(cam.id, Canal { fila, fluxo, tarefa, ptz });
    }

    fn listar(&self) -> Resposta {
        let i = self.trava();
        let lista: Vec<_> = i
            .cfg
            .cameras
            .iter()
            .map(|c| {
                let mut v = json!(c);
                v["temSenha"] = json!(i.senhas.contains_key(&c.id));
                v
            })
            .collect();
        Resposta::json(json!(lista))
    }

    fn salvar(&self, corpo: &[u8]) -> Result<(), String> {
        // O texto do erro do serde poderia repetir o que foi digitado; por isso não é repassado.
        let novas: Vec<Salvar> = serde_json::from_slice(corpo).map_err(|_| "Confira os campos, principalmente o IP.")?;
        let cfg = Config { cameras: novas.iter().map(|n| n.camera.clone()).collect() };
        cfg.validar()?;
        let mut i = self.trava();
        (self.gravar)(&cfg)?;
        let antigas = std::mem::replace(&mut i.cfg, cfg).cameras;
        for a in &antigas {
            if !novas.iter().any(|n| n.camera.id == a.id) {
                i.canais.remove(&a.id);
                i.senhas.remove(&a.id);
                self.cofre.apagar(a.id);
            }
        }
        for n in &novas {
            if !n.senha.is_empty() {
                self.cofre.gravar(n.camera.id, &n.senha)?;
                i.senhas.insert(n.camera.id, n.senha.clone());
            }
            if !n.senha.is_empty() || !antigas.contains(&n.camera) {
                let fluxo = i.canais.get(&n.camera.id).map_or(Fluxo::Secundario, |c| c.fluxo);
                self.ligar(&mut i, &n.camera, fluxo, true);
            }
        }
        Ok(())
    }

    fn trocar_fluxo(&self, id: u32, fluxo: Fluxo) -> bool {
        let mut i = self.trava();
        let Some(cam) = i.cfg.cameras.iter().find(|c| c.id == id).cloned() else { return false };
        if i.canais.get(&id).is_none_or(|c| c.fluxo != fluxo) {
            self.ligar(&mut i, &cam, fluxo, false);
        }
        true
    }

    pub async fn atender(&self, metodo: &str, caminho: &str, corpo: &[u8]) -> Resposta {
        let partes: Vec<&str> = caminho.trim_matches('/').split('/').collect();
        let ok = || Resposta::json(json!({ "ok": true }));
        match (metodo, partes.as_slice()) {
            ("GET", [""]) => Resposta { codigo: 200, tipo: "text/html; charset=utf-8", corpo: TELA.replace("{{VERSAO}}", env!("CARGO_PKG_VERSION")).into() },
            ("GET", ["api", "cameras"]) => self.listar(),
            ("POST", ["api", "cameras"]) => match self.salvar(corpo) {
                Ok(()) => ok(),
                Err(e) => Resposta::erro(400, &e),
            },
            ("POST", ["api", "teste"]) => {
                let cams = {
                    let i = self.trava();
                    i.cfg.cameras.iter().filter_map(|c| Some((c.clone(), i.senhas.get(&c.id)?.clone()))).collect()
                };
                Resposta { codigo: 200, tipo: "text/plain; charset=utf-8", corpo: crate::teste::testar(cams).await.into_bytes() }
            }
            ("POST", ["api", "fluxo", id, qual]) => {
                let fluxo = if *qual == "principal" { Fluxo::Principal } else { Fluxo::Secundario };
                match id.parse() {
                    Ok(id) if self.trocar_fluxo(id, fluxo) => ok(),
                    _ => Resposta::erro(404, "Câmera não encontrada."),
                }
            }
            ("GET" | "POST", ["api", "ptz", id, resto @ ..]) => {
                let ptz = id.parse().ok().and_then(|id: u32| self.trava().canais.get(&id).and_then(|c| c.ptz.clone()));
                let Some(ptz) = ptz else { return Resposta::erro(404, "Câmera não encontrada.") };
                // Velocidades em centésimos, de -100 a 100.
                let v: Vec<f32> = resto.iter().filter_map(|n| n.parse::<i8>().ok()).map(|n| f32::from(n.clamp(-100, 100)) / 100.0).collect();
                match (metodo, v.as_slice()) {
                    ("GET", []) => Resposta::json(ptz.recursos().await),
                    ("POST", [x, y, zoom]) => match ptz.mover(Movimento { x: *x, y: *y, zoom: *zoom }).await {
                        Ok(()) => ok(),
                        Err(e) => Resposta::erro(502, e),
                    },
                    _ => Resposta::erro(404, "Não encontrado."),
                }
            }
            ("GET", ["video", id, resto @ ..]) => {
                let fila = id.parse().ok().and_then(|id: u32| self.trava().canais.get(&id).map(|c| c.fila.clone()));
                let Some(fila) = fila else { return Resposta::erro(404, "Câmera não encontrada.") };
                if *resto == ["inicio"] {
                    fila.recomecar();
                }
                let corpo = fila.proximas(Duration::from_secs(5)).await;
                Resposta { codigo: 200, tipo: "application/octet-stream", corpo }
            }
            _ => Resposta::erro(404, "Não encontrado."),
        }
    }
}
