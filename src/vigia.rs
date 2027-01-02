//! Decide quando avisar que uma câmera caiu ou voltou. Quedas curtas, que o programa resolve sozinho, não geram
//! aviso, e as que acontecem juntas (rede, energia) viram um só.
use chrono::{DateTime, Local, TimeDelta};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Sem sinal por este tempo: a câmera está fora do ar. Uma reconexão normal leva até uns 13 s (10 s para notar que o
/// vídeo parou, mais a espera e o novo login); menos de 15 s daria avisos falsos.
const QUEDA: Duration = Duration::from_secs(20);
/// Sem sinal por este tempo: pode estar caindo. Maior que o intervalo entre dois testes da porta, com folga.
const SUSPEITA: Duration = Duration::from_secs(10);
/// Voltou quando há sinais separados por pelo menos este tempo: um só, isolado, não conta.
const VOLTA: Duration = Duration::from_secs(4);
/// Depois de `VOLTAS_SEGUIDAS` voltas em `INSTAVEL`, a câmera precisa ficar mais tempo no ar, para não avisar sem parar.
const VOLTA_INSTAVEL: Duration = Duration::from_secs(5 * 60);
const INSTAVEL: Duration = Duration::from_secs(30 * 60);
const VOLTAS_SEGUIDAS: usize = 2;
/// Quanto um aviso espera pelas outras câmeras na mesma situação, para saírem juntas.
const JUNTAR_QUEDAS: Duration = Duration::from_secs(10);
const JUNTAR_VOLTAS: Duration = Duration::from_secs(6);
/// Ao abrir o programa e ao sair da suspensão, a rede do computador pode demorar a ficar pronta.
const CALMA: Duration = Duration::from_secs(40);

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
    /// Quais caíram no mesmo aviso: a volta delas também sai junta.
    grupo: u32,
    /// Primeiro sinal desde que voltou a responder.
    no_ar: Option<Instant>,
    voltas: Vec<Instant>,
}

