//! Movimento da câmera com parada garantida: ela só anda enquanto a tela confirma que o botão segue apertado.
use crate::config::{Camera, Familia};
use crate::dvrip::Dvrip;
use crate::onvif::{Alvo, Erro, Movimento, Onvif};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{timeout, Instant};

/// A tela confirma a cada 300 ms; sem confirmação por este tempo, para.
const SEM_CONFIRMACAO: Duration = Duration::from_millis(1000);
/// Um toque rápido ainda precisa mover alguma coisa.
const PASSO_MINIMO: Duration = Duration::from_millis(250);
/// Renova antes dos 10 s em que a câmera pararia sozinha.
const RENOVAR: Duration = Duration::from_secs(5);

/// Como falar com a câmera: o padrão ONVIF ou, na falta dele, o protocolo do VMS.
enum Controle {
    Onvif(Onvif, Alvo),
    Dvrip(Dvrip),
}

impl Controle {
    async fn mover(&mut self, m: Movimento) -> Result<(), Erro> {
        match self {
            Self::Onvif(o, a) => o.mover(a, m).await,
            Self::Dvrip(d) => d.mover(m).await,
        }
    }
    async fn parar(&mut self) -> Result<(), Erro> {
        match self {
            Self::Onvif(o, a) => o.parar(a).await,
            Self::Dvrip(d) => d.parar().await,
        }
    }
}

/// Resultado definitivo da consulta; falhas de rede não entram aqui e são tentadas de novo.
enum Consulta {
    Tem { move_se: bool, zoom: bool },
    Nao(&'static str),
}

pub struct Portas {
    pub onvif: Vec<u16>,
    pub dvrip: Option<u16>,
}

pub struct Ptz {
    cam: Camera,
    senha: String,
    portas: Portas,
    consulta: tokio::sync::Mutex<Option<Consulta>>,
    motor: Mutex<Option<mpsc::Sender<Movimento>>>,
    falha: Arc<Mutex<Option<&'static str>>>,
}

fn descrever(e: &Erro) -> &'static str {
    match e {
        Erro::Recusado => "A câmera recusou o login para o controle de movimento. O usuário pode não ter essa permissão.",
        Erro::SemResposta => "A câmera não respondeu ao controle de movimento.",
        Erro::Resposta => "A câmera não aceitou o comando de movimento.",
    }
}

impl Ptz {
    pub fn novo(cam: Camera, senha: String) -> Self {
        let portas = match cam.familia {
            Familia::Uniview => Portas { onvif: vec![80, 8899], dvrip: None },
            Familia::Ygtek => Portas { onvif: vec![], dvrip: None },
            Familia::Xiongmai => Portas { onvif: vec![8899], dvrip: Some(34567) },
        };
        Self::com_portas(cam, senha, portas)
    }

    pub fn com_portas(cam: Camera, senha: String, portas: Portas) -> Self {
        Self { cam, senha, portas, consulta: Default::default(), motor: Default::default(), falha: Default::default() }
    }

    async fn descobrir(&self) -> Result<Option<(Controle, bool, bool)>, Erro> {
        let mut onvif = Onvif::novo(self.cam.ip, &self.cam.usuario, &self.senha);
        let r = onvif.consultar(&self.portas.onvif).await;
        match (r, self.portas.dvrip) {
            (Ok(Some(a)), _) => {
                let (m, z) = (a.move_se, a.zoom);
                Ok(Some((Controle::Onvif(onvif, a), m, z)))
            }
            // Login recusado não é repetido por outro caminho.
            (Err(Erro::Recusado), _) => Err(Erro::Recusado),
            (_, Some(porta)) => {
                let mut d = Dvrip::novo((self.cam.ip, porta), &self.cam.usuario, &self.senha);
                d.conectar().await?;
                // Este protocolo não informa se há zoom; a câmera ignora o que não tem.
                Ok(Some((Controle::Dvrip(d), true, true)))
            }
            (r, None) => r.map(|_| None),
        }
    }

    /// Diz à tela quais controles mostrar. Pergunta à câmera uma vez só.
    pub async fn recursos(&self) -> Value {
        let mut c = self.consulta.lock().await;
        if self.portas.onvif.is_empty() && self.portas.dvrip.is_none() {
            return json!({ "move": false, "zoom": false, "motivo": "O programa ainda não move este tipo de câmera." });
        }
        if c.is_none() {
            *c = Some(match self.descobrir().await {
                Ok(Some((controle, move_se, zoom))) => {
                    let (tx, rx) = mpsc::channel(16);
                    *self.motor.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
                    tokio::spawn(motor(controle, rx, self.falha.clone()));
                    Consulta::Tem { move_se, zoom }
                }
                Ok(None) => Consulta::Nao("Esta câmera não informa controle de movimento."),
                Err(Erro::Recusado) => Consulta::Nao(descrever(&Erro::Recusado)),
                Err(e) => return json!({ "move": false, "zoom": false, "motivo": descrever(&e) }),
            });
        }
        match c.as_ref() {
            Some(Consulta::Tem { move_se, zoom }) => json!({ "move": move_se, "zoom": zoom }),
            Some(Consulta::Nao(m)) => json!({ "move": false, "zoom": false, "motivo": m }),
            None => Value::Null,
        }
    }

    /// Movimento zerado é parada. Devolve a falha do último comando, se houve.
    pub async fn mover(&self, m: Movimento) -> Result<(), &'static str> {
        let tx = self.motor.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or("Controle de movimento indisponível.")?;
        if m == Movimento::default() {
            // A parada nunca pode ser descartada.
            let _ = tx.send(m).await;
        } else {
            let _ = tx.try_send(m);
        }
        self.falha.lock().unwrap_or_else(|e| e.into_inner()).take().map_or(Ok(()), Err)
    }
}

/// Um comando por vez para a câmera. Termina, parando a câmera, quando o `Ptz` deixa de existir.
async fn motor(mut controle: Controle, mut rx: mpsc::Receiver<Movimento>, falha: Arc<Mutex<Option<&'static str>>>) {
    let parado = Movimento::default();
    let anotar = |r: Result<(), Erro>| {
        let ok = r.is_ok();
        if let Err(e) = r {
            *falha.lock().unwrap_or_else(|e| e.into_inner()) = Some(descrever(&e));
        }
        ok
    };
    while let Some(mut atual) = rx.recv().await {
        if atual == parado {
            continue;
        }
        let inicio = Instant::now();
        let mut enviado = Instant::now();
        let mut andando = anotar(controle.mover(atual).await);
        while andando {
            match timeout(SEM_CONFIRMACAO, rx.recv()).await {
                Ok(Some(m)) if m != parado => {
                    if m != atual || enviado.elapsed() > RENOVAR {
                        atual = m;
                        enviado = Instant::now();
                        andando = anotar(controle.mover(atual).await);
                    }
                }
                _ => break,
            }
        }
        tokio::time::sleep_until(inicio + PASSO_MINIMO).await;
        // Mesmo se o comando falhou: a câmera pode tê-lo executado e a resposta ter se perdido.
        for _ in 0..3 {
            match controle.parar().await {
                Ok(()) | Err(Erro::Recusado) => break,
                Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
    }
}
