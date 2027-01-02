//! Gravação do vídeo principal em arquivos, sem recodificar: manual (um botão) e contínua (com limite de disco).
use crate::config::{Camera, Fluxo};
use crate::mp4::Mp4;
use crate::som::{self, Sincronia};
use crate::video::{abrir_com_som, esperar, Falha, Fila};
use futures_util::StreamExt;
use retina::client::{Demuxed, Transport};
use retina::codec::{CodecItem, ParametersRef, VideoFrame};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

const LIMITE: Duration = Duration::from_secs(10);
const DURACAO_CONTINUA: Duration = Duration::from_secs(10 * 60);
const DURACAO_MANUAL: Duration = Duration::from_secs(60 * 60);
/// Nunca enche o disco: abaixo disso, para de gravar.
const FOLGA: u64 = 2 << 30;
/// Ver `manter`.
const QUEDAS_COM_SOM: u32 = 2;
const SESSAO_CURTA: Duration = Duration::from_secs(30);
const MANUAIS: &str = "Manuais";
const CONTINUAS: &str = "Contínuas";
const FORMATO_DATA: &str = "%Y-%m-%d %H-%M-%S";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Quero {
    pub manual: bool,
    pub continua: bool,
    pub pasta: PathBuf,
    /// Em bytes, para todas as gravações contínuas juntas.
    pub limite: u64,
}

/// O que está acontecendo agora, para a tela. Os inícios são em ms desde 1970.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Estado {
    pub manual: Option<u64>,
    pub continua: Option<u64>,
    pub erro: Option<String>,
    /// A pessoa pediu som, mas esta câmera não o enviou.
    pub mudo: bool,
}

fn travar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Arquivos abertos por todas as câmeras: a limpeza não mexe neles.
#[derive(Default)]
pub struct Disco {
    abertos: Mutex<HashSet<PathBuf>>,
    limpeza: Mutex<()>,
}

/// Data no fim do nome. Só o que o programa criou tem este formato; qualquer outro arquivo é ignorado na limpeza.
fn data_do_nome(p: &Path) -> Option<String> {
    let nome = p.file_name()?.to_str()?.strip_suffix(".mp4")?;
    let data = nome.get(nome.len().checked_sub(19)?..)?;
    chrono::NaiveDateTime::parse_from_str(data, FORMATO_DATA).ok()?;
    nome.strip_suffix(data)?.ends_with(' ').then(|| data.to_string())
}

fn continuas(pasta: &Path) -> Vec<(String, PathBuf, u64)> {
    let Ok(lista) = fs::read_dir(pasta.join(CONTINUAS)) else { return vec![] };
    let mut v: Vec<_> = lista
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        // `fs::metadata`: no Windows, o tamanho informado pela listagem de um arquivo aberto pode estar desatualizado.
        .filter_map(|e| Some((data_do_nome(&e.path())?, e.path(), fs::metadata(e.path()).ok()?.len())))
        .collect();
    v.sort();
    v
}

/// Bytes ocupados pelas gravações contínuas.
pub fn ocupado(pasta: &Path) -> u64 {
    continuas(pasta).iter().map(|c| c.2).sum()
}

#[cfg(windows)]
pub fn livre(pasta: &Path) -> Option<u64> {
    use windows::{core::HSTRING, Win32::Storage::FileSystem::GetDiskFreeSpaceExW};
    let mut n = 0;
    // SAFETY: o texto e o destino valem durante a chamada.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(pasta), Some(&mut n), None, None) }.ok()?;
    Some(n)
}

#[cfg(not(windows))]
pub fn livre(_: &Path) -> Option<u64> {
    None
}

impl Disco {
    /// Apaga as gravações contínuas mais antigas até caber no limite. As manuais nunca são apagadas.
    fn limpar(&self, pasta: &Path, limite: u64) {
        let _uma_por_vez = travar(&self.limpeza);
        let arquivos = continuas(pasta);
        let mut total: u64 = arquivos.iter().map(|a| a.2).sum();
        for (_, caminho, tamanho) in arquivos {
            if total <= limite {
                break;
            }
            if !travar(&self.abertos).contains(&caminho) && fs::remove_file(&caminho).is_ok() {
                total -= tamanho;
            }
        }
    }

    pub fn gravando(&self) -> bool {
        !travar(&self.abertos).is_empty()
    }
}

/// Nome aceito pelo Windows.
fn nome_seguro(nome: &str) -> String {
    let n: String = nome.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    n.trim().to_string()
}

struct Formato {
    descricao: Vec<u8>,
    largura: u16,
    altura: u16,
    som: Option<som::Formato>,
}