#[derive(Default)]
pub struct Vigia {
    obs: HashMap<u32, Obs>,
    grupos: u32,
    inicio: Option<Instant>,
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
        self.inicio = None;
        self.obs.values_mut().for_each(|o| o.no_ar = None);
    }

    /// Câmeras com queda já avisada e que ainda não voltaram.
    pub fn fora(&self, id: u32) -> bool {
        self.obs.get(&id).is_some_and(|o| o.fora.is_some())
    }

    pub fn avaliar(&mut self, agora: Instant, relogio: DateTime<Local>, leituras: &[Leitura]) -> Vec<Aviso> {
        let inicio = *self.inicio.get_or_insert(agora);
        self.obs.retain(|id, _| leituras.iter().any(|l| l.id == *id));
        for l in leituras {
            let o = self.obs.entry(l.id).or_default();
            o.no_ar = (l.silencio < SUSPEITA).then(|| o.no_ar.unwrap_or_else(|| agora.checked_sub(l.silencio).unwrap_or(agora)));
            o.voltas.retain(|v| agora.saturating_duration_since(*v) < INSTAVEL);
        }
        let quedas = if agora.saturating_duration_since(inicio) < CALMA { None } else { self.quedas(relogio, leituras) };
        [quedas, self.voltas(agora, relogio, leituras)].into_iter().flatten().collect()
    }

    fn quedas(&mut self, relogio: DateTime<Local>, leituras: &[Leitura]) -> Option<Aviso> {
        let no_ar: Vec<_> = leituras.iter().filter(|l| !self.fora(l.id)).collect();
        let (novas, outras): (Vec<&Leitura>, Vec<_>) = no_ar.into_iter().partition(|l| l.silencio >= QUEDA);
        let maior = novas.iter().map(|l| l.silencio).max()?;
        if outras.iter().any(|l| l.silencio >= SUSPEITA) && maior < QUEDA + JUNTAR_QUEDAS {
            return None;
        }
        self.grupos += 1;
        for l in &novas {
            let o = self.obs.entry(l.id).or_default();
            o.grupo = self.grupos;
            o.fora = Some(relogio - TimeDelta::from_std(l.silencio).unwrap_or_default());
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
        let (mut prontas, mut faltam, mut maior) = (vec![], vec![], Duration::ZERO);
        for l in leituras {
            let Some(o) = self.obs.get(&l.id).filter(|o| o.fora.is_some()) else { continue };
            let instavel = o.voltas.len() >= VOLTAS_SEGUIDAS;
            let preciso = if instavel { VOLTA_INSTAVEL } else { VOLTA };
            // Do primeiro ao último sinal.
            let tempo = o.no_ar.map_or(Duration::ZERO, |t| agora.saturating_duration_since(t));
            let visto = tempo.saturating_sub(l.silencio);
            if visto >= preciso {
                maior = maior.max(visto - preciso);
                prontas.push((l, tempo, o.grupo));
            } else if !instavel {
                faltam.push((o.grupo, o.no_ar.is_some()));
            }
        }
        // Espera as que já estão voltando e as que caíram junto com as que voltaram.
        let esperar = faltam.iter().any(|(grupo, voltando)| *voltando || prontas.iter().any(|p| p.2 == *grupo));
        if prontas.is_empty() || (esperar && maior < JUNTAR_VOLTAS) {
            return None;
        }
        let mut periodo = String::new();
        for (l, tempo, _) in &prontas {
            let o = self.obs.entry(l.id).or_default();
            o.voltas.push(agora);
            if let Some(inicio) = o.fora.take() {
                let fim = relogio - TimeDelta::from_std(*tempo).unwrap_or_default();
                periodo = format!("Ficou fora do ar de {} a {}.", hora(inicio, relogio), hora(fim, relogio));
            }
        }
        let nomes: Vec<_> = prontas.iter().map(|(l, ..)| l.nome.as_str()).collect();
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

    /// Câmeras simuladas, com o tempo andando de segundo em segundo, como no programa.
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
                self.t += 1;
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

    fn aviso(t: u64, titulo: &str) -> Vec<(u64, String)> {
        vec![(t, titulo.into())]
    }

    #[test]
    fn queda_curta_nao_avisa() {
        let mut c = Casa::nova(2);
        assert!(c.passar(100, &[0, 1]).is_empty());
        for _ in 0..20 {
            assert!(c.passar(19, &[1]).is_empty());
            assert!(c.passar(1, &[0, 1]).is_empty());
        }
    }

    #[test]
    fn queda_em_20_s_e_volta_em_poucos_segundos() {
        let mut c = Casa::nova(2);
        c.passar(100, &[0, 1]);
        assert_eq!(c.passar(3600, &[1]), aviso(120, "C0 está fora do ar"));
        assert!(c.vigia.fora(0) && !c.vigia.fora(1));
        assert_eq!(c.passar(600, &[0, 1]), aviso(3705, "C0 voltou"));
        assert!(!c.vigia.fora(0));
    }

    #[test]
    fn um_sinal_isolado_nao_e_volta() {
        let mut c = Casa::nova(2);
        c.passar(100, &[0, 1]);
        c.passar(100, &[1]);
        assert!(c.passar(1, &[0, 1]).is_empty() && c.passar(60, &[1]).is_empty());
    }

    #[test]
    fn rede_lenta_ao_abrir_nao_e_queda() {
        let mut c = Casa::nova(2);
        assert!(c.passar(35, &[]).is_empty());
        assert!(c.passar(60, &[0, 1]).is_empty());
        let mut c = Casa::nova(2);
        assert_eq!(c.passar(600, &[1]), aviso(41, "C0 está fora do ar"));
    }

    #[test]
    fn todas_juntas_viram_um_aviso() {
        let mut c = Casa::nova(4);
        c.passar(100, &[0, 1, 2, 3]);
        // Com a janela oculta, o último sinal de cada uma difere em até 6 s.
        c.ultimo = vec![100, 94, 96, 98];
        assert_eq!(c.passar(600, &[]), aviso(120, "Nenhuma câmera responde"));
        // A reconexão também não acontece ao mesmo tempo.
        assert!(c.passar(5, &[0]).is_empty());
        assert_eq!(c.passar(600, &[0, 1, 2, 3]), aviso(710, "Todas as câmeras voltaram"));
    }

    #[test]
    fn quem_voltou_nao_espera_para_sempre_por_quem_caiu_junto() {
        let mut c = Casa::nova(4);
        c.passar(100, &[0, 1, 2, 3]);
        assert_eq!(c.passar(600, &[2, 3]), aviso(120, "2 câmeras fora do ar"));
        assert_eq!(c.passar(600, &[0, 2, 3]), aviso(711, "C0 voltou"));
        assert_eq!(c.passar(600, &[0, 1, 2, 3]), aviso(1305, "C1 voltou"));
    }

    #[test]
    fn outra_caindo_nao_segura_o_aviso_para_sempre() {
        let mut c = Casa::nova(2);
        c.passar(100, &[0, 1]);
        let mut v = vec![];
        // A segunda fica oscilando: 15 s fora, 1 s no ar.
        for _ in 0..10 {
            v.extend(c.passar(15, &[]));
            v.extend(c.passar(1, &[1]));
        }
        assert!(v.len() == 1 && v[0].0 <= 130 && v[0].1 == "C0 está fora do ar", "{v:?}");
    }

    #[test]
    fn camera_instavel_nao_avisa_sem_parar() {
        let mut c = Casa::nova(2);
        c.passar(100, &[0, 1]);
        let mut n = 0;
        // Uma hora alternando 1 min fora e 1 min no ar.
        for _ in 0..30 {
            n += c.passar(60, &[1]).len() + c.passar(60, &[0, 1]).len();
        }
        assert!((5..=10).contains(&n), "{n} avisos");
    }

    #[test]
    fn textos() {
        let (agora, relogio) = (Instant::now(), Local::now());
        let l = |recusada, gravacao| [Leitura { id: 1, nome: "Portão".into(), silencio: Duration::from_secs(61), recusada, gravacao }];
        // Programa aberto há um minuto.
        let aberto = || Vigia { inicio: agora.checked_sub(Duration::from_secs(60)), ..Default::default() };
        let a = aberto().avaliar(agora, relogio, &l(false, true)).remove(0);
        assert!(a.queda && a.texto.contains("gravação dela está parada"), "{a:?}");
        let a = aberto().avaliar(agora, relogio, &l(true, false)).remove(0);
        assert!(a.titulo == "Portão recusou o acesso" && !a.texto.contains("gravação"), "{a:?}");
        assert_eq!(juntar(&["A", "B", "C"]), "A, B e C");
    }
}
