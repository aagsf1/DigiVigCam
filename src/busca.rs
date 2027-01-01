//! Busca de câmeras na rede da casa: pergunta a todos e escuta quem responde, sem testar porta por porta e sem senha.
//! Usa o WS-Discovery (padrão ONVIF) e a pergunta equivalente das câmeras do VMS.
use crate::config::Familia;
use roxmltree::Document;
use serde::Serialize;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket as StdUdp};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::time::{sleep, timeout_at, Instant};

const DURACAO: Duration = Duration::from_secs(4);
const GRUPO_ONVIF: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const PORTA_ONVIF: u16 = 3702;
const PORTA_VMS: u16 = 34569;
/// Porta ONVIF usada pelos módulos Xiongmai.
const ONVIF_XIONGMAI: u16 = 8899;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Achada {
    pub ip: Ipv4Addr,
    /// Como a câmera se identifica; pode vir vazio.
    pub nome: String,
    pub familia: Familia,
    /// Falso: a câmera respondeu ao padrão comum, que não diz qual é o tipo de endereço de vídeo.
    pub certo: bool,
}

/// Uma pergunta, o endereço para onde vai e o soquete que ouve as respostas.
pub struct Pergunta {
    pub soquete: StdUdp,
    pub destino: SocketAddr,
    pub dados: Vec<u8>,
}

fn limpar(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(40).collect::<String>().trim().to_string()
}

fn ler_onvif(ip: Ipv4Addr, b: &[u8]) -> Option<Achada> {
    let texto = std::str::from_utf8(b).ok()?;
    let d = Document::parse(texto.trim_start_matches('\u{feff}').trim()).ok()?;
    let p = d.descendants().find(|n| n.tag_name().name() == "ProbeMatch")?;
    let campo = |nome| p.descendants().find(|n| n.tag_name().name() == nome).and_then(|n| n.text()).unwrap_or("");
    // Impressoras e computadores também respondem a esta pergunta.
    if !campo("Types").contains("NetworkVideoTransmitter") && !campo("Scopes").contains("onvif://www.onvif.org") {
        return None;
    }
    let escopo = |nome: &str| {
        let v = campo("Scopes").split_whitespace().find_map(|s| s.strip_prefix("onvif://www.onvif.org/")?.strip_prefix(nome)?.strip_prefix('/'))?;
        Some(limpar(&percent_encoding::percent_decode_str(v).decode_utf8_lossy())).filter(|v| !v.is_empty())
    };
    let nome = match (escopo("name"), escopo("hardware")) {
        (Some(n), Some(h)) if !n.contains(&h) => limpar(&format!("{n} {h}")),
        (n, h) => n.or(h).unwrap_or_default(),
    };
    let xiongmai = campo("XAddrs").split_whitespace().filter_map(|x| url::Url::parse(x).ok()).any(|u| u.port() == Some(ONVIF_XIONGMAI));
    Some(Achada { ip, nome, familia: if xiongmai { Familia::Xiongmai } else { Familia::Uniview }, certo: false })
}

fn ler_vms(ip: Ipv4Addr, b: &[u8]) -> Option<Achada> {
    // 1531: resposta à busca. A própria pergunta (1530) também volta para quem a fez.
    if b.len() < 20 || b[0] != 0xff || u16::from_le_bytes([b[14], b[15]]) != 1531 {
        return None;
    }
    let fim = b.iter().rposition(|c| *c == b'}')? + 1;
    let v: serde_json::Value = serde_json::from_slice(b.get(20..fim)?).ok()?;
    let nome = limpar(v["NetWork.NetCommon"]["HostName"].as_str()?);
    Some(Achada { ip, nome: if nome.eq_ignore_ascii_case("localhost") { String::new() } else { nome }, familia: Familia::Xiongmai, certo: true })
}

/// Junta as respostas da mesma câmera: vale o tipo confirmado e o nome que houver.
fn anotar(lista: &mut BTreeMap<Ipv4Addr, Achada>, nova: Achada) {
    let a = lista.entry(nova.ip).or_insert_with(|| nova.clone());
    if nova.certo {
        (a.familia, a.certo) = (nova.familia, true);
    }
    if a.nome.is_empty() {
        a.nome = nova.nome;
    }
}

