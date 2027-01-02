//! Recebe o vídeo por RTSP, sem recodificar, e o entrega à tela com o menor atraso possível.
use crate::config::{Camera, Familia, Fluxo};
use crate::som;
use bytes::{BufMut, Bytes, BytesMut};
use futures_util::StreamExt;
use retina::client::{Credentials, Demuxed, InitialTimestampPolicy, PlayOptions, Session, SessionOptions, SetupOptions, Transport};
use retina::codec::{CodecItem, FrameFormat, ParametersRef, VideoFrame, VideoParameters};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tokio::time::timeout;

/// Quadros que esperam pela tela. Passou disso, ela está atrasada: descarta e recomeça no próximo quadro-chave.
const MAX_NA_FILA: usize = 60;
const LIMITE_CONEXAO: Duration = Duration::from_secs(10);
const LIMITE_SEM_VIDEO: Duration = Duration::from_secs(10);

/// Conexão que durou isto é considerada boa.
const ESTAVEL: Duration = Duration::from_secs(30);

/// Conexões curtas seguidas até desistir do vídeo secundário.
const QUEDAS_DO_SECUNDARIO: u32 = 4;

const TIPO_FORMATO: u8 = 0;
const TIPO_QUADRO: u8 = 1;
const TIPO_ESTADO: u8 = 2;
const TIPO_PROPORCAO: u8 = 3;

#[derive(Default)]
struct Interno {
    /// Último estado e último formato: repetidos quando a tela pede para recomeçar.
    estado: Option<Bytes>,
    formato: Option<Bytes>,
    proporcao: Option<Bytes>,
    estado_novo: bool,
    formato_novo: bool,
    proporcao_nova: bool,
    quadros: VecDeque<Bytes>,
    esperar_chave: bool,
    /// Conexões que caíram depois de haver imagem, e o motivo técnico da última.
    quedas: u32,
    motivo: String,
    /// Muda a cada recomeço, para um pedido da tela antiga não levar o vídeo da nova.
    leitor: u64,
}

/// Fila de uma câmera, com a tela como único leitor.
#[derive(Default)]
pub struct Fila {
    interno: Mutex<Interno>,
    aviso: Notify,
    aceito: AtomicBool,
    consultas: AtomicU32,
    /// O vídeo secundário desta câmera não se sustenta: o mosaico passa a usar o principal.
    so_principal: AtomicBool,
    /// A câmera recusou o login: nada o repete até a pessoa salvar o cadastro de novo.
    recusado: AtomicBool,
    /// A última tentativa de receber o vídeo falhou.
    caida: AtomicBool,
    /// Última vez em que a câmera deu sinal de vida, pelo vídeo da tela, pela gravação ou pelo teste da porta.
    sinal: Mutex<Option<Instant>>,
}

impl Fila {
    fn com<R>(&self, f: impl FnOnce(&mut Interno) -> R) -> R {
        let r = f(&mut self.interno.lock().unwrap_or_else(|e| e.into_inner()));
        self.aviso.notify_one();
        r
    }

    pub fn estado(&self, nome: &str, texto: &str) {
        self.com(|i| {
            let corpo = serde_json::json!({ "estado": nome, "texto": texto, "quedas": i.quedas, "motivo": i.motivo }).to_string();
            i.estado = Some(mensagem(TIPO_ESTADO, corpo.as_bytes()));
            i.estado_novo = true;
        });
    }

    fn queda(&self, motivo: String) {
        self.com(|i| {
            i.quedas += 1;
            i.motivo = motivo;
        });
    }

    /// A câmera já mandou vídeo com o usuário e a senha atuais.
    pub fn login_aceito(&self) -> bool {
        self.aceito.load(Ordering::Relaxed)
    }

    /// A consulta abre outra conexão, e há câmeras que aceitam poucas: basta uma resposta, em até duas tentativas.
    fn falta_proporcao(&self) -> bool {
        self.com(|i| i.proporcao.is_none()) && self.consultas.fetch_add(1, Ordering::Relaxed) < 2
    }

    pub fn login_recusado(&self) -> bool {
        self.recusado.load(Ordering::Relaxed)
    }

