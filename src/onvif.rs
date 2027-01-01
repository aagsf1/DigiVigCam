//! Cliente ONVIF mínimo: só o necessário para saber se a câmera se move e para movê-la.
use base64::prelude::{Engine, BASE64_STANDARD};
use roxmltree::{Document, Node};
use sha1::{Digest, Sha1};
use std::net::Ipv4Addr;
use std::time::{Duration, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

const LIMITE: Duration = Duration::from_secs(5);
const MAX_RESPOSTA: u64 = 1 << 20;
/// Portas usuais do ONVIF, que variam com a marca.
pub const PORTAS: [u16; 5] = [80, 8000, 2020, 8080, 8899];

const CAPACIDADES: &str = "<GetCapabilities xmlns=\"http://www.onvif.org/ver10/device/wsdl\"><Category>All</Category></GetCapabilities>";
const PERFIS: &str = "<GetProfiles xmlns=\"http://www.onvif.org/ver10/media/wsdl\"/>";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Erro {
    /// Login recusado: não repetir, para não bloquear a conta na câmera.
    Recusado,
    /// A câmera não atende neste endereço.
    SemResposta,
    /// A câmera respondeu, mas não como esperado.
    Resposta,
}

/// O que a câmera sabe fazer, e como pedir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alvo {
    servico: (u16, String),
    perfil: String,
    pub move_se: bool,
    pub zoom: bool,
}

/// Velocidades de -1 a 1: direita, cima e aproximar são positivos.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Movimento {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

pub struct Onvif {
    ip: Ipv4Addr,
    usuario: String,
    senha: String,
    /// Relógio da câmera menos o do computador, em segundos: o login só vale se a hora bater com a dela.
    diferenca: i64,
}

fn escapar(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Dias desde 1970 a partir da data (algoritmo de Howard Hinnant).
fn dias(a: i64, m: i64, d: i64) -> i64 {
    let a = if m <= 2 { a - 1 } else { a };
    let era = a.div_euclid(400);
    let ano = a - era * 400;
    let dia = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + ano * 365 + ano / 4 - ano / 100 + dia - 719_468
}

fn iso(segundos: i64) -> String {
    let (z, s) = (segundos.div_euclid(86_400) + 719_468, segundos.rem_euclid(86_400));
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let ano = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * ano + ano / 4 - ano / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let a = ano + era * 400 + i64::from(m <= 2);
    format!("{a:04}-{m:02}-{:02}T{:02}:{:02}:{:02}Z", doy - (153 * mp + 2) / 5 + 1, s / 3600, s / 60 % 60, s % 60)
}

fn agora() -> i64 {
    UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs() as i64)
}

fn achar<'a>(n: Node<'a, 'a>, nome: &str) -> Option<Node<'a, 'a>> {
    n.descendants().find(|d| d.is_element() && d.tag_name().name() == nome)
}

fn texto<'a>(n: Node<'a, 'a>, nome: &str) -> Option<&'a str> {
    achar(n, nome)?.text().map(str::trim)
}

/// Porta e caminho de um endereço de serviço. O IP informado é ignorado: a senha só vai para a câmera cadastrada.
fn servico(x: &str) -> Option<(u16, String)> {
    let u = url::Url::parse(x).ok().filter(|u| u.scheme() == "http")?;
    Some((u.port_or_known_default()?, u.path().to_string()))
}

fn hora(doc: &Document) -> Option<i64> {
    let utc = achar(doc.root(), "UTCDateTime")?;
    let n = |nome| texto(utc, nome)?.parse::<i64>().ok();
    Some(dias(n("Year")?, n("Month")?, n("Day")?) * 86_400 + n("Hour")? * 3600 + n("Minute")? * 60 + n("Second")?)
}

fn descobrir_perfil(doc: &Document) -> Option<String> {
    let perfil = doc.descendants().find(|n| n.tag_name().name() == "Profiles" && achar(*n, "PTZConfiguration").is_some())?;
    perfil.attribute("token").map(str::to_string)
}

