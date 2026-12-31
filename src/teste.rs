//! Teste de transmissão: descobre se o atraso nasce na câmera e se outro modo de envio o reduz.
//! O texto do resultado não traz endereço, usuário nem senha, para poder ser copiado e enviado.
use crate::config::{Camera, Fluxo};
use crate::video::{abrir, Falha};
use futures_util::StreamExt;
use retina::client::Transport;
use retina::codec::CodecItem;
use retina::rtcp::TypedPacketRef;
use std::fmt::Write;
use std::time::Duration;
use tokio::time::{timeout, Instant};

const DURACAO: Duration = Duration::from_secs(12);
const RTP_POR_MS: f64 = 90.0;

/// Quadro recebido: segundos desde o PLAY, tempo da mídia em ms e se é quadro-chave.
struct Quadro {
    t: f64,
    midia: f64,
    chave: bool,
}

#[derive(Default)]
struct Medida {
    quadros: Vec<Quadro>,
    /// Quanto o último quadro recebido estava atrás do relógio de mídia da câmera, em ms, a cada relatório dela.
    atras: Vec<f64>,
    perdas: u32,
}

impl Medida {
    fn resumo(&self) -> String {
        let (Some(p), Some(u)) = (self.quadros.first(), self.quadros.last()) else { return "sem vídeo".into() };
        let (real, midia) = ((u.t - p.t) * 1000.0, u.midia - p.midia);
        if real < 1000.0 {
            return "vídeo insuficiente".into();
        }
        let mut s = format!("1º quadro {:.1} s; {:.0} q/s", p.t, (self.quadros.len() - 1) as f64 * 1000.0 / real);
        // Relógio medido na segunda metade, para o começo acelerado não atrapalhar.
        let meio = &self.quadros[self.quadros.len() / 2];
        let ritmo = (u.midia - meio.midia) / ((u.t - meio.t) * 1000.0).max(1.0);
        let _ = write!(s, "; relógio {ritmo:.2}x; adiantou {:.0} ms", midia - real * ritmo);
        let chaves: Vec<f64> = self.quadros.iter().filter(|q| q.chave).map(|q| q.midia).collect();
        if let [a, .., b] = chaves[..] {
            let _ = write!(s, "; chave a cada {:.1} s", (b - a) / (chaves.len() - 1) as f64 / 1000.0);
        }
        // O maior intervalo sem quadro mostra se a transmissão engasga.
        let pausa = self.quadros.windows(2).map(|q| q[1].t - q[0].t).fold(0.0, f64::max);
        let _ = write!(s, "; maior pausa {:.0} ms; perdas {}", pausa * 1000.0, self.perdas);
        match self.atras.iter().copied().reduce(f64::max) {
            Some(m) => {
                let min = self.atras.iter().copied().fold(f64::INFINITY, f64::min);
                let _ = write!(s, "; atrás do relógio da câmera {min:.0} a {m:.0} ms ({} relatórios)", self.atras.len());
            }
            None => s.push_str("; câmera não enviou relatório de relógio"),
        }
        s
    }
}

async fn medir(cam: &Camera, fluxo: Fluxo, senha: &str, transporte: Transport) -> Result<Medida, Falha> {
    let inicio = Instant::now();
    let mut sessao = match timeout(Duration::from_secs(8), abrir(cam, fluxo, senha, transporte)).await {
        Ok(r) => r?,
        Err(_) => return Err(Falha::Outra("não respondeu")),
    };
    let mut m = Medida::default();
    let mut ultimo_rtp: Option<u32> = None;
    let fim = Instant::now() + DURACAO;
    while let Ok(Some(item)) = tokio::time::timeout_at(fim, sessao.next()).await {
        match item {
            Ok(CodecItem::VideoFrame(q)) => {
                let ts = q.timestamp();
                ultimo_rtp = Some(ts.timestamp() as u32);
                m.perdas += u32::from(q.loss());
                m.quadros.push(Quadro {
                    t: inicio.elapsed().as_secs_f64(),
                    midia: ts.elapsed() as f64 / RTP_POR_MS,
                    chave: q.is_random_access_point(),
                });
            }
            Ok(CodecItem::Rtcp(r)) => {
                for p in r.pkts() {
                    if let (Ok(Some(TypedPacketRef::SenderReport(sr))), Some(rtp)) = (p.as_typed(), ultimo_rtp) {
                        m.atras.push(f64::from(sr.rtp_timestamp().wrapping_sub(rtp) as i32) / RTP_POR_MS);
                    }
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    Ok(m)
}

async fn testar_camera(cam: Camera, senha: String) -> String {
    let mut s = format!("{}\n", cam.nome);
    for (fluxo, nome) in [(Fluxo::Secundario, "mosaico"), (Fluxo::Principal, "tela cheia")] {
        for (transporte, modo) in [(Transport::Tcp(Default::default()), "TCP"), (Transport::Udp(Default::default()), "UDP")] {
            let r = match medir(&cam, fluxo, &senha, transporte).await {
                Ok(m) => m.resumo(),
                Err(Falha::Outra(t)) => t.to_string(),
                // Login recusado: não insiste nos outros modos.
                Err(Falha::Parar(_)) => {
                    s.push_str("  a câmera recusou o acesso; teste interrompido\n");
                    return s;
                }
            };
            let _ = writeln!(s, "  {nome}, {modo}: {r}");
        }
    }
    s
}

/// Testa todas as câmeras ao mesmo tempo. Leva perto de um minuto.
pub async fn testar(cams: Vec<(Camera, String)>) -> String {
    let tarefas: Vec<_> = cams.into_iter().map(|(c, s)| tokio::spawn(testar_camera(c, s))).collect();
    let mut texto = format!("DigiVigCam {}, teste de transmissão\n", env!("CARGO_PKG_VERSION"));
    for t in tarefas {
        texto.push_str(&t.await.unwrap_or_else(|_| "teste interrompido\n".into()));
    }
    texto
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn resumo_mostra_video_guardado_e_atraso_da_camera() {
        // 10 quadros/s; os 20 primeiros chegam de uma vez, como numa câmera que manda vídeo guardado.
        let quadros = (0..100)
            .map(|i| Quadro { t: if i < 20 { 0.5 } else { 0.5 + f64::from(i - 19) * 0.1 }, midia: f64::from(i) * 100.0, chave: i % 20 == 0 })
            .collect();
        let r = Medida { quadros, atras: vec![2900.0, 3000.0], perdas: 0 }.resumo();
        assert!(r.contains("relógio 1.00x; adiantou 1900 ms"), "{r}");
        assert!(r.contains("chave a cada 2.0 s"), "{r}");
        assert!(r.contains("2900 a 3000 ms (2 relatórios)"), "{r}");
        assert_eq!(Medida::default().resumo(), "sem vídeo");
    }
}
