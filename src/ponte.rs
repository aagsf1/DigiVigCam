//! Ponte entre a tela (HTML) e o programa. A tela faz pedidos no formato HTTP, mas nada passa pela
//! rede: no Windows, o WebView2 os entrega direto ao programa por um protocolo próprio.
use crate::config::{Camera, Config, Fluxo, Gravacao};
use crate::gravacao::{livre, ocupado, Disco, Gravador, Quero};
use crate::onvif::Movimento;
use crate::ptz::Ptz;
use crate::video::{manter, porta_atende, Fila};
use crate::vigia::{Aviso, Leitura, Vigia};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Intervalo entre os testes da porta das câmeras que estão sem vídeo e sem gravação.
const TESTE_DA_PORTA: Duration = Duration::from_secs(5);

const TELA: &str = include_str!("../ui/index.html");

/// Onde as senhas ficam: no Windows, o Gerenciador de Credenciais do usuário.
pub trait Cofre: Send + Sync {
    fn ler(&self, id: u32) -> Option<String>;
    fn gravar(&self, id: u32, senha: &str) -> Result<(), String>;
    fn apagar(&self, id: u32);
}

/// Pergunta onde salvar, a partir de um nome sugerido. `Ok(None)`: a pessoa cancelou.
type Escolher = Box<dyn Fn(&str) -> Result<Option<PathBuf>, String> + Send + Sync>;
type Gravar = Box<dyn Fn(&Config) -> Result<(), String> + Send + Sync>;

struct Canal {
    fila: Arc<Fila>,
    fluxo: Fluxo,
    tarefa: Option<JoinHandle<()>>,
    ptz: Option<Arc<Ptz>>,
    gravador: Option<Arc<Gravador>>,
    porta_testada: Option<Instant>,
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
    /// Janela oculta: o vídeo da tela para; as gravações têm conexão própria e seguem.
    pausado: bool,
}

pub struct Central {
    interno: Mutex<Interno>,
    cofre: Box<dyn Cofre>,
    gravar: Gravar,
    escolher: OnceLock<Arc<Escolher>>,
    pasta_padrao: PathBuf,
    disco: Arc<Disco>,
    vigia: Mutex<(Vigia, Option<Instant>)>,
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

#[derive(Serialize, Deserialize)]
struct Salvar {
    #[serde(flatten)]
    camera: Camera,
    /// Ausente ou vazia: mantém a senha já guardada.
    #[serde(default)]
    senha: String,
}

/// Conteúdo do arquivo de cópia, antes de cifrar.
#[derive(Serialize, Deserialize)]
struct Copia {
    cameras: Vec<Salvar>,
    gravacao: Gravacao,
}

#[derive(Deserialize)]
struct PedidoCopia {
    senha: String,
    /// Só ao importar, em base64.
    #[serde(default)]
    arquivo: String,
    /// Só ao exportar: nome sugerido.
    #[serde(default)]
    nome: String,
}

/// Derivar a chave ocupa o processador por um instante; não pode segurar o vídeo.
async fn a_parte<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.unwrap_or_else(|_| Err("A operação não terminou. Tente de novo.".into()))
}

impl Central {
    pub fn nova(cfg: Config, cofre: Box<dyn Cofre>, gravar: Gravar, pasta_padrao: PathBuf, rt: Handle) -> Arc<Self> {
        let senhas = cfg.cameras.iter().filter_map(|c| Some((c.id, cofre.ler(c.id)?))).collect();
        let c = Arc::new(Self { interno: Mutex::new(Interno { cfg, senhas, canais: HashMap::new(), pausado: false }), cofre, gravar, escolher: OnceLock::new(), pasta_padrao, disco: Arc::default(), vigia: Mutex::default(), rt });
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
        let ptz = ptz.or_else(|| Self::novo_ptz(i, cam));
        let fila = anterior.as_ref().map(|c| c.fila.clone()).unwrap_or_else(|| {
            // O prazo para avisar que a câmera não responde conta a partir daqui.
            let f = Arc::<Fila>::default();
            f.sinal(Instant::now());
            f
        });
        // Trocar o vídeo da tela não interrompe a gravação; um cadastro novo a reinicia.
        let gravador = anterior.and_then(|c| c.gravador.clone());
        let gravador = if login_novo {
            fila.marcar_login(false);
            self.novo_gravador(i, cam, &fila, gravador.is_some_and(|g| g.manual()))
        } else {
            gravador
        };
        let tarefa = match i.senhas.get(&cam.id).cloned() {
            // Abrir a tela cheia não pode repetir um login recusado.
            Some(_) if fila.login_recusado() => None,
            Some(_) if i.pausado && Self::dispensavel(&fila, gravador.as_deref()) => None,
            Some(senha) => Some(self.rt.spawn(manter(cam.clone(), fluxo, senha, fila.clone()))),
            None => {
                fila.estado("senha", "Falta a senha. Informe em Câmeras.");
                None
            }
        };
        i.canais.insert(cam.id, Canal { fila, fluxo, tarefa, ptz, gravador, porta_testada: None });
    }