/// Perfis de vídeo para a tela cheia (o maior) e para o mosaico (o menor que ainda serve).
fn escolher_perfis(doc: &Document) -> Option<(String, String)> {
    let mut lista = vec![];
    let mut origem = None;
    for p in doc.descendants().filter(|n| n.tag_name().name() == "Profiles") {
        let Some(token) = p.attribute("token") else { continue };
        let video = achar(p, "VideoEncoderConfiguration");
        if video.and_then(|v| texto(v, "Encoding")).is_some_and(|e| matches!(e.to_ascii_uppercase().as_str(), "JPEG" | "MPEG4")) {
            continue;
        }
        // Um gravador ou uma câmera de duas lentes lista várias imagens: fica com a primeira.
        let desta = texto(p, "SourceToken");
        if *origem.get_or_insert(desta) != desta {
            continue;
        }
        let lado = |nome| video.and_then(|v| texto(v, nome)?.parse::<u64>().ok()).unwrap_or(0);
        lista.push((token.to_string(), lado("Width") * lado("Height")));
    }
    let sem_tamanho = lista.iter().any(|(_, t)| *t == 0);
    if !sem_tamanho {
        lista.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
    }
    let principal = lista.first()?.0.clone();
    let secundario = if sem_tamanho { lista.get(1) } else { lista.iter().rfind(|(_, t)| *t >= 320 * 180) };
    Some((principal.clone(), secundario.map_or(principal, |s| s.0.clone())))
}

impl Onvif {
    pub fn novo(ip: Ipv4Addr, usuario: &str, senha: &str) -> Self {
        Self { ip, usuario: usuario.into(), senha: senha.into(), diferenca: 0 }
    }

    /// `None`: a câmera não oferece PTZ.
    pub async fn consultar(&mut self, portas: &[u16]) -> Result<Option<Alvo>, Erro> {
        let raiz = self.achar_servico(portas).await?;
        self.consultar_servicos(&raiz).await
    }

    /// Endereços do vídeo principal e do secundário, com o IP cadastrado e sem login.
    pub async fn videos(&mut self, portas: &[u16]) -> Result<[url::Url; 2], Erro> {
        let raiz = self.achar_servico(portas).await?;
        let x = self.pedir(&raiz, CAPACIDADES, true).await?;
        let d = Document::parse(&x).map_err(|_| Erro::Resposta)?;
        let midia = achar(d.root(), "Media").and_then(|n| texto(n, "XAddr")).and_then(servico).ok_or(Erro::Resposta)?;
        let x = self.pedir(&midia, PERFIS, true).await?;
        let (principal, secundario) = escolher_perfis(&Document::parse(&x).map_err(|_| Erro::Resposta)?).ok_or(Erro::Resposta)?;
        let p = self.video(&midia, &principal).await?;
        // Sem o secundário, o mosaico usa o principal.
        let s = if secundario == principal { p.clone() } else { self.video(&midia, &secundario).await.unwrap_or_else(|_| p.clone()) };
        Ok([p, s])
    }

    async fn video(&self, midia: &(u16, String), perfil: &str) -> Result<url::Url, Erro> {
        let corpo = format!(
            "<GetStreamUri xmlns=\"http://www.onvif.org/ver10/media/wsdl\"><StreamSetup><Stream xmlns=\"http://www.onvif.org/ver10/schema\">RTP-Unicast</Stream><Transport xmlns=\"http://www.onvif.org/ver10/schema\"><Protocol>RTSP</Protocol></Transport></StreamSetup><ProfileToken>{}</ProfileToken></GetStreamUri>",
            escapar(perfil)
        );
        let x = self.pedir(midia, &corpo, true).await?;
        let d = Document::parse(&x).map_err(|_| Erro::Resposta)?;
        let mut u = texto(d.root(), "Uri").and_then(|t| url::Url::parse(t).ok()).filter(|u| u.scheme() == "rtsp").ok_or(Erro::Resposta)?;
        // Como nos serviços, o IP informado é ignorado: a senha só vai para a câmera cadastrada.
        u.set_ip_host(self.ip.into()).map_err(|_| Erro::Resposta)?;
        let _ = (u.set_username(""), u.set_password(None));
        Ok(u)
    }