enum Item {
    Video(Quadro),
    /// Instante no relógio do vídeo e os dados.
    Som(i64, Vec<u8>),
}

struct Quadro {
    /// Presente no primeiro quadro e quando a câmera muda o vídeo.
    formato: Option<Formato>,
    instante: i64,
    chave: bool,
    dados: Vec<u8>,
}

struct Saida {
    mp4: Mp4,
    caminho: PathBuf,
    pasta: PathBuf,
    inicio: Instant,
    disco: Arc<Disco>,
}

impl Saida {
    fn abrir(quero: &Quero, tipo: &str, nome: &str, f: &Formato, disco: &Arc<Disco>) -> io::Result<Self> {
        let pasta = quero.pasta.join(tipo);
        fs::create_dir_all(&pasta)?;
        if livre(&pasta).is_some_and(|n| n < FOLGA) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        let data = chrono::Local::now().format(FORMATO_DATA);
        let mut n = 1;
        let (arq, caminho) = loop {
            let extra = if n > 1 { format!(" ({n})") } else { String::new() };
            let caminho = pasta.join(format!("{nome}{extra} {data}.mp4"));
            match OpenOptions::new().write(true).create_new(true).open(&caminho) {
                Ok(a) => break (a, caminho),
                // Duas câmeras com o mesmo nome.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 50 => n += 1,
                Err(e) => return Err(e),
            }
        };
        travar(&disco.abertos).insert(caminho.clone());
        let mp4 = Mp4::novo(arq, &f.descricao, f.largura, f.altura, f.som.as_ref());
        if mp4.is_err() {
            travar(&disco.abertos).remove(&caminho);
        }
        Ok(Self { mp4: mp4?, caminho, pasta: quero.pasta.clone(), inicio: Instant::now(), disco: disco.clone() })
    }

    fn fechar(self) -> io::Result<()> {
        let r = self.mp4.terminar();
        travar(&self.disco.abertos).remove(&self.caminho);
        r
    }
}

fn descrever(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::StorageFull => "Gravação parada: o disco está quase cheio.".into(),
        io::ErrorKind::PermissionDenied => "Gravação parada: sem permissão para gravar na pasta escolhida.".into(),
        io::ErrorKind::NotFound => "Gravação parada: a pasta escolhida não está disponível.".into(),
        _ => format!("Gravação parada: {e}."),
    }
}

/// Escreve os arquivos de uma câmera, fora das tarefas do vídeo: um disco lento não atrasa a imagem.
fn escrever(nome: String, mut rx: mpsc::Receiver<Item>, quero: watch::Receiver<Quero>, estado: Arc<Mutex<Estado>>, disco: Arc<Disco>) {
    let mut saidas: [Option<Saida>; 2] = [None, None];
    let mut formato = None;
    while let Some(item) = rx.blocking_recv() {
        let q = match item {
            Item::Video(q) => q,
            Item::Som(instante, dados) => {
                saidas.iter_mut().flatten().for_each(|s| s.mp4.som(instante, &dados));
                continue;
            }
        };
        let quero = quero.borrow().clone();
        let mudou = q.formato.is_some();
        formato = q.formato.or(formato);
        let Some(f) = &formato else { continue };
        for (i, saida) in saidas.iter_mut().enumerate() {
            let (ligada, tipo, duracao) = if i == 0 { (quero.manual, MANUAIS, DURACAO_MANUAL) } else { (quero.continua, CONTINUAS, DURACAO_CONTINUA) };
            let vencida = |s: &mut Saida| !ligada || mudou || (q.chave && (s.inicio.elapsed() >= duracao || s.pasta != quero.pasta));
            let mut r = saida.take_if(vencida).map_or(Ok(()), Saida::fechar);
            if r.is_ok() && ligada && q.chave && saida.is_none() {
                if i == 1 {
                    disco.limpar(&quero.pasta, quero.limite);
                }
                r = Saida::abrir(&quero, tipo, &nome, f, &disco).map(|s| *saida = Some(s));
            }
            if let (Ok(()), Some(s)) = (&r, saida.as_mut()) {
                r = s.mp4.quadro(q.instante, q.chave, &q.dados);
            }
            let falhou = r.is_err();
            if falhou {
                let _ = saida.take().map(Saida::fechar);
            }
            let mut e = travar(&estado);
            let campo = if i == 0 { &mut e.manual } else { &mut e.continua };
            *campo = saida.is_some().then(|| campo.unwrap_or_else(|| UNIX_EPOCH.elapsed().map_or(0, |d| d.as_millis() as u64)));
            match r {
                Err(x) => e.erro = Some(descrever(&x)),
                Ok(()) if saida.is_some() => e.erro = None,
                Ok(()) => {}
            }
        }
    }
    for s in saidas.into_iter().flatten() {
        let _ = s.fechar();
    }
    let mut e = travar(&estado);
    (e.manual, e.continua) = (None, None);
}

