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
    /// Qualquer outra marca: o endereço digitado no cadastro ou, sem ele, o que a câmera informa por ONVIF.
    Outra,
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
    /// Só em `Outra`: caminho do vídeo principal e do secundário, sem login. Vazio: pergunta à câmera.
    /// Quando o endereço leva a senha, aqui fica [`MARCA_SENHA`] no lugar dela.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub principal: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub secundario: String,
}

const MARCA_SENHA: &str = "{senha}";

/// Separa porta e caminho de um endereço digitado, descartando usuário e senha.
fn separar_endereco(texto: &str, ip: Ipv4Addr, senha: &str) -> Result<(Option<u16>, String), &'static str> {
    let mut t = texto.trim().to_string();
    if t.is_empty() {
        return Ok((None, t));
    }
    if t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("o endereço do vídeo não pode ter espaços.");
    }
    let mut porta = None;
    if t.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("rtsp://")) {
        t.drain(..7);
        // A senha digitada no endereço pode ter qualquer símbolo: o que vale é o que vem depois de `@IP`.
        if let Some(p) = t.rfind(&format!("@{ip}")) {
            t.drain(..=p);
        }
        let (servidor, caminho) = t.split_at(t.find(['/', '?']).unwrap_or(t.len()));
        let (host, p) = servidor.split_once(':').unwrap_or((servidor, "554"));
        if host != ip.to_string() {
            return Err("o endereço do vídeo precisa ter o mesmo IP da câmera.");
        }
        porta = Some(p.parse().map_err(|_| "a porta no endereço do vídeo é inválida.")?);
        t = caminho.to_string();
    } else if t.contains("://") {
        return Err("o endereço do vídeo precisa começar com rtsp://.");
    }
    if !t.starts_with('/') {
        t.insert(0, '/');
    }
    if !senha.is_empty() {
        for s in [senha.to_string(), utf8_percent_encode(senha, NON_ALPHANUMERIC).to_string()] {
            let (procura, fim) = (format!("={s}"), t.len());
            if let Some(p) = t.find(&procura).filter(|p| p + procura.len() == fim || matches!(t.as_bytes()[p + procura.len()], b'&' | b'/' | b'_')) {
                t.replace_range(p + 1..p + procura.len(), MARCA_SENHA);
            }
        }
    }
    // O cadastro fica num arquivo comum: nenhuma senha pode ir para ele.
    let minusculas = t.to_ascii_lowercase();
    let exposta = ["password=", "passwd=", "pass=", "pwd=", "senha="]
        .iter()
        .flat_map(|n| minusculas.match_indices(n).map(move |(p, _)| p + n.len()))
        .any(|p| !t[p..].is_empty() && !t[p..].starts_with(['&', '/']) && !t[p..].starts_with(MARCA_SENHA));
    if exposta {
        return Err("o endereço do vídeo contém uma senha diferente da informada no campo Senha.");
    }
    Ok((porta, t))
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

    /// Arruma os endereços digitados. A senha serve só para tirá-la deles.
    pub fn arrumar(&mut self, senha: &str) -> Result<(), String> {
        if self.familia != Familia::Outra {
            self.principal.clear();
            self.secundario.clear();
            return Ok(());
        }
        let erro = |e: &str| format!("{}: {e}", self.nome);
        let (p1, principal) = separar_endereco(&self.principal, self.ip, senha).map_err(erro)?;
        let (p2, secundario) = separar_endereco(&self.secundario, self.ip, senha).map_err(erro)?;
        if principal.is_empty() && !secundario.is_empty() {
            return Err(erro("informe também o endereço do vídeo principal."));
        }
        let porta = p1.unwrap_or(self.porta);
        if p2.is_some_and(|p| p != porta) {
            return Err(erro("os dois endereços de vídeo precisam usar a mesma porta."));
        }
        (self.porta, self.principal, self.secundario) = (porta, principal, secundario);
        Ok(())
    }

    /// Sem endereço conhecido: é preciso perguntar à câmera.
    pub fn sem_endereco(&self) -> bool {
        self.familia == Familia::Outra && self.principal.is_empty()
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
            Familia::Outra => {
                let c = if fluxo == Fluxo::Secundario && !self.secundario.is_empty() { &self.secundario } else { &self.principal };
                format!("{base}{}", c.replace(MARCA_SENHA, &utf8_percent_encode(senha, NON_ALPHANUMERIC).to_string()))
            }
        };
        Url::parse(&texto).map_err(|_| "endereço inválido".into())
    }
}