    fn novo_gravador(&self, i: &Interno, cam: &Camera, fila: &Arc<Fila>, manual: bool) -> Option<Arc<Gravador>> {
        let quero = Quero { manual, ..self.quero(&i.cfg, cam.id) };
        let senha = i.senhas.get(&cam.id)?.clone();
        Some(Arc::new(Gravador::novo(&self.rt, cam.clone(), senha, fila.clone(), self.disco.clone(), quero)))
    }

    fn novo_ptz(i: &Interno, cam: &Camera) -> Option<Arc<Ptz>> {
        let senha = i.senhas.get(&cam.id).filter(|_| cam.tem_ptz())?;
        Some(Arc::new(Ptz::novo(cam.clone(), senha.clone())))
    }

    pub fn pasta(&self) -> PathBuf {
        self.pasta_de(&self.trava().cfg)
    }

    fn pasta_de(&self, cfg: &Config) -> PathBuf {
        cfg.gravacao.pasta.clone().unwrap_or_else(|| self.pasta_padrao.clone())
    }

    fn quero(&self, cfg: &Config, id: u32) -> Quero {
        let g = &cfg.gravacao;
        Quero { manual: false, continua: g.continuas.contains(&id), pasta: self.pasta_de(cfg), limite: u64::from(g.limite_gb) << 30 }
    }

    /// A gravação só começa depois que o vídeo da tela provou o login; até lá, ele não pode parar. Numa câmera caída,
    /// ele segue tentando até a imagem voltar.
    fn dispensavel(fila: &Fila, gravador: Option<&Gravador>) -> bool {
        !fila.caida() && (fila.login_aceito() || !gravador.is_some_and(Gravador::pedida))
    }

    /// Com a janela oculta, para o vídeo da tela que já não é necessário.
    pub fn poupar(&self) {
        let mut i = self.trava();
        if i.pausado {
            for c in i.canais.values_mut().filter(|c| Self::dispensavel(&c.fila, c.gravador.as_deref())) {
                if let Some(t) = c.tarefa.take() {
                    t.abort();
                }
            }
        }
    }

    pub fn pausar(&self, pausado: bool) {
        let mut i = self.trava();
        if std::mem::replace(&mut i.pausado, pausado) == pausado {
            return;
        }
        if pausado {
            drop(i);
            self.poupar();
        } else {
            for cam in i.cfg.cameras.clone() {
                if let Some(fluxo) = i.canais.get(&cam.id).filter(|c| c.tarefa.is_none()).map(|c| c.fluxo) {
                    self.ligar(&mut i, &cam, fluxo, false);
                }
            }
        }
    }