pub async fn perguntar(perguntas: Vec<Pergunta>, duracao: Duration) -> Vec<Achada> {
    let lista = Arc::new(Mutex::new(BTreeMap::new()));
    let fim = Instant::now() + duracao;
    let tarefas = perguntas.into_iter().filter_map(|p| {
        let s = Arc::new(UdpSocket::from_std(p.soquete).ok()?);
        let (lista, envio) = (lista.clone(), s.clone());
        Some(async move {
            let enviar = async {
                // Repete uma vez: estas mensagens se perdem com facilidade.
                let _ = envio.send_to(&p.dados, p.destino).await;
                sleep(duracao / 4).await;
                let _ = envio.send_to(&p.dados, p.destino).await;
            };
            let ouvir = async {
                let mut b = vec![0; 65_535];
                while let Ok(r) = timeout_at(fim, s.recv_from(&mut b)).await {
                    // No Windows, um destino sem resposta aparece como erro na leitura seguinte.
                    let Ok((n, SocketAddr::V4(de))) = r else {
                        sleep(Duration::from_millis(20)).await;
                        continue;
                    };
                    let ip = *de.ip();
                    if !(ip.is_private() || ip.is_loopback()) {
                        continue;
                    }
                    if let Some(a) = ler_vms(ip, &b[..n]).or_else(|| ler_onvif(ip, &b[..n])) {
                        anotar(&mut lista.lock().unwrap_or_else(|e| e.into_inner()), a);
                    }
                }
            };
            tokio::join!(enviar, ouvir);
        })
    });
    futures_util::future::join_all(tarefas).await;
    let l = lista.lock().unwrap_or_else(|e| e.into_inner());
    l.values().cloned().collect()
}

fn pergunta_onvif() -> Vec<u8> {
    let (a, b) = (rand::random::<u128>(), "http://schemas.xmlsoap.org/ws/2005/04/discovery");
    let h = format!("{a:032x}");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\" xmlns:a=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\"><s:Header><a:Action s:mustUnderstand=\"1\">{b}/Probe</a:Action><a:MessageID>uuid:{}-{}-{}-{}-{}</a:MessageID><a:ReplyTo><a:Address>http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous</a:Address></a:ReplyTo><a:To s:mustUnderstand=\"1\">urn:schemas-xmlsoap-org:ws:2005:04:discovery</a:To></s:Header><s:Body><Probe xmlns=\"{b}\"><d:Types xmlns:d=\"{b}\" xmlns:dp0=\"http://www.onvif.org/ver10/network/wsdl\">dp0:NetworkVideoTransmitter</d:Types></Probe></s:Body></s:Envelope>",
        &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]
    )
    .into_bytes()
}

fn pergunta_vms() -> Vec<u8> {
    let mut b = vec![0; 20];
    b[0] = 0xff;
    b[14..16].copy_from_slice(&1530u16.to_le_bytes());
    b
}

fn soquete(ip: Ipv4Addr, porta: u16) -> io::Result<Socket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    // O VMS aberto no mesmo computador usa a mesma porta.
    s.set_reuse_address(porta != 0)?;
    s.set_broadcast(true)?;
    s.set_nonblocking(true)?;
    s.bind(&SocketAddrV4::new(ip, porta).into())?;
    Ok(s)
}

