//! Decide quando avisar que uma câmera caiu ou voltou. Quedas curtas, que o programa resolve sozinho, não geram
//! aviso, e as que acontecem juntas (rede, energia) viram um só.
use chrono::{DateTime, Local, TimeDelta};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Sem sinal por este tempo: a câmera está fora do ar.
const QUEDA: Duration = Duration::from_secs(60);
/// Sem sinal por este tempo: pode estar caindo. Maior que o intervalo entre dois testes da porta, com folga.
const SUSPEITA: Duration = Duration::from_secs(30);
/// Com sinal por este tempo: voltou. Maior que `SUSPEITA`, para um único sinal isolado não contar como volta.
const VOLTA: Duration = Duration::from_secs(40);
/// Câmera que cai de novo logo depois de voltar precisa ficar mais tempo no ar, para não avisar sem parar.
const VOLTA_INSTAVEL: Duration = Duration::from_secs(5 * 60);
const INSTAVEL: Duration = Duration::from_secs(30 * 60);
/// Quanto um aviso espera pelas outras câmeras na mesma situação, para saírem juntas.
const JUNTAR: Duration = Duration::from_secs(40);

/// Situação de uma câmera neste momento.
pub struct Leitura {
    pub id: u32,
    pub nome: String,
    /// Tempo desde o último sinal dela.
    pub silencio: Duration,
    /// A câmera recusou o login, e o programa parou de tentar.
    pub recusada: bool,
    /// Há gravação pedida para ela.
    pub gravacao: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aviso {
    pub queda: bool,
    pub titulo: String,
    pub texto: String,
}

#[derive(Default)]
struct Obs {
    /// Preenchido quando a queda foi avisada.
    fora: Option<DateTime<Local>>,
    no_ar: Option<Instant>,
    ultima_volta: Option<Instant>,
}

#[derive(Default)]
pub struct Vigia {
    obs: HashMap<u32, Obs>,
}

fn hora(d: DateTime<Local>, agora: DateTime<Local>) -> String {
    let formato = if agora - d < TimeDelta::hours(20) { "%H:%M" } else { "%d/%m, %H:%M" };
    d.format(formato).to_string()
}

fn juntar(nomes: &[&str]) -> String {
    match nomes {
        [] => String::new(),
        [um] => um.to_string(),
        [inicio @ .., ultimo] => format!("{} e {ultimo}", inicio.join(", ")),
    }
}

impl Vigia {
    /// Depois de uma suspensão do computador, o tempo parado não conta.
    pub fn recomecar(&mut self) {
        self.obs.values_mut().for_each(|o| o.no_ar = None);
    }

    /// Câmeras com queda já avisada e que ainda não voltaram.
    pub fn fora(&self, id: u32) -> bool {
        self.obs.get(&id).is_some_and(|o| o.fora.is_some())
    }

    pub fn avaliar(&mut self, agora: Instant, relogio: DateTime<Local>, leituras: &[Leitura]) -> Vec<Aviso> {
        self.obs.retain(|id, _| leituras.iter().any(|l| l.id == *id));
        for l in leituras {
            let o = self.obs.entry(l.id).or_default();
            o.no_ar = (l.silencio < SUSPEITA).then(|| o.no_ar.unwrap_or(agora));
        }
        [self.quedas(relogio, leituras), self.voltas(agora, relogio, leituras)].into_iter().flatten().collect()
    }

