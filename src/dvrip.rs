//! Movimento pelo protocolo das câmeras do VMS (Xiongmai, porta 34567), para as que não atendem por ONVIF.
//! Formato conferido com a documentação aberta do projeto python-dvr (OpenIPC, MIT).
use crate::onvif::{Erro, Movimento};
use md5::{Digest, Md5};
use serde_json::{json, Value};
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

const LIMITE: Duration = Duration::from_secs(4);
const LOGIN: u16 = 1000;
const PTZ: u16 = 1400;

pub struct Dvrip {
    endereco: (Ipv4Addr, u16),
    usuario: String,
    resumo: String,
    conexao: Option<(TcpStream, u32)>,
    sequencia: u32,
    /// Direção em andamento: a parada precisa repetir o mesmo comando.
    atual: Option<(&'static str, u8)>,
}

/// Resumo da senha no formato do fabricante.
fn resumir(senha: &str) -> String {
    const LETRAS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    Md5::digest(senha).chunks(2).map(|p| LETRAS[(usize::from(p[0]) + usize::from(p[1])) % 62] as char).collect()
}

fn comando(m: Movimento) -> Option<(&'static str, u8)> {
    let sinal = |v: f32| if v > 0.0 { 1 } else if v < 0.0 { -1 } else { 0 };
    let nome = match (sinal(m.x), sinal(m.y), sinal(m.zoom)) {
        (0, 1, _) => "DirectionUp",
        (0, -1, _) => "DirectionDown",
        (-1, 0, _) => "DirectionLeft",
        (1, 0, _) => "DirectionRight",
        (-1, 1, _) => "DirectionLeftUp",
        (-1, -1, _) => "DirectionLeftDown",
        (1, 1, _) => "DirectionRightUp",
        (1, -1, _) => "DirectionRightDown",
        (_, _, 1) => "ZoomTile",
        (_, _, -1) => "ZoomWide",
        _ => return None,
    };
    let v = m.x.abs().max(m.y.abs()).max(m.zoom.abs());
    Some((nome, (v * 8.0).ceil().clamp(1.0, 8.0) as u8))
}

impl Dvrip {
    pub fn novo(endereco: (Ipv4Addr, u16), usuario: &str, senha: &str) -> Self {
        Self { endereco, usuario: usuario.into(), resumo: resumir(senha), conexao: None, sequencia: 0, atual: None }
    }

    pub async fn conectar(&mut self) -> Result<(), Erro> {
        if self.conexao.is_some() {
            return Ok(());
        }
        let s = timeout(LIMITE, TcpStream::connect(self.endereco)).await.map_err(|_| Erro::SemResposta)?.map_err(|_| Erro::SemResposta)?;
        self.conexao = Some((s, 0));
        let r = self
            .trocar(LOGIN, &json!({ "EncryptType": "MD5", "LoginType": "DVRIP-Web", "PassWord": self.resumo, "UserName": self.usuario }))
            .await?;
        let sessao = r["SessionID"].as_str().and_then(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok());
        match (aceito(&r), sessao) {
            (true, Some(n)) => {
                if let Some(c) = &mut self.conexao {
                    c.1 = n;
                }
                Ok(())
            }
            _ => {
                self.conexao = None;
                Err(Erro::Recusado)
            }
        }
    }

    pub async fn mover(&mut self, m: Movimento) -> Result<(), Erro> {
        let Some(novo) = comando(m) else { return Ok(()) };
        if self.atual.is_some_and(|a| a != novo) {
            self.parar().await?;
        }
        self.atual = Some(novo);
        self.enviar(novo, 65535).await
    }

    pub async fn parar(&mut self) -> Result<(), Erro> {
        let Some(a) = self.atual else { return Ok(()) };
        self.enviar(a, -1).await?;
        self.atual = None;
        Ok(())
    }