    pub fn caida(&self) -> bool {
        self.caida.load(Ordering::Relaxed)
    }

    pub fn sinal(&self, quando: Instant) {
        *self.sinal.lock().unwrap_or_else(|e| e.into_inner()) = Some(quando);
    }

    /// Tempo sem sinal da câmera.
    pub fn silencio(&self, agora: Instant) -> Duration {
        self.sinal.lock().unwrap_or_else(|e| e.into_inner()).map_or(Duration::ZERO, |s| agora.saturating_duration_since(s))
    }

    pub fn marcar_login(&self, aceito: bool) {
        if !aceito {
            self.consultas.store(0, Ordering::Relaxed);
            self.so_principal.store(false, Ordering::Relaxed);
            self.recusado.store(false, Ordering::Relaxed);
            self.caida.store(false, Ordering::Relaxed);
            self.com(|i| i.proporcao = None);
        }
        self.aceito.store(aceito, Ordering::Relaxed);
    }

    /// Largura dividida por altura da imagem real, tirada do vídeo principal.
    pub fn proporcao(&self, valor: f64) {
        self.com(|i| {
            i.proporcao = Some(mensagem(TIPO_PROPORCAO, &valor.to_be_bytes()));
            i.proporcao_nova = true;
        });
    }

    /// Formato novo invalida os quadros antigos.
    pub fn formato(&self, corpo: &[u8]) {
        self.com(|i| {
            i.formato = Some(mensagem(TIPO_FORMATO, corpo));
            i.formato_novo = true;
            i.quadros.clear();
            i.esperar_chave = true;
        });
    }

    pub fn quadro(&self, chave: bool, micros: i64, dados: &[u8]) {
        self.com(|i| {
            if i.quadros.len() >= MAX_NA_FILA {
                i.quadros.clear();
                i.esperar_chave = true;
            }
            if i.esperar_chave && !chave {
                return;
            }
            i.esperar_chave = false;
            let mut b = BytesMut::with_capacity(17 + dados.len());
            b.put_i64(micros);
            // Hora da chegada, para a tela medir quanto do atraso é do programa.
            b.put_f64(agora_ms());
            b.put_u8(chave.into());
            b.put_slice(dados);
            i.quadros.push_back(mensagem(TIPO_QUADRO, &b));
        });
    }

    /// A tela (re)abriu: manda de novo o estado e o formato e espera um quadro-chave.
    pub fn recomecar(&self) {
        self.com(|i| {
            i.leitor += 1;
            i.estado_novo = i.estado.is_some();
            i.formato_novo = i.formato.is_some();
            i.proporcao_nova = i.proporcao.is_some();
            i.quadros.clear();
            i.esperar_chave = true;
        });
    }

    fn leitor(&self) -> u64 {
        self.interno.lock().unwrap_or_else(|e| e.into_inner()).leitor
    }

    /// `None` se a tela recomeçou depois que este pedido foi feito.
    fn retirar(&self, leitor: u64) -> Option<Vec<u8>> {
        let mut i = self.interno.lock().unwrap_or_else(|e| e.into_inner());
        if i.leitor != leitor {
            return None;
        }
        let mut out = Vec::new();
        if std::mem::take(&mut i.estado_novo) {
            out.extend_from_slice(i.estado.as_deref().unwrap_or_default());
        }
        if std::mem::take(&mut i.proporcao_nova) {
            out.extend_from_slice(i.proporcao.as_deref().unwrap_or_default());
        }
        if std::mem::take(&mut i.formato_novo) {
            out.extend_from_slice(i.formato.as_deref().unwrap_or_default());
        }
        for q in i.quadros.drain(..) {
            out.extend_from_slice(&q);
        }
        Some(out)
    }

    /// Tudo o que está pronto; se não houver nada, espera até `limite`.
    pub async fn proximas(&self, limite: Duration) -> Vec<u8> {
        let leitor = self.leitor();
        let fim = tokio::time::Instant::now() + limite;
        loop {
            let Some(pronto) = self.retirar(leitor) else {
                // O aviso que acordou este pedido era para o novo.
                self.aviso.notify_one();
                return Vec::new();
            };
            if !pronto.is_empty() || tokio::time::timeout_at(fim, self.aviso.notified()).await.is_err() {
                return pronto;
            }
        }
    }
}