    fn quedas(&mut self, relogio: DateTime<Local>, leituras: &[Leitura]) -> Option<Aviso> {
        let no_ar: Vec<_> = leituras.iter().filter(|l| !self.fora(l.id)).collect();
        let (novas, outras): (Vec<&Leitura>, Vec<_>) = no_ar.into_iter().partition(|l| l.silencio >= QUEDA);
        let maior = novas.iter().map(|l| l.silencio).max()?;
        if outras.iter().any(|l| l.silencio >= SUSPEITA) && maior < QUEDA + JUNTAR {
            return None;
        }
        for l in &novas {
            self.obs.entry(l.id).or_default().fora = Some(relogio - TimeDelta::from_std(l.silencio).unwrap_or_default());
        }
        let desde = hora(relogio - TimeDelta::from_std(maior).unwrap_or_default(), relogio);
        let nomes: Vec<_> = novas.iter().map(|l| l.nome.as_str()).collect();
        let gravacao = match novas.iter().filter(|l| l.gravacao).count() {
            0 => "",
            _ if novas.len() == 1 => " A gravação dela está parada.",
            _ => " As gravações delas estão paradas.",
        };
        let (titulo, texto) = match novas.as_slice() {
            [l] if l.recusada => (format!("{} recusou o acesso", l.nome), format!("Sem imagem desde {desde}.{gravacao} Abra o programa e confira o usuário e a senha em Câmeras.")),
            [l] => (format!("{} está fora do ar", l.nome), format!("Sem sinal desde {desde}.{gravacao} O programa continua tentando e avisa quando ela voltar.")),
            _ if novas.len() == leituras.len() => (
                "Nenhuma câmera responde".into(),
                format!("Sem sinal desde {desde}.{gravacao} Pode ser a energia, o roteador ou a rede deste computador. O programa continua tentando."),
            ),
            _ => (format!("{} câmeras fora do ar", novas.len()), format!("Sem sinal desde {desde}: {}.{gravacao}", juntar(&nomes))),
        };
        Some(Aviso { queda: true, titulo, texto })
    }