    /// Chamada a cada segundo. Devolve os avisos a mostrar e os nomes das câmeras fora do ar.
    pub fn vigiar(&self, agora: Instant) -> (Vec<Aviso>, Vec<String>) {
        let mut i = self.trava();
        let mut v = self.vigia.lock().unwrap_or_else(|e| e.into_inner());
        // O computador esteve suspenso: nenhuma câmera caiu por isso.
        let suspenso = v.1.replace(agora).is_some_and(|a| agora.saturating_duration_since(a) > Duration::from_secs(15));
        if suspenso {
            v.0.recomecar();
        }
        let Interno { cfg, senhas, canais, .. } = &mut *i;
        let mut leituras = vec![];
        // Sem senha, o programa nem tenta conectar: não há o que vigiar.
        for cam in cfg.cameras.iter().filter(|c| senhas.contains_key(&c.id)) {
            let Some(c) = canais.get_mut(&cam.id) else { continue };
            if suspenso {
                c.fila.sinal(agora);
            }
            let gravacao = c.gravador.as_deref().is_some_and(Gravador::pedida);
            let recusada = c.fila.login_recusado();
            // Com a janela oculta, câmera que não grava fica sem conexão. Só confere se a porta do vídeo atende, sem login.
            if c.tarefa.is_none() && !gravacao && !recusada && c.porta_testada.is_none_or(|t| agora.saturating_duration_since(t) >= TESTE_DA_PORTA) {
                c.porta_testada = Some(agora);
                let (fila, destino) = (c.fila.clone(), cam.clone());
                self.rt.spawn(async move {
                    if porta_atende(&destino, Duration::from_secs(4)).await {
                        fila.sinal(agora);
                    }
                });
            }
            leituras.push(Leitura { id: cam.id, nome: cam.nome.trim().to_string(), silencio: c.fila.silencio(agora), recusada, gravacao });
        }
        let avisos = v.0.avaliar(agora, chrono::Local::now(), &leituras);
        (avisos, leituras.into_iter().filter(|l| v.0.fora(l.id)).map(|l| l.nome).collect())
    }

    pub fn gravando(&self) -> bool {
        self.disco.gravando()
    }