fn preparar(sessao: &Demuxed, q: VideoFrame, tem_formato: &mut bool, som: Option<&som::Formato>) -> Option<Quadro> {
    let mut formato = None;
    if !*tem_formato || q.has_new_parameters() {
        let ParametersRef::Video(p) = sessao.streams()[q.stream_id()].parameters()? else { return None };
        let (l, a) = p.pixel_dimensions();
        let descricao = p.mp4_sample_entry().build().ok()?;
        formato = Some(Formato { descricao, largura: l.try_into().ok()?, altura: a.try_into().ok()?, som: som.cloned() });
        *tem_formato = true;
    }
    Some(Quadro { formato, instante: q.timestamp().elapsed(), chave: q.is_random_access_point(), dados: q.into_data() })
}

/// Uma conexão, até cair ou ninguém mais querer gravar (`Ok`).
async fn sessao(cam: &Camera, senha: &str, fila: &Fila, quero: &mut watch::Receiver<Quero>, tx: &mpsc::Sender<Item>, com_som: bool, estado: &Mutex<Estado>) -> Result<(), Falha> {
    let sem_resposta = Falha::Outra("Sem resposta da câmera.");
    let abertura = abrir_com_som(cam, Fluxo::Principal, senha, Transport::default(), com_som);
    let (mut s, som) = timeout(LIMITE, abertura).await.map_err(|_| sem_resposta)??;
    travar(estado).mudo = cam.som && som.is_none();
    let mut sincronia = Sincronia::default();
    let mut tem_formato = false;
    let mut prazo = tokio::time::Instant::now() + LIMITE;
    loop {
        tokio::select! {
            r = quero.changed() => {
                let q = quero.borrow_and_update();
                if r.is_err() || !(q.manual || q.continua) {
                    return Ok(());
                }
            }
            r = tokio::time::timeout_at(prazo, s.next()) => match r {
                Ok(Some(Ok(CodecItem::VideoFrame(q)))) => {
                    prazo = tokio::time::Instant::now() + LIMITE;
                    fila.sinal(Instant::now());
                    sincronia.chegou(false, q.timestamp().elapsed_secs());
                    if let Some(q) = preparar(&s, q, &mut tem_formato, som.as_ref()) {
                        // Disco travado por muito tempo: derruba a conexão em vez de ocupar memória sem limite.
                        tx.send_timeout(Item::Video(q), LIMITE).await.map_err(|_| Falha::Outra("O disco não está acompanhando o vídeo."))?;
                    }
                }
                Ok(Some(Ok(CodecItem::AudioFrame(a)))) => {
                    let midia = a.timestamp().elapsed_secs();
                    sincronia.chegou(true, midia);
                    if let Some(t) = sincronia.no_video(midia).filter(|_| tem_formato) {
                        let item = Item::Som((t * 90_000.0) as i64, a.data().to_vec());
                        tx.send_timeout(item, LIMITE).await.map_err(|_| Falha::Outra("O disco não está acompanhando o vídeo."))?;
                    }
                }
                Ok(Some(Ok(CodecItem::Rtcp(r)))) if som.is_some() => {
                    let hora = r.pkts().next().and_then(|p| p.as_sender_report().ok().flatten()).map(|p| p.ntp_timestamp().0 as f64 / 2f64.powi(32));
                    if let (Some(hora), Some(t)) = (hora, r.rtp_timestamp()) {
                        let de_som = s.streams()[r.stream_id()].media() == "audio";
                        sincronia.relatorio(de_som, hora, t.elapsed_secs());
                    }
                }
                Ok(Some(Ok(_))) => {}
                Ok(Some(Err(e))) if e.is_packet_error() => {}
                _ => return Err(Falha::Outra("A câmera parou de enviar vídeo.")),
            }
        }
    }
}