    async fn achar_servico(&mut self, portas: &[u16]) -> Result<(u16, String), Erro> {
        let mut ultimo = Erro::SemResposta;
        for porta in portas {
            // Porta fechada ou filtrada não pode gastar o tempo das outras.
            if !matches!(timeout(Duration::from_secs(1), TcpStream::connect((self.ip, *porta))).await, Ok(Ok(_))) {
                continue;
            }
            let raiz = (*porta, "/onvif/device_service".to_string());
            let hora_xml = match self.pedir(&raiz, "<GetSystemDateAndTime xmlns=\"http://www.onvif.org/ver10/device/wsdl\"/>", false).await {
                Ok(x) if x.contains("DateTime") || x.contains("DateAndTime") => x,
                // Outro serviço atende nesta porta, como a página da câmera.
                Ok(_) => {
                    ultimo = Erro::Resposta;
                    continue;
                }
                // Há quem exija login até para a hora; segue com a do computador.
                Err(Erro::Recusado) => String::new(),
                Err(e) => {
                    ultimo = e;
                    continue;
                }
            };
            if let Some(h) = Document::parse(&hora_xml).ok().and_then(|d| hora(&d)) {
                self.diferenca = h - agora();
            }
            return Ok(raiz);
        }
        Err(ultimo)
    }

    async fn consultar_servicos(&self, raiz: &(u16, String)) -> Result<Option<Alvo>, Erro> {
        let x = self.pedir(raiz, CAPACIDADES, true).await?;
        let d = Document::parse(&x).map_err(|_| Erro::Resposta)?;
        let endereco = |nome| achar(d.root(), nome).and_then(|n| texto(n, "XAddr")).and_then(servico);
        let Some(ptz) = endereco("PTZ") else { return Ok(None) };
        let midia = endereco("Media").ok_or(Erro::Resposta)?;

        let x = self.pedir(&midia, PERFIS, true).await?;
        let Some(perfil) = descobrir_perfil(&Document::parse(&x).map_err(|_| Erro::Resposta)?) else { return Ok(None) };

        // Alguns modelos não respondem GetNodes; nesse caso, oferece tudo e a câmera ignora o que não tem.
        let (move_se, zoom) = match self.pedir(&ptz, "<GetNodes xmlns=\"http://www.onvif.org/ver20/ptz/wsdl\"/>", true).await {
            Ok(x) => {
                let d = Document::parse(&x).map_err(|_| Erro::Resposta)?;
                let tem = |nome| achar(d.root(), nome).is_some();
                (tem("ContinuousPanTiltVelocitySpace"), tem("ContinuousZoomVelocitySpace"))
            }
            Err(Erro::Resposta) => (true, true),
            Err(e) => return Err(e),
        };
        Ok((move_se || zoom).then_some(Alvo { servico: ptz, perfil, move_se, zoom }))
    }

    /// Começa a mover. Se o programa cair, a própria câmera para em 10 s.
    pub async fn mover(&self, a: &Alvo, m: Movimento) -> Result<(), Erro> {
        let mut v = String::new();
        if a.move_se && (m.x != 0.0 || m.y != 0.0) {
            v += &format!("<PanTilt xmlns=\"http://www.onvif.org/ver10/schema\" x=\"{:.2}\" y=\"{:.2}\"/>", m.x, m.y);
        }
        if a.zoom && m.zoom != 0.0 {
            v += &format!("<Zoom xmlns=\"http://www.onvif.org/ver10/schema\" x=\"{:.2}\"/>", m.zoom);
        }
        let corpo = format!(
            "<ContinuousMove xmlns=\"http://www.onvif.org/ver20/ptz/wsdl\"><ProfileToken>{}</ProfileToken><Velocity>{v}</Velocity><Timeout>PT10S</Timeout></ContinuousMove>",
            escapar(&a.perfil)
        );
        self.pedir(&a.servico, &corpo, true).await.map(|_| ())
    }