    /// Ao fechar o programa: encerra tudo e espera um pouco os arquivos serem concluídos.
    pub fn encerrar(&self) {
        self.trava().canais.clear();
        for _ in 0..30 {
            if !self.gravando() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn ajustes(&self) -> Resposta {
        let (g, pasta) = {
            let i = self.trava();
            (i.cfg.gravacao.clone(), self.pasta_de(&i.cfg))
        };
        let gb = |n: u64| n as f64 / f64::from(1 << 30);
        // A pasta pode ainda não existir: pergunta pelo disco dela.
        let disco = pasta.ancestors().find_map(livre).map(gb);
        Resposta::json(json!({ "pasta": pasta, "limiteGb": g.limite_gb, "continuas": g.continuas, "ocupadoGb": gb(ocupado(&pasta)), "livreGb": disco }))
    }

    fn salvar_ajustes(&self, corpo: &[u8]) -> Result<(), String> {
        let mut nova: Gravacao = serde_json::from_slice(corpo).map_err(|_| "Confira a pasta e o limite das gravações.")?;
        nova.pasta = nova.pasta.filter(|p| !p.as_os_str().is_empty() && *p != self.pasta_padrao);
        let mut i = self.trava();
        let mut cfg = i.cfg.clone();
        nova.continuas.retain(|id| cfg.cameras.iter().any(|c| c.id == *id));
        cfg.gravacao = nova;
        cfg.validar()?;
        if cfg.gravacao != i.cfg.gravacao {
            std::fs::create_dir_all(self.pasta_de(&cfg)).map_err(|e| format!("Não foi possível usar a pasta das gravações: {e}"))?;
            (self.gravar)(&cfg)?;
        }
        i.cfg = cfg;
        for (id, c) in &i.canais {
            if let Some(g) = &c.gravador {
                let novo = self.quero(&i.cfg, *id);
                g.mudar(|q| *q = Quero { manual: q.manual, ..novo });
            }
        }
        Ok(())
    }

    fn estado_gravacao(&self) -> Resposta {
        let i = self.trava();
        let v: serde_json::Map<_, _> = i
            .canais
            .iter()
            .filter_map(|(id, c)| {
                let g = c.gravador.as_ref()?;
                let e = g.estado();
                Some((id.to_string(), json!({ "pedida": g.manual(), "manual": e.manual, "continua": e.continua, "erro": e.erro, "mudo": e.mudo })))
            })
            .collect();
        Resposta::json(v.into())
    }

    fn listar(&self) -> Resposta {
        let i = self.trava();
        let lista: Vec<_> = i
            .cfg
            .cameras
            .iter()
            .map(|c| {
                let mut v = json!(c);
                v["ptz"] = json!(c.tem_ptz());
                v["temSenha"] = json!(i.senhas.contains_key(&c.id));
                v
            })
            .collect();
        Resposta::json(json!(lista))
    }

    fn salvar(&self, corpo: &[u8]) -> Result<(), String> {
        // O texto do erro do serde poderia repetir o que foi digitado; por isso não é repassado.
        let novas: Vec<Salvar> = serde_json::from_slice(corpo).map_err(|_| "Confira os campos, principalmente o IP.")?;
        let mut i = self.trava();
        let mut cfg = Config { cameras: novas.iter().map(|n| n.camera.clone()).collect(), gravacao: i.cfg.gravacao.clone() };
        cfg.gravacao.continuas.retain(|id| cfg.cameras.iter().any(|c| c.id == *id));
        cfg.validar()?;
        if cfg != i.cfg {
            (self.gravar)(&cfg)?;
        }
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
                // Digitar a mesma senha só tenta conectar de novo; não há o que gravar.
                if i.senhas.get(&n.camera.id) != Some(&n.senha) {
                    self.cofre.gravar(n.camera.id, &n.senha)?;
                    i.senhas.insert(n.camera.id, n.senha.clone());
                }
            }
            let antiga = antigas.iter().find(|a| a.mesma_conexao(&n.camera));
            if !n.senha.is_empty() || antiga.is_none() {
                let fluxo = i.canais.get(&n.camera.id).map_or(Fluxo::Secundario, |c| c.fluxo);
                self.ligar(&mut i, &n.camera, fluxo, true);
            } else if let Some(a) = antiga {
                // Marcar ou desmarcar o PTZ não interrompe o vídeo nem a gravação.
                if a.tem_ptz() != n.camera.tem_ptz() {
                    let ptz = Self::novo_ptz(&i, &n.camera);
                    if let Some(c) = i.canais.get_mut(&n.camera.id) {
                        c.ptz = ptz;
                    }
                }
                // O som muda só a gravação: se ela estiver em andamento, continua em outro arquivo.
                if a.som != n.camera.som {
                    if let Some((fila, manual)) = i.canais.get(&n.camera.id).map(|c| (c.fila.clone(), c.gravador.as_ref().is_some_and(|g| g.manual()))) {
                        let g = self.novo_gravador(&i, &n.camera, &fila, manual);
                        if let Some(c) = i.canais.get_mut(&n.camera.id) {
                            c.gravador = g;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn definir_escolha(&self, f: Escolher) {
        let _ = self.escolher.set(Arc::new(f));
    }

    /// Grava onde a pessoa escolher. Sem como perguntar, devolve o arquivo para a tela baixar.
    async fn exportar(&self, corpo: &[u8]) -> Result<Resposta, String> {
        let p: PedidoCopia = serde_json::from_slice(corpo).map_err(|_| "Pedido inválido.")?;
        let copia = {
            let i = self.trava();
            let cameras = i.cfg.cameras.iter().map(|c| Salvar { camera: c.clone(), senha: i.senhas.get(&c.id).cloned().unwrap_or_default() }).collect();
            Copia { cameras, gravacao: i.cfg.gravacao.clone() }
        };
        if copia.cameras.is_empty() {
            return Err("Não há câmeras cadastradas para exportar.".into());
        }
        let texto = serde_json::to_vec(&copia).map_err(|_| "Não foi possível montar o arquivo.")?;
        let senha = p.senha;
        let arquivo = a_parte(move || crate::copia::fechar(&texto, &senha)).await?;
        let baixar = |corpo| Resposta { codigo: 200, tipo: "application/octet-stream", corpo };
        let Some(escolher) = self.escolher.get().cloned() else { return Ok(baixar(arquivo)) };
        match a_parte(move || escolher(&p.nome)).await {
            Ok(Some(destino)) => {
                let d = destino.clone();
                a_parte(move || std::fs::write(&d, &arquivo).map_err(|e| format!("Não foi possível gravar o arquivo nesse local: {e}"))).await?;
                Ok(Resposta::json(json!({ "salvo": destino })))
            }
            Ok(None) => Ok(Resposta::json(json!({ "salvo": null }))),
            Err(_) => Ok(baixar(arquivo)),
        }
    }

    /// Substitui todo o cadastro pelo do arquivo. Só mexe em algo depois de o arquivo inteiro ser conferido.
    async fn importar(&self, corpo: &[u8]) -> Result<Resposta, String> {
        let p: PedidoCopia = serde_json::from_slice(corpo).map_err(|_| "Pedido inválido.")?;
        let arquivo = STANDARD.decode(&p.arquivo).map_err(|_| "Não foi possível ler o arquivo.")?;
        let texto = a_parte(move || crate::copia::abrir(&arquivo, &p.senha)).await?;
        let Copia { cameras, mut gravacao } =
            serde_json::from_slice(&texto).map_err(|_| "O arquivo foi criado por uma versão diferente do DigiVigCam. Atualize o programa.")?;
        // A pasta do outro computador pode não existir neste (outra unidade ou outro usuário).
        let pasta_trocada = gravacao.pasta.as_ref().is_some_and(|p| !p.is_absolute() || std::fs::create_dir_all(p).is_err());
        if pasta_trocada {
            gravacao.pasta = None;
        }
        let cfg = Config { cameras: cameras.iter().map(|n| n.camera.clone()).collect(), gravacao };
        cfg.validar()?;
        let mut i = self.trava();
        (self.gravar)(&cfg)?;
        i.canais.clear();
        // Os identificadores se repetem entre computadores: uma senha antiga não pode ir para uma câmera nova.
        for a in std::mem::replace(&mut i.cfg, cfg).cameras {
            if !cameras.iter().any(|n| n.camera.id == a.id && !n.senha.is_empty()) {
                i.senhas.remove(&a.id);
                self.cofre.apagar(a.id);
            }
        }
        let (mut sem_senha, mut nao_guardadas) = (vec![], vec![]);
        for n in &cameras {
            let id = n.camera.id;
            if n.senha.is_empty() {
                sem_senha.push(&n.camera.nome);
            } else if i.senhas.get(&id) != Some(&n.senha) {
                if self.cofre.gravar(id, &n.senha).is_err() {
                    self.cofre.apagar(id);
                    nao_guardadas.push(&n.camera.nome);
                }
                i.senhas.insert(id, n.senha.clone());
            }
            self.ligar(&mut i, &n.camera, Fluxo::Secundario, true);
        }
        Ok(Resposta::json(json!({ "cameras": cameras.len(), "semSenha": sem_senha, "naoGuardadas": nao_guardadas, "pastaTrocada": pasta_trocada })))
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
            ("POST", ["api", "exportar"]) => self.exportar(corpo).await.unwrap_or_else(|e| Resposta::erro(400, &e)),
            ("POST", ["api", "importar"]) => self.importar(corpo).await.unwrap_or_else(|e| Resposta::erro(400, &e)),
            ("GET", ["api", "busca"]) => match crate::busca::buscar().await {
                Ok(l) => Resposta::json(json!(l)),
                Err(e) => Resposta::erro(503, e),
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
            ("GET", ["api", "gravacao"]) => self.estado_gravacao(),
            ("GET", ["api", "gravacao", "ajustes"]) => self.ajustes(),
            ("POST", ["api", "gravacao", "ajustes"]) => match self.salvar_ajustes(corpo) {
                Ok(()) => ok(),
                Err(e) => Resposta::erro(400, &e),
            },
            ("POST", ["api", "gravacao", id, acao @ ("iniciar" | "parar")]) => {
                let g = id.parse().ok().and_then(|id: u32| self.trava().canais.get(&id).and_then(|c| c.gravador.clone()));
                let Some(g) = g else { return Resposta::erro(404, "Câmera não encontrada ou sem senha.") };
                g.mudar(|q| q.manual = *acao == "iniciar");
                ok()
            }
            ("GET" | "POST", ["api", "ptz", id, resto @ ..]) => {
                let ptz = id.parse().ok().and_then(|id: u32| self.trava().canais.get(&id).and_then(|c| c.ptz.clone()));
                let Some(ptz) = ptz else { return Resposta::erro(404, "Câmera não encontrada ou sem PTZ.") };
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