async fn manter(cam: Camera, senha: String, fila: Arc<Fila>, mut quero: watch::Receiver<Quero>, estado: Arc<Mutex<Estado>>, disco: Arc<Disco>) {
    // Quedas seguidas logo após conectar com som: a imagem vale mais, e a gravação segue sem ele.
    let mut quedas = 0;
    loop {
        if quero.wait_for(|q| q.manual || q.continua).await.is_err() {
            return;
        }
        // Só depois que a imagem apareceu na tela: assim uma senha errada não é tentada duas vezes.
        if !fila.login_aceito() {
            sleep(Duration::from_millis(500)).await;
            continue;
        }
        let (tx, rx) = mpsc::channel(256);
        let (nome, q, e, d) = (nome_seguro(&cam.nome), quero.clone(), estado.clone(), disco.clone());
        let escritor = tokio::task::spawn_blocking(move || escrever(nome, rx, q, e, d));
        let com_som = cam.som && quedas < QUEDAS_COM_SOM;
        travar(&estado).mudo = cam.som && !com_som;
        let inicio = Instant::now();
        let r = sessao(&cam, &senha, &fila, &mut quero, &tx, com_som, &estado).await;
        if com_som {
            quedas = if r.is_err() && inicio.elapsed() < SESSAO_CURTA { quedas + 1 } else { 0 };
        }
        drop(tx);
        let _ = escritor.await;
        match r {
            Ok(()) => travar(&estado).erro = None,
            Err(Falha::Parar(t)) => {
                travar(&estado).erro = Some(format!("Gravação parada. {t}"));
                return;
            }
            Err(Falha::Outra(t)) => {
                travar(&estado).erro = Some(format!("Gravação interrompida. {t} Tentando de novo…"));
                esperar(&cam, Duration::from_secs(3)).await;
            }
        }
    }
}

/// Gravação de uma câmera. Ao ser descartado, fecha os arquivos.
pub struct Gravador {
    quero: watch::Sender<Quero>,
    estado: Arc<Mutex<Estado>>,
    tarefa: JoinHandle<()>,
}

impl Gravador {
    pub fn novo(rt: &tokio::runtime::Handle, cam: Camera, senha: String, fila: Arc<Fila>, disco: Arc<Disco>, inicial: Quero) -> Self {
        let (quero, rx) = watch::channel(inicial);
        let estado = Arc::<Mutex<Estado>>::default();
        let tarefa = rt.spawn(manter(cam, senha, fila, rx, estado.clone(), disco));
        Self { quero, estado, tarefa }
    }

    pub fn mudar(&self, f: impl FnOnce(&mut Quero)) {
        self.quero.send_if_modified(|q| {
            let antes = q.clone();
            f(q);
            *q != antes
        });
    }

    pub fn manual(&self) -> bool {
        self.quero.borrow().manual
    }

    pub fn pedida(&self) -> bool {
        let q = self.quero.borrow();
        q.manual || q.continua
    }

    pub fn estado(&self) -> Estado {
        travar(&self.estado).clone()
    }
}

impl Drop for Gravador {
    fn drop(&mut self) {
        self.tarefa.abort();
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn limpeza_so_apaga_as_continuas_mais_antigas() {
        let base = std::env::temp_dir().join(format!("digivigcam-limpeza-{}", std::process::id()));
        let c = base.join(CONTINUAS);
        fs::create_dir_all(&c).unwrap();
        fs::create_dir_all(base.join(MANUAIS)).unwrap();
        let criar = |p: PathBuf| {
            fs::write(&p, [0; 100]).unwrap();
            p
        };
        let velho = criar(c.join("Zelador 2026-01-01 00-00-00.mp4"));
        let aberto = criar(c.join("A 2026-01-02 00-00-00.mp4"));
        let meio = criar(c.join("A 2026-01-03 00-00-00.mp4"));
        let novo = criar(c.join("A 2026-01-04 00-00-00.mp4"));
        let alheios = [criar(c.join("férias.mp4")), criar(c.join("A 2025-13-01 00-00-00.mp4")), criar(base.join(MANUAIS).join("A 2020-01-01 00-00-00.mp4"))];
        let d = Disco::default();
        travar(&d.abertos).insert(aberto.clone());
        assert_eq!(ocupado(&base), 400);
        d.limpar(&base, 400);
        assert!(velho.exists());
        d.limpar(&base, 200);
        assert!(!velho.exists() && aberto.exists() && !meio.exists() && novo.exists());
        assert!(alheios.iter().all(|a| a.exists()));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn nomes_de_arquivo() {
        assert_eq!(nome_seguro(" Portão: 1/2 "), "Portão_ 1_2");
        assert!(data_do_nome(Path::new("x/Portão 2027-01-01 10-20-30.mp4")).is_some());
        assert!(data_do_nome(Path::new("ã2027-01-01 10-20-30.mp4")).is_none());
        assert!(data_do_nome(Path::new("é.mp4")).is_none());
    }
}
