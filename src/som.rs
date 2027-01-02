//! Som das câmeras nas gravações: o G.711 original, sem conversão, acertado pelo relógio do vídeo.
use retina::client::Stream;
use std::time::{Duration, Instant};

const JANELA: Duration = Duration::from_secs(10);
/// Diferença máxima, em segundos, entre os relógios informados pela câmera e a chegada dos dados. Além disso a informação é errada.
const MAX_DIFERENCA: f64 = 5.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Formato {
    pub lei_a: bool,
    pub taxa: u32,
    pub canais: u16,
}

impl Formato {
    /// `None` se a trilha não for G.711.
    pub fn da_trilha(s: &Stream) -> Option<Self> {
        let lei_a = match s.encoding_name() {
            "pcma" => true,
            "pcmu" => false,
            _ => return None,
        };
        let canais = s.channels().map_or(1, |c| c.get());
        // A taxa ocupa 16 bits no MP4.
        let taxa = Some(s.clock_rate_hz()).filter(|t| (1..=65_535).contains(t))?;
        (s.media() == "audio" && canais <= 2).then_some(Self { lei_a, taxa, canais })
    }

    pub fn codigo(&self) -> &'static [u8; 4] {
        if self.lei_a { b"alaw" } else { b"ulaw" }
    }

    pub fn silencio(&self) -> u8 {
        if self.lei_a { 0xd5 } else { 0xff }
    }
}

/// Diferença entre um relógio de referência e o da trilha, em segundos.
#[derive(Default)]
struct Relogio {
    /// Pelo relatório RTCP, que traz a hora da câmera.
    camera: Option<f64>,
    /// Pela chegada: o menor valor recente, porque a câmera pode despejar quadros antigos ao conectar.
    chegada: [Option<f64>; 2],
    virada: Option<Instant>,
}

impl Relogio {
    fn chegou(&mut self, agora: Instant, referencia: f64, midia: f64) {
        if self.virada.is_none_or(|v| agora - v >= JANELA) {
            self.virada = Some(agora);
            self.chegada = [None, self.chegada[0]];
        }
        let d = referencia - midia;
        self.chegada[0] = Some(self.chegada[0].map_or(d, |m| m.min(d)));
    }

    fn pela_chegada(&self) -> Option<f64> {
        self.chegada.into_iter().flatten().reduce(f64::min)
    }
}

/// Som e imagem chegam com relógios sem relação entre si; aqui se acha a diferença.
pub struct Sincronia {
    inicio: Instant,
    video: Relogio,
    som: Relogio,
}

impl Default for Sincronia {
    fn default() -> Self {
        Self { inicio: Instant::now(), video: Relogio::default(), som: Relogio::default() }
    }
}

impl Sincronia {
    fn relogio(&mut self, som: bool) -> &mut Relogio {
        if som { &mut self.som } else { &mut self.video }
    }

    /// Chegaram dados da trilha com este tempo de mídia, em segundos.
    pub fn chegou(&mut self, som: bool, midia: f64) {
        let (agora, inicio) = (Instant::now(), self.inicio);
        self.relogio(som).chegou(agora, (agora - inicio).as_secs_f64(), midia);
    }

    /// Relatório da câmera: a hora dela, em segundos, e o tempo de mídia correspondente.
    pub fn relatorio(&mut self, som: bool, hora: f64, midia: f64) {
        self.relogio(som).camera = Some(hora - midia);
    }

    /// Tempo do som no relógio do vídeo, em segundos.
    pub fn no_video(&self, midia: f64) -> Option<f64> {
        let chegada = self.som.pela_chegada()? - self.video.pela_chegada()?;
        let camera = self.som.camera.zip(self.video.camera).map(|(s, v)| s - v);
        Some(midia + camera.filter(|c| (c - chegada).abs() < MAX_DIFERENCA).unwrap_or(chegada))
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn sincronia() {
        let mut s = Sincronia::default();
        assert!(s.no_video(1.0).is_none());
        // Quadro antigo despejado ao conectar e, depois, um atual: vale o atual.
        s.chegou(false, 100.0);
        s.chegou(false, 102.0);
        s.chegou(true, 7.0);
        assert!((s.no_video(7.0).unwrap() - 102.0).abs() < 0.05);
        // A câmera informa que o vídeo está 1 s atrasado em relação ao som.
        s.relatorio(false, 5000.0, 103.0);
        s.relatorio(true, 5000.0, 7.0);
        assert!((s.no_video(7.0).unwrap() - 103.0).abs() < 1e-6);
        // Hora sem sentido: ignorada.
        s.relatorio(true, 0.0, 7.0);
        assert!((s.no_video(7.0).unwrap() - 102.0).abs() < 0.05);
    }
}