    fn voltas(&mut self, agora: Instant, relogio: DateTime<Local>, leituras: &[Leitura]) -> Option<Aviso> {
        let (mut prontas, mut maior, mut esperar) = (vec![], Duration::ZERO, false);
        for l in leituras {
            let Some(Obs { fora: Some(_), no_ar: Some(t), ultima_volta }) = self.obs.get(&l.id) else { continue };
            let instavel = ultima_volta.is_some_and(|v| agora.saturating_duration_since(v) < INSTAVEL);
            let (preciso, tempo) = (if instavel { VOLTA_INSTAVEL } else { VOLTA }, agora.saturating_duration_since(*t));
            if tempo >= preciso {
                maior = maior.max(tempo - preciso);
                prontas.push((l, tempo));
            } else {
                esperar |= !instavel;
            }
        }
        if prontas.is_empty() || (esperar && maior < JUNTAR) {
            return None;
        }
        let mut periodo = String::new();
        for (l, tempo) in &prontas {
            let o = self.obs.entry(l.id).or_default();
            o.ultima_volta = Some(agora);
            if let Some(inicio) = o.fora.take() {
                let fim = relogio - TimeDelta::from_std(*tempo).unwrap_or_default();
                periodo = format!("Ficou fora do ar de {} a {}.", hora(inicio, relogio), hora(fim, relogio));
            }
        }
        let nomes: Vec<_> = prontas.iter().map(|(l, _)| l.nome.as_str()).collect();
        let (titulo, texto) = match nomes.as_slice() {
            [n] => (format!("{n} voltou"), periodo),
            _ if nomes.len() == leituras.len() => ("Todas as câmeras voltaram".into(), format!("{}.", juntar(&nomes))),
            _ => (format!("{} câmeras voltaram", nomes.len()), format!("{}.", juntar(&nomes))),
        };
        Some(Aviso { queda: false, titulo, texto })
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    /// Câmeras simuladas, com o tempo andando de 5 em 5 s, como no programa.
    struct Casa {
        vigia: Vigia,
        inicio: Instant,
        t: u64,
        ultimo: Vec<u64>,
    }

    impl Casa {
        fn nova(n: usize) -> Self {
            Self { vigia: Vigia::default(), inicio: Instant::now(), t: 0, ultimo: vec![0; n] }
        }
        /// Passa `s` segundos com estas câmeras no ar. Devolve (segundo, título) de cada aviso.
        fn passar(&mut self, s: u64, no_ar: &[usize]) -> Vec<(u64, String)> {
            let (mut v, fim) = (vec![], self.t + s);
            while self.t < fim {
                self.t += 5;
                no_ar.iter().for_each(|c| self.ultimo[*c] = self.t);
                let l: Vec<_> = (0..self.ultimo.len())
                    .map(|i| Leitura { id: i as u32, nome: format!("C{i}"), silencio: Duration::from_secs(self.t - self.ultimo[i]), recusada: false, gravacao: i == 0 })
                    .collect();
                let avisos = self.vigia.avaliar(self.inicio + Duration::from_secs(self.t), Local::now(), &l);
                v.extend(avisos.into_iter().map(|a| (self.t, a.titulo)));
            }
            v
        }
    }

    #[test]
    fn queda_curta_nao_avisa() {
        let mut c = Casa::nova(2);
        assert!(c.passar(100, &[0, 1]).is_empty());
        for _ in 0..5 {
            assert!(c.passar(55, &[1]).is_empty());
            assert!(c.passar(10, &[0, 1]).is_empty());
        }
    }

    #[test]
    fn queda_e_volta_avisam_uma_vez() {
        let mut c = Casa::nova(2);
        c.passar(100, &[0, 1]);
        assert_eq!(c.passar(3600, &[1]), [(160, "C0 está fora do ar".into())]);
        assert!(c.vigia.fora(0) && !c.vigia.fora(1));
        assert_eq!(c.passar(600, &[0, 1]), [(3745, "C0 voltou".into())]);
        assert!(!c.vigia.fora(0));
    }

    #[test]
    fn todas_juntas_viram_um_aviso() {
        let mut c = Casa::nova(4);
        c.passar(100, &[0, 1, 2, 3]);
        // Com a janela oculta, o último sinal de cada uma difere em até 25 s.
        c.ultimo = vec![100, 75, 85, 95];
        assert_eq!(c.passar(600, &[]), [(160, "Nenhuma câmera responde".into())]);
        // A reconexão também não acontece ao mesmo tempo.
        assert!(c.passar(30, &[0, 1]).is_empty());
        assert_eq!(c.passar(600, &[0, 1, 2, 3]), [(775, "Todas as câmeras voltaram".into())]);
    }

    #[test]
    fn duas_de_quatro() {
        let mut c = Casa::nova(4);
        c.passar(100, &[0, 1, 2, 3]);
        assert_eq!(c.passar(600, &[2, 3]), [(160, "2 câmeras fora do ar".into())]);
        assert_eq!(c.passar(600, &[0, 1, 2, 3]).len(), 1);
    }

    #[test]
    fn outra_caindo_nao_segura_o_aviso_para_sempre() {
        let mut c = Casa::nova(2);
        c.passar(100, &[0, 1]);
        let mut v = vec![];
        // A segunda fica oscilando: 35 s fora, 5 s no ar.
        for _ in 0..10 {
            v.extend(c.passar(35, &[]));
            v.extend(c.passar(5, &[1]));
        }
        assert!(v.len() == 1 && v[0].0 <= 200 && v[0].1 == "C0 está fora do ar", "{v:?}");
    }

    #[test]
    fn camera_instavel_nao_avisa_sem_parar() {
        let mut c = Casa::nova(2);
        c.passar(100, &[0, 1]);
        let mut n = 0;
        // Uma hora alternando 2 min fora e 2 min no ar.
        for _ in 0..15 {
            n += c.passar(120, &[1]).len() + c.passar(120, &[0, 1]).len();
        }
        assert!(n <= 6, "{n} avisos");
    }

    #[test]
    fn textos() {
        let (agora, relogio) = (Instant::now(), Local::now());
        let l = |recusada, gravacao| [Leitura { id: 1, nome: "Portão".into(), silencio: Duration::from_secs(61), recusada, gravacao }];
        let a = Vigia::default().avaliar(agora, relogio, &l(false, true)).remove(0);
        assert!(a.queda && a.texto.contains("gravação dela está parada"), "{a:?}");
        let a = Vigia::default().avaliar(agora, relogio, &l(true, false)).remove(0);
        assert!(a.titulo == "Portão recusou o acesso" && !a.texto.contains("gravação"), "{a:?}");
        assert_eq!(juntar(&["A", "B", "C"]), "A, B e C");
    }
}