    pub async fn parar(&self, a: &Alvo) -> Result<(), Erro> {
        let corpo = format!(
            "<Stop xmlns=\"http://www.onvif.org/ver20/ptz/wsdl\"><ProfileToken>{}</ProfileToken><PanTilt>true</PanTilt><Zoom>true</Zoom></Stop>",
            escapar(&a.perfil)
        );
        self.pedir(&a.servico, &corpo, true).await.map(|_| ())
    }

    /// Cabeçalho WS-Security: a senha vai resumida com um número único e a hora, nunca em texto.
    fn seguranca(&self) -> String {
        let nonce: [u8; 16] = rand::random();
        let criado = iso(agora() + self.diferenca);
        let resumo = Sha1::new().chain_update(nonce).chain_update(&criado).chain_update(&self.senha).finalize();
        format!(
            "<s:Header><Security s:mustUnderstand=\"1\" xmlns=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd\"><UsernameToken><Username>{}</Username><Password Type=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest\">{}</Password><Nonce EncodingType=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary\">{}</Nonce><Created xmlns=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd\">{criado}</Created></UsernameToken></Security></s:Header>",
            escapar(&self.usuario),
            BASE64_STANDARD.encode(resumo),
            BASE64_STANDARD.encode(nonce),
        )
    }

    async fn pedir(&self, servico: &(u16, String), corpo: &str, login: bool) -> Result<String, Erro> {
        let cabecalho = if login { self.seguranca() } else { String::new() };
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\">{cabecalho}<s:Body>{corpo}</s:Body></s:Envelope>"
        );
        let (mut codigo, mut cab, mut resp) = self.http(servico, &xml, None).await?;
        if codigo == 401 && login {
            // A câmera quer o login do HTTP em vez do que vai dentro da mensagem. Uma tentativa só.
            let desafio = cab.lines().find_map(|l| {
                let (nome, valor) = l.split_once(':')?;
                nome.eq_ignore_ascii_case("www-authenticate").then(|| valor.trim())
            });
            let mut cliente = http_auth::PasswordClient::try_from(desafio.ok_or(Erro::Recusado)?).map_err(|_| Erro::Recusado)?;
            let p = http_auth::PasswordParams { username: &self.usuario, password: &self.senha, uri: &servico.1, method: "POST", body: Some(xml.as_bytes()) };
            let auth = cliente.respond(&p).map_err(|_| Erro::Recusado)?;
            (codigo, cab, resp) = self.http(servico, &xml, Some(&auth)).await?;
            let _ = cab;
        }
        if (200..300).contains(&codigo) {
            return Ok(resp);
        }
        let minusculas = resp.to_lowercase();
        let recusado = matches!(codigo, 401 | 403) || ["notauthorized", "not authorized", "failedauthentication"].iter().any(|t| minusculas.contains(t));
        Err(if recusado { Erro::Recusado } else { Erro::Resposta })
    }

    async fn http(&self, (porta, caminho): &(u16, String), xml: &str, auth: Option<&str>) -> Result<(u16, String, String), Erro> {
        let troca = async {
            let mut s = TcpStream::connect((self.ip, *porta)).await?;
            let auth = auth.map(|a| format!("Authorization: {a}\r\n")).unwrap_or_default();
            let pedido = format!(
                "POST {caminho} HTTP/1.1\r\nHost: {}:{porta}\r\nContent-Type: application/soap+xml; charset=utf-8\r\n{auth}Content-Length: {}\r\nConnection: close\r\n\r\n{xml}",
                self.ip,
                xml.len()
            );
            s.write_all(pedido.as_bytes()).await?;
            let mut s = s.take(MAX_RESPOSTA);
            let mut b = Vec::new();
            // Há câmeras que não fecham a conexão: para quando o corpo estiver completo.
            while !completa(&b) && s.read_buf(&mut b).await? > 0 {}
            Ok::<_, std::io::Error>(b)
        };
        let b = timeout(LIMITE, troca).await.map_err(|_| Erro::SemResposta)?.map_err(|_| Erro::SemResposta)?;
        separar(&b).ok_or(Erro::Resposta)
    }
}

