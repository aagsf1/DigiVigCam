//! Cadastro das câmeras. As senhas nunca passam por aqui: ficam no cofre (ver `ponte::Cofre`).
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use url::Url;

/// Formato do endereço RTSP, que muda conforme o fabricante do módulo da câmera.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Familia {
    /// `/media/video1` (câmeras do Guard Home).
    Uniview,
    /// `/user=..&password=..&channel=1&stream=0.sdp?` (câmeras do VMS).
    Xiongmai,
    /// `/profile0` (câmeras do CareCam, com servidor da YGTek).
    Ygtek,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fluxo {
    Principal,
    Secundario,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Camera {
    /// Identificador estável; também é a chave da senha no cofre.
    pub id: u32,
    pub nome: String,
    pub ip: Ipv4Addr,
    #[serde(default = "porta_padrao")]
    pub porta: u16,
    pub usuario: String,
    pub familia: Familia,
    /// Se a câmera se move, segundo a pessoa. Ausente nos cadastros anteriores à 0.8.5: ver `tem_ptz`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ptz: Option<bool>,
    /// Gravar também o som. Desligado até a pessoa marcar.
    #[serde(default)]
    pub som: bool,
}

fn porta_padrao() -> u16 {
    554
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub cameras: Vec<Camera>,
    #[serde(default)]
    pub gravacao: Gravacao,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Gravacao {
    /// Ausente: a pasta padrão, em Vídeos.
    pub pasta: Option<PathBuf>,
    /// Espaço para todas as gravações contínuas juntas, em GB.
    pub limite_gb: u32,
    /// Câmeras que gravam o tempo todo.
    pub continuas: Vec<u32>,
}

impl Default for Gravacao {
    fn default() -> Self {
        Self { pasta: None, limite_gb: 50, continuas: vec![] }
    }
}

impl Config {
    pub fn validar(&self) -> Result<(), String> {
        for (i, c) in self.cameras.iter().enumerate() {
            c.validar()?;
            if self.cameras[..i].iter().any(|o| o.id == c.id) {
                return Err(format!("{}: identificador repetido", c.nome));
            }
        }
        if !(1..=100_000).contains(&self.gravacao.limite_gb) {
            return Err("Informe um limite de gravação a partir de 1 GB.".into());
        }
        if self.gravacao.pasta.as_ref().is_some_and(|p| !p.is_absolute()) {
            return Err("Informe a pasta das gravações com o caminho completo (ex.: D:\\Gravações).".into());
        }
        Ok(())
    }
}

impl Camera {
    /// Sem a informação, vale o que o programa fazia antes: só o tipo CareCam, que ele ainda não move, fica sem controles.
    pub fn tem_ptz(&self) -> bool {
        self.ptz.unwrap_or(self.familia != Familia::Ygtek)
    }

    /// Igual em tudo o que afeta o vídeo. O som só afeta a gravação.
    pub fn mesma_conexao(&self, outra: &Camera) -> bool {
        Camera { ptz: outra.ptz, som: outra.som, ..self.clone() } == *outra
    }

    pub fn validar(&self) -> Result<(), String> {
        if self.nome.trim().is_empty() {
            return Err("Dê um nome à câmera.".into());
        }
        // Só rede local: a senha não deve sair de casa, e RTSP não é criptografado.
        if !(self.ip.is_private() || self.ip.is_loopback()) {
            return Err(format!("{}: use o IP da rede local (ex.: 192.168.1.50).", self.nome));
        }
        if self.usuario.trim().is_empty() {
            return Err(format!("{}: informe o usuário.", self.nome));
        }
        if self.porta == 0 {
            return Err(format!("{}: porta inválida.", self.nome));
        }
        Ok(())
    }

    /// Endereço RTSP. Na família Xiongmai a senha faz parte do caminho: nunca mostre nem registre este valor.
    pub fn endereco(&self, fluxo: Fluxo, senha: &str) -> Result<Url, String> {
        let base = format!("rtsp://{}:{}", self.ip, self.porta);
        let texto = match self.familia {
            Familia::Uniview => {
                let n = if fluxo == Fluxo::Principal { 1 } else { 2 };
                format!("{base}/media/video{n}")
            }
            Familia::Xiongmai => {
                let n = if fluxo == Fluxo::Principal { 0 } else { 1 };
                let u = utf8_percent_encode(&self.usuario, NON_ALPHANUMERIC);
                let s = utf8_percent_encode(senha, NON_ALPHANUMERIC);
                format!("{base}/user={u}&password={s}&channel=1&stream={n}.sdp?")
            }
            Familia::Ygtek => {
                let n = if fluxo == Fluxo::Principal { 0 } else { 1 };
                format!("{base}/profile{n}")
            }
        };
        Url::parse(&texto).map_err(|_| "endereço inválido".into())
    }
}