    async fn enviar(&mut self, (nome, passo): (&str, u8), posicao: i32) -> Result<(), Erro> {
        // A câmera derruba conexões paradas: se a antiga falhar, tenta uma vez com uma nova.
        let reaproveitada = self.conexao.is_some();
        match self.enviar_uma_vez(nome, passo, posicao).await {
            Err(Erro::SemResposta) if reaproveitada => self.enviar_uma_vez(nome, passo, posicao).await,
            r => r,
        }
    }

    async fn enviar_uma_vez(&mut self, nome: &str, passo: u8, posicao: i32) -> Result<(), Erro> {
        self.conectar().await?;
        let sessao = self.conexao.as_ref().map_or(0, |c| c.1);
        let corpo = json!({
            "Name": "OPPTZControl",
            "SessionID": format!("0x{sessao:08X}"),
            "OPPTZControl": { "Command": nome, "Parameter": {
                "AUX": { "Number": 0, "Status": "On" }, "Channel": 0, "MenuOpts": "Enter",
                "POINT": { "bottom": 0, "left": 0, "right": 0, "top": 0 },
                "Pattern": "SetBegin", "Preset": posicao, "Step": passo, "Tour": 0
            }}
        });
        let r = self.trocar(PTZ, &corpo).await?;
        if aceito(&r) { Ok(()) } else { Err(Erro::Resposta) }
    }

    /// Envia e espera a resposta. Qualquer falha descarta a conexão.
    async fn trocar(&mut self, tipo: u16, corpo: &Value) -> Result<Value, Erro> {
        let (mut s, sessao) = self.conexao.take().ok_or(Erro::SemResposta)?;
        self.sequencia += 1;
        let mut dados = corpo.to_string().into_bytes();
        dados.extend_from_slice(b"\n\0");
        let mut p = vec![0xff, 0, 0, 0];
        p.extend_from_slice(&sessao.to_le_bytes());
        p.extend_from_slice(&self.sequencia.to_le_bytes());
        p.extend_from_slice(&[0, 0]);
        p.extend_from_slice(&tipo.to_le_bytes());
        p.extend_from_slice(&(dados.len() as u32).to_le_bytes());
        p.extend_from_slice(&dados);
        let troca = async {
            s.write_all(&p).await?;
            loop {
                let mut cab = [0u8; 20];
                s.read_exact(&mut cab).await?;
                let tam = u32::from_le_bytes([cab[16], cab[17], cab[18], cab[19]]);
                if cab[0] != 0xff || tam > 1 << 20 {
                    return Err(std::io::ErrorKind::InvalidData.into());
                }
                let mut b = vec![0; tam as usize];
                s.read_exact(&mut b).await?;
                // A resposta tem o número do pedido mais um; avisos da câmera são ignorados.
                if u16::from_le_bytes([cab[14], cab[15]]) == tipo + 1 {
                    return Ok::<_, std::io::Error>(b);
                }
            }
        };
        let b = timeout(LIMITE, troca).await.map_err(|_| Erro::SemResposta)?.map_err(|_| Erro::SemResposta)?;
        let fim = b.iter().rposition(|x| *x == b'}').map_or(0, |i| i + 1);
        let v = serde_json::from_slice(&b[..fim]).map_err(|_| Erro::Resposta)?;
        self.conexao = Some((s, sessao));
        Ok(v)
    }
}

fn aceito(r: &Value) -> bool {
    matches!(r["Ret"].as_i64(), Some(100 | 515))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn resumo_da_senha_vazia_e_o_conhecido() {
        assert_eq!(resumir(""), "tlJwpbo6");
    }

    #[test]
    fn direcoes() {
        let m = |x, y, zoom| comando(Movimento { x, y, zoom });
        assert_eq!(m(0.0, 0.5, 0.0), Some(("DirectionUp", 4)));
        assert_eq!(m(-1.0, -1.0, 0.0), Some(("DirectionLeftDown", 8)));
        assert_eq!(m(0.0, 0.0, 0.1), Some(("ZoomTile", 1)));
        assert_eq!(m(0.0, 0.0, 0.0), None);
    }
}