fn cabecalho(b: &[u8]) -> Option<(String, &[u8])> {
    let p = b.windows(4).position(|w| w == b"\r\n\r\n")?;
    Some((String::from_utf8_lossy(&b[..p]).into_owned(), &b[p + 4..]))
}

fn campo<'a>(cab: &'a str, nome: &str) -> Option<&'a str> {
    cab.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.eq_ignore_ascii_case(nome)).map(|(_, v)| v.trim()))
}

fn em_partes(cab: &str) -> bool {
    campo(cab, "transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked"))
}

fn completa(b: &[u8]) -> bool {
    let Some((cab, corpo)) = cabecalho(b) else { return false };
    if em_partes(&cab) {
        return juntar(corpo).is_some();
    }
    campo(&cab, "content-length").and_then(|v| v.parse().ok()).is_some_and(|n: usize| corpo.len() >= n)
}

/// Junta um corpo enviado em partes; `None` se ainda falta alguma.
fn juntar(mut b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let p = b.windows(2).position(|w| w == b"\r\n")?;
        let n = usize::from_str_radix(std::str::from_utf8(&b[..p]).ok()?.split(';').next()?.trim(), 16).ok()?;
        if n == 0 {
            return Some(out);
        }
        out.extend_from_slice(b.get(p + 2..(p + 2).checked_add(n)?)?);
        b = b.get(p + n + 4..)?;
    }
}

fn separar(b: &[u8]) -> Option<(u16, String, String)> {
    let (cab, corpo) = cabecalho(b)?;
    let codigo = cab.split(' ').nth(1)?.parse().ok()?;
    let corpo = if em_partes(&cab) { juntar(corpo)? } else { corpo.to_vec() };
    Some((codigo, cab, String::from_utf8_lossy(&corpo).into_owned()))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn datas_vao_e_voltam() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(1_798_761_599), "2026-12-31T23:59:59Z");
        assert_eq!(dias(2024, 2, 29) * 86_400, 1_709_164_800);
        assert_eq!(iso(1_709_164_800), "2024-02-29T00:00:00Z");
    }

    #[test]
    fn senha_so_vai_para_a_camera_cadastrada() {
        assert_eq!(servico("http://10.0.0.9:8899/onvif/ptz"), Some((8899, "/onvif/ptz".into())));
        assert_eq!(servico("http://10.0.0.9/onvif/ptz"), Some((80, "/onvif/ptz".into())));
        assert_eq!(servico("ftp://x/"), None);
    }

    #[test]
    fn escolhe_o_maior_e_o_menor_video_da_mesma_lente() {
        let p = |t: &str, lente: &str, cod: &str, l: u32, a: u32| {
            format!("<Profiles token=\"{t}\"><S><SourceToken>{lente}</SourceToken></S><VideoEncoderConfiguration><Encoding>{cod}</Encoding><Resolution><Width>{l}</Width><Height>{a}</Height></Resolution></VideoEncoderConfiguration></Profiles>")
        };
        let escolher = |x: String| escolher_perfis(&Document::parse(&format!("<R>{x}</R>")).unwrap());
        let dois = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        let x = p("foto", "1", "JPEG", 3840, 2160) + &p("sub", "1", "H264", 640, 360) + &p("min", "1", "H264", 160, 120) + &p("main", "1", "H265", 2560, 1440) + &p("outra", "2", "H264", 3840, 2160);
        assert_eq!(escolher(x), dois("main", "sub"));
        assert_eq!(escolher(p("so", "1", "H264", 1280, 720)), dois("so", "so"));
        assert_eq!(escolher("<Profiles token=\"a\"/><Profiles token=\"b\"/><Profiles token=\"c\"/>".into()), dois("a", "b"));
        assert_eq!(escolher(String::new()), None);
    }

    #[test]
    fn corpo_em_partes() {
        let r = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        assert!(completa(r) && !completa(&r[..r.len() - 6]));
        assert_eq!(separar(r).unwrap().2, "abcde");
    }
}