/// Pergunta em cada rede local do computador (cabo, Wi-Fi). Leva cerca de 4 segundos.
pub async fn buscar() -> Result<Vec<Achada>, &'static str> {
    let mut perguntas = vec![];
    for i in if_addrs::get_if_addrs().map_err(|_| "Não foi possível consultar as redes deste computador.")? {
        let if_addrs::IfAddr::V4(v) = &i.addr else { continue };
        if !v.ip.is_private() {
            continue;
        }
        if let Ok(s) = soquete(v.ip, 0).and_then(|s| s.set_multicast_if_v4(&v.ip).map(|()| s)) {
            perguntas.push(Pergunta { soquete: s.into(), destino: (IpAddr::V4(GRUPO_ONVIF), PORTA_ONVIF).into(), dados: pergunta_onvif() });
        }
        // As câmeras do VMS respondem para a porta 34569, de onde a pergunta precisa sair.
        let difusao = Ipv4Addr::from(u32::from(v.ip) | !u32::from(v.netmask));
        if let Ok(s) = soquete(v.ip, PORTA_VMS).or_else(|_| soquete(v.ip, 0)) {
            perguntas.push(Pergunta { soquete: s.into(), destino: (IpAddr::V4(difusao), PORTA_VMS).into(), dados: pergunta_vms() });
        }
    }
    if perguntas.is_empty() {
        return Err("Este computador não está conectado a uma rede local.");
    }
    // Resposta enviada a todos, e não só a quem perguntou, chega apenas a um soquete sem endereço fixo.
    if let Ok(s) = soquete(Ipv4Addr::UNSPECIFIED, PORTA_VMS) {
        perguntas.push(Pergunta { soquete: s.into(), destino: (Ipv4Addr::BROADCAST, PORTA_VMS).into(), dados: pergunta_vms() });
    }
    Ok(perguntar(perguntas, DURACAO).await)
}

#[cfg(test)]
mod testes {
    use super::*;

    const IP: Ipv4Addr = Ipv4Addr::LOCALHOST;

    fn onvif(tipos: &str, escopos: &str, porta: u16) -> Vec<u8> {
        format!("<?xml version=\"1.0\"?><E><B><d:ProbeMatches xmlns:d=\"x\"><d:ProbeMatch><d:Types>{tipos}</d:Types><d:Scopes>{escopos}</d:Scopes><d:XAddrs>http://10.0.0.5:{porta}/onvif/device_service</d:XAddrs></d:ProbeMatch></d:ProbeMatches></B></E>").into_bytes()
    }

    fn vms(nome: &str) -> Vec<u8> {
        let mut b = pergunta_vms();
        b[14..16].copy_from_slice(&1531u16.to_le_bytes());
        b.extend(format!("{{ \"NetWork.NetCommon\" : {{ \"HostName\" : \"{nome}\" }}, \"Ret\" : 100 }}\n\0").into_bytes());
        b
    }

    #[test]
    fn so_cameras_entram() {
        let a = ler_onvif(IP, &onvif("dn:NetworkVideoTransmitter", "onvif://www.onvif.org/name/Cam%20A onvif://www.onvif.org/hardware/X1", 80)).unwrap();
        assert_eq!((a.nome.as_str(), a.familia, a.certo), ("Cam A X1", Familia::Uniview, false));
        assert_eq!(ler_onvif(IP, &onvif("dn:NetworkVideoTransmitter", "", 8899)).unwrap().familia, Familia::Xiongmai);
        assert_eq!(ler_onvif(IP, &onvif("wsdp:Device pub:Computer", "", 5357)), None);
        assert_eq!(ler_vms(IP, &pergunta_vms()), None);
        assert_eq!(ler_vms(IP, b"\xff"), None);
        assert_eq!(ler_vms(IP, &vms("LocalHost")).unwrap().nome, "");
    }

    #[tokio::test]
    async fn junta_as_respostas_da_mesma_camera() {
        let mut perguntas = vec![];
        for (dados, resposta) in [(pergunta_onvif(), onvif("dn:NetworkVideoTransmitter", "onvif://www.onvif.org/name/H1", 80)), (pergunta_vms(), vms("LocalHost"))] {
            let cam = UdpSocket::bind((IP, 0)).await.unwrap();
            perguntas.push(Pergunta { soquete: soquete(IP, 0).unwrap().into(), destino: cam.local_addr().unwrap(), dados });
            tokio::spawn(async move {
                let mut b = [0; 2000];
                while let Ok((_, de)) = cam.recv_from(&mut b).await {
                    cam.send_to(&resposta, de).await.unwrap();
                }
            });
        }
        let r = perguntar(perguntas, Duration::from_millis(300)).await;
        assert_eq!(r, [Achada { ip: IP, nome: "H1".into(), familia: Familia::Xiongmai, certo: true }]);
    }
}