fn agora_ms() -> f64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// `[tamanho: u32][tipo: u8][corpo]`, em ordem de rede.
fn mensagem(tipo: u8, corpo: &[u8]) -> Bytes {
    let mut b = BytesMut::with_capacity(5 + corpo.len());
    b.put_u32(corpo.len() as u32 + 1);
    b.put_u8(tipo);
    b.put_slice(corpo);
    b.freeze()
}

fn corpo_formato(p: &VideoParameters) -> Vec<u8> {
    let (l, a) = p.coded_pixel_dimensions();
    let mut b = Vec::new();
    b.put_slice(p.rfc6381_codec().as_bytes());
    b.put_u8(0);
    b.put_u16(l.try_into().unwrap_or(u16::MAX));
    b.put_u16(a.try_into().unwrap_or(u16::MAX));
    // Reordenação declarada pela câmera (255: desconhecida), só para o medidor de atraso.
    match crate::sem_espera::hvcc(p.extra_data()).filter(|_| p.rfc6381_codec().starts_with('h')) {
        Some((novo, reordenacao)) => {
            b.put_u8(reordenacao.min(254) as u8);
            b.put_slice(&novo);
        }
        None => {
            b.put_u8(255);
            b.put_slice(p.extra_data());
        }
    }
    b
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Falha {
    /// Não insiste: repetir um login recusado pode bloquear a conta na câmera.
    Parar(String),
    Outra(&'static str),
}

/// Traduz o erro sem repassar o texto original, que pode conter o endereço com a senha.
/// `login`: o erro veio do primeiro pedido, em que a câmera confere usuário e senha.
fn traduzir(e: &retina::Error, login: bool, usuario: &str) -> Falha {
    let bruto = e.to_string();
    match e.status_code() {
        // A biblioteca só diz "after trying" quando a senha foi mesmo enviada e recusada.
        Some(401) if login && bruto.contains("after trying") => {
            // Só o texto da resposta, entre colchetes: ajuda a saber por que a câmera recusou.
            let resposta = bruto.split_once("auth [").and_then(|(_, r)| r.split_once(']')).map_or("", |(r, _)| r);
            Falha::Parar(format!(
                "A câmera recusou o usuário “{usuario}” ou a senha dele. Corrija em Câmeras.\nResposta da câmera: 401 {resposta}"
            ))
        }
        Some(401) if login => Falha::Parar("A câmera pediu um tipo de login que o programa não conhece.".into()),
        Some(401) => Falha::Outra("A câmera aceitou a senha, mas encerrou o acesso."),
        Some(403) => Falha::Parar("A câmera negou o acesso. Pode ser falta de permissão do usuário ou bloqueio temporário.".into()),
        Some(404 | 454) => Falha::Outra("A câmera não reconhece este endereço de vídeo. Confira o tipo."),
        Some(461) => Falha::Outra("A câmera não aceita este modo de transmissão."),
        Some(453 | 503) => Falha::Outra("A câmera recusou mais uma conexão. Feche outros programas que a usam."),
        Some(_) => Falha::Outra("A câmera respondeu com um erro."),
        None => Falha::Outra("Sem resposta da câmera. Confira se ela está ligada e na rede."),
    }
}

/// Descrição técnica curta. Respostas da câmera ficam de fora, porque podem repetir o endereço com a senha.
fn tecnico(e: &retina::Error) -> String {
    match e.status_code() {
        Some(n) => format!("resposta {n}"),
        None => e.to_string().lines().next().unwrap_or("").chars().take(160).collect(),
    }
}

pub(crate) async fn abrir(cam: &Camera, fluxo: Fluxo, senha: &str, transporte: Transport) -> Result<Demuxed, Falha> {
    Ok(abrir_com_som(cam, fluxo, senha, transporte, false).await?.0)
}

/// `som`: pede também a trilha de som, se a câmera tiver uma em G.711. Sem ela, segue só com o vídeo.
pub(crate) async fn abrir_com_som(cam: &Camera, fluxo: Fluxo, senha: &str, transporte: Transport, som: bool) -> Result<(Demuxed, Option<som::Formato>), Falha> {
    let url = cam.endereco(fluxo, senha).map_err(|_| Falha::Outra("Endereço inválido."))?;
    let opcoes = SessionOptions::default()
        .creds(Some(Credentials { username: cam.usuario.clone(), password: senha.to_string() }))
        .user_agent("DigiVigCam".into());
    let mut s = Session::describe(url, opcoes).await.map_err(|e| traduzir(&e, true, &cam.usuario))?;
    let i = s
        .streams()
        .iter()
        .position(|s| s.media() == "video" && matches!(s.encoding_name(), "h264" | "h265"))
        .ok_or(Falha::Outra("A câmera não oferece vídeo H.264 nem H.265."))?;
    s.setup(i, SetupOptions::default().transport(transporte.clone()).frame_format(FrameFormat::MP4)).await.map_err(|e| traduzir(&e, false, &cam.usuario))?;
    let trilha = s.streams().iter().enumerate().filter(|_| som).find_map(|(n, t)| Some((n, som::Formato::da_trilha(t)?)));
    let formato = match trilha {
        Some((n, f)) => s.setup(n, SetupOptions::default().transport(transporte)).await.is_ok().then_some(f),
        None => None,
    };
    // Com duas trilhas, a hora inicial informada pela câmera pode estar errada; `som::Sincronia` cuida disso.
    let inicial = if formato.is_some() { InitialTimestampPolicy::Ignore } else { InitialTimestampPolicy::Permissive };
    s.play(PlayOptions::default().initial_timestamp(inicial))
        .await
        .and_then(|s| s.demuxed())
        .map(|s| (s, formato))
        .map_err(|e| traduzir(&e, false, &cam.usuario))
}

fn enviar(sessao: &Demuxed, q: &VideoFrame, fila: &Fila, tem_formato: &mut bool) {
    if !*tem_formato || q.has_new_parameters() {
        let Some(ParametersRef::Video(p)) = sessao.streams()[q.stream_id()].parameters() else { return };
        fila.formato(&corpo_formato(p));
        *tem_formato = true;
    }
    // RTP de vídeo usa sempre relógio de 90 kHz.
    fila.quadro(q.is_random_access_point(), q.timestamp().elapsed() * 100 / 9, q.data());
}

/// O vídeo secundário costuma vir espremido (ex.: 704x576 de uma imagem 16:9). Consulta o principal, que tem a
/// proporção certa. Só é chamada depois que a câmera aceitou o login, para não repetir uma senha recusada.
async fn consultar_proporcao(cam: Camera, senha: String, fila: Arc<Fila>) {
    let consulta = async {
        let mut sessao = abrir(&cam, Fluxo::Principal, &senha, Transport::default()).await.ok()?;
        loop {
            // Alguns modelos só informam as dimensões junto com o vídeo.
            if let Some(v) = sessao.streams().iter().find_map(|s| match s.parameters() {
                Some(ParametersRef::Video(p)) => razao(p),
                _ => None,
            }) {
                return Some(v);
            }
            sessao.next().await?.ok()?;
        }
    };
    if let Ok(Some(v)) = timeout(LIMITE_CONEXAO, consulta).await {
        fila.proporcao(v);
    }
}

fn razao(p: &VideoParameters) -> Option<f64> {
    let (l, a) = p.pixel_dimensions();
    let (pl, pa) = p.pixel_aspect_ratio().filter(|(l, a)| *l > 0 && *a > 0).unwrap_or((1, 1));
    let r = f64::from(l) * f64::from(pl) / (f64::from(a) * f64::from(pa));
    // Fora disso é informação errada da câmera.
    (0.2..=5.0).contains(&r).then_some(r)
}

/// Uma conexão, do início à queda. Devolve também se chegou a receber vídeo.
async fn conectar(cam: &Camera, fluxo: Fluxo, senha: &str, fila: &Arc<Fila>) -> (bool, Falha) {
    let mut sessao = match timeout(LIMITE_CONEXAO, abrir(cam, fluxo, senha, Transport::default())).await {
        Ok(Ok(s)) => s,
        Ok(Err(f)) => return (false, f),
        Err(_) => return (false, Falha::Outra("Sem resposta da câmera. Confira se ela está ligada e na rede.")),
    };
    let (mut tem_formato, mut recebeu) = (false, false);
    // O limite conta desde o último quadro de vídeo: áudio ou metadados não bastam.
    let mut prazo = tokio::time::Instant::now() + LIMITE_SEM_VIDEO;
    let cair = |recebeu: bool, motivo: String| {
        if recebeu {
            fila.queda(motivo);
        }
    };
    loop {
        match tokio::time::timeout_at(prazo, sessao.next()).await {
            Ok(Some(Ok(CodecItem::VideoFrame(q)))) => {
                enviar(&sessao, &q, fila, &mut tem_formato);
                fila.sinal(Instant::now());
                prazo = tokio::time::Instant::now() + LIMITE_SEM_VIDEO;
                if tem_formato && !recebeu {
                    recebeu = true;
                    fila.marcar_login(true);
                    fila.caida.store(false, Ordering::Relaxed);
                    fila.estado("ao-vivo", "");
                    if fluxo == Fluxo::Secundario && fila.falta_proporcao() {
                        tokio::spawn(consultar_proporcao(cam.clone(), senha.to_string(), fila.clone()));
                    }
                }
            }
            Ok(Some(Ok(_))) => {}
            // Um pacote com defeito não justifica refazer a conexão; se nenhum servir, o prazo acaba.
            Ok(Some(Err(e))) if e.is_packet_error() => {}
            Ok(Some(Err(e))) => {
                cair(recebeu, tecnico(&e));
                let f = if e.status_code().is_some() { traduzir(&e, false, &cam.usuario) } else { Falha::Outra("A conexão com a câmera caiu.") };
                return (recebeu, f);
            }
            Ok(None) => {
                cair(recebeu, "conexão encerrada pela câmera".into());
                return (recebeu, Falha::Outra("A câmera encerrou a conexão."));
            }
            Err(_) => {
                cair(recebeu, "10 s sem vídeo".into());
                return (recebeu, Falha::Outra("A câmera parou de enviar vídeo."));
            }
        }
    }
}

/// Se a porta do vídeo aceita conexão. Não envia nada.
pub(crate) async fn porta_atende(cam: &Camera, limite: Duration) -> bool {
    matches!(timeout(limite, tokio::net::TcpStream::connect((cam.ip, cam.porta))).await, Ok(Ok(_)))
}

/// Espera antes de tentar de novo. Se a câmera sumiu da rede, tenta assim que ela reaparecer; se está na rede e recusa
/// o vídeo, respeita a espera inteira, para não repetir o login à toa.
pub(crate) async fn esperar(cam: &Camera, espera: Duration) {
    const SONDA: Duration = Duration::from_secs(2);
    let fim = Instant::now() + espera;
    let mut sumiu = false;
    loop {
        let falta = fim.saturating_duration_since(Instant::now());
        tokio::time::sleep(if falta.is_zero() { SONDA } else { falta.min(SONDA) }).await;
        let acabou = Instant::now() >= fim;
        if espera <= SONDA {
            return;
        }
        if !porta_atende(cam, SONDA).await {
            sumiu = true;
        } else if sumiu || acabou {
            return;
        }
    }
}

/// Mantém a câmera conectada, reconectando com espera crescente. Só termina se o login for recusado.
pub async fn manter(cam: Camera, fluxo: Fluxo, senha: String, fila: Arc<Fila>) {
    let mut espera = 1;
    let mut curtas = 0;
    // Tentativas seguidas sem nenhum vídeo.
    let mut vazias = 0;
    // Só na primeira vez: depois, o motivo da falha fica na tela até a imagem voltar.
    fila.estado("conectando", "Conectando…");
    loop {
        let inicio = tokio::time::Instant::now();
        // Nem toda câmera deste tipo tem o vídeo secundário: sem ele, tenta o principal, alternando os dois.
        let sem_secundario = cam.familia == Familia::Ygtek && vazias % 2 == 1;
        let usado = if sem_secundario || fila.so_principal.load(Ordering::Relaxed) { Fluxo::Principal } else { fluxo };
        let (recebeu, falha) = conectar(&cam, usado, &senha, &fila).await;
        if !recebeu {
            vazias += 1;
        }
        match falha {
            Falha::Parar(texto) => {
                fila.recusado.store(true, Ordering::Relaxed);
                fila.estado("senha", &texto);
                return;
            }
            Falha::Outra(texto) => {
                fila.caida.store(true, Ordering::Relaxed);
                fila.estado("erro", &format!("{texto} Tentando de novo…"));
            }
        }
        // Quem cai logo depois de conectar também espera cada vez mais, só que com um teto menor.
        if recebeu && inicio.elapsed() > ESTAVEL {
            espera = 1;
            curtas = 0;
        } else if recebeu {
            curtas += 1;
            // As duas primeiras podem ser efeito da consulta da proporção, que abre outra conexão.
            if fluxo == Fluxo::Secundario && curtas >= QUEDAS_DO_SECUNDARIO {
                fila.so_principal.store(true, Ordering::Relaxed);
            }
        }
        esperar(&cam, Duration::from_secs(espera)).await;
        espera = (espera * 2).min(if recebeu { 8 } else { 30 });
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn tipos(mut b: &[u8]) -> Vec<u8> {
        let mut t = vec![];
        while b.len() >= 5 {
            let n = u32::from_be_bytes(b[..4].try_into().unwrap()) as usize;
            t.push(b[4]);
            b = &b[4 + n..];
        }
        assert!(b.is_empty(), "sobra no fim do pacote");
        t
    }

    #[test]
    fn so_comeca_no_quadro_chave() {
        let f = Fila::default();
        f.formato(b"hvc1\0");
        f.quadro(false, 0, b"p");
        f.quadro(true, 1, b"i");
        f.quadro(false, 2, b"p");
        assert_eq!(tipos(&f.retirar(f.leitor()).unwrap()), [TIPO_FORMATO, TIPO_QUADRO, TIPO_QUADRO]);
    }

    #[test]
    fn tela_atrasada_descarta_e_espera_chave() {
        let f = Fila::default();
        f.quadro(true, 0, b"i");
        for n in 1..=MAX_NA_FILA as i64 {
            f.quadro(false, n, b"p");
        }
        assert!(f.retirar(f.leitor()).unwrap().is_empty());
        f.quadro(false, 99, b"p");
        assert!(f.retirar(f.leitor()).unwrap().is_empty());
        f.quadro(true, 100, b"i");
        assert_eq!(tipos(&f.retirar(f.leitor()).unwrap()), [TIPO_QUADRO]);
    }

    #[test]
    fn recomecar_repete_estado_e_formato() {
        let f = Fila::default();
        f.estado("ao-vivo", "");
        f.formato(b"hvc1\0");
        f.quadro(true, 0, b"i");
        f.retirar(f.leitor()).unwrap();
        f.recomecar();
        assert_eq!(tipos(&f.retirar(f.leitor()).unwrap()), [TIPO_ESTADO, TIPO_FORMATO]);
    }

    #[tokio::test]
    async fn espera_termina_no_limite_ou_com_novidade() {
        let f = Arc::new(Fila::default());
        assert!(f.proximas(Duration::from_millis(20)).await.is_empty());
        let g = f.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            g.quadro(true, 0, b"i");
        });
        assert_eq!(tipos(&f.proximas(Duration::from_secs(5)).await), [TIPO_QUADRO]);
    }

    #[tokio::test]
    async fn pedido_da_tela_antiga_nao_leva_o_video_da_nova() {
        let f = Arc::new(Fila::default());
        f.formato(b"hvc1\0");
        f.retirar(f.leitor());
        let g = f.clone();
        let antigo = tokio::spawn(async move { g.proximas(Duration::from_secs(5)).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        f.recomecar();
        assert!(antigo.await.unwrap().is_empty());
        assert_eq!(tipos(&f.proximas(Duration::from_secs(1)).await), [TIPO_FORMATO]);
    }
}
