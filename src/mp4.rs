//! Escritor de MP4 em fragmentos: cada trecho já gravado continua legível se o programa fechar ou faltar energia.
use std::fs::File;
use crate::som;
use std::io::{self, Seek, SeekFrom, Write};

/// Relógio do vídeo em RTP.
const ESCALA: u32 = 90_000;
/// Sem quadro-chave por este tempo, grava o trecho assim mesmo, para não perder muito numa queda.
const MAX_TRECHO: u64 = 5 * ESCALA as u64;
const DURACAO_PADRAO: u32 = ESCALA / 25;
/// Em segundos: um salto maior é defeito do relógio da câmera.
const MAX_SILENCIO: i64 = 15;

struct Quadro {
    instante: i64,
    tamanho: u32,
    chave: bool,
}

/// Trilha de som: o mesmo G.711 que a câmera envia, uma amostra por byte em cada canal.
struct Som {
    formato: som::Formato,
    /// Amostras já no arquivo. A trilha é contínua: o que falta vira silêncio.
    gravado: u64,
    /// O que chegou desde o último trecho: instante no relógio do vídeo e dados.
    espera: Vec<(i64, Vec<u8>)>,
}

impl Som {
    /// O som que cabe no trecho de vídeo que vai de `inicio` a `fim` (`instante`: o do primeiro quadro; `base`: a posição dele no arquivo).
    fn trecho(&mut self, instante: i64, fim: i64, base: u64) -> Vec<u8> {
        let (taxa, quadro) = (i64::from(self.formato.taxa), usize::from(self.formato.canais));
        let tolerancia = taxa * 12 / 100;
        let mut b = Vec::new();
        for (t, dados) in std::mem::take(&mut self.espera) {
            if t >= fim {
                self.espera.push((t, dados));
                continue;
            }
            let alvo = (base as i64 + t.saturating_sub(instante)).saturating_mul(taxa) / i64::from(ESCALA);
            let desvio = alvo - self.gravado as i64;
            let mut pular = 0;
            // Só corrige desvios perceptíveis: a variação normal da rede não pode picotar o som.
            if desvio > tolerancia {
                let n = desvio.min(taxa * MAX_SILENCIO);
                b.resize(b.len() + n as usize * quadro, self.formato.silencio());
                self.gravado += n as u64;
            } else if desvio < -tolerancia {
                pular = (desvio.unsigned_abs() as usize).saturating_mul(quadro).min(dados.len());
            }
            let util = &dados[pular..dados.len() - (dados.len() - pular) % quadro];
            b.extend_from_slice(util);
            self.gravado += (util.len() / quadro) as u64;
        }
        b
    }
}

pub struct Mp4 {
    arq: File,
    sequencia: u32,
    /// Duração do que já está no arquivo.
    gravado: u64,
    ultima_duracao: u32,
    quadros: Vec<Quadro>,
    dados: Vec<u8>,
    posicoes_duracao: [u64; 2],
    som: Option<Som>,
}

fn caixa(tipo: &[u8; 4], corpo: &[&[u8]]) -> Vec<u8> {
    let n = 8 + corpo.iter().map(|c| c.len()).sum::<usize>();
    let mut b = Vec::with_capacity(n);
    b.extend_from_slice(&(n as u32).to_be_bytes());
    b.extend_from_slice(tipo);
    corpo.iter().for_each(|c| b.extend_from_slice(c));
    b
}

fn n32(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|n| n.to_be_bytes()).collect()
}

const MATRIZ: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

/// Conteúdo de uma trilha; `tipo` é `vide` ou `soun`, e `cab`, a caixa `vmhd` ou `smhd`.
fn midia(escala: u32, tipo: &[u8; 4], cab: &[u8], descricao: &[u8]) -> Vec<u8> {
    let mdhd = caixa(b"mdhd", &[&n32(&[0, 0, 0, escala, 0, 0x55c4_0000])]);
    let nome: &[u8] = if tipo == b"vide" { b"Video\0" } else { b"Som\0" };
    let hdlr = caixa(b"hdlr", &[&[0; 8], tipo, &[0; 12], nome]);
    let dinf = caixa(b"dinf", &[&caixa(b"dref", &[&n32(&[0, 1]), &caixa(b"url ", &[&n32(&[1])])])]);
    let stbl = caixa(
        b"stbl",
        &[
            &caixa(b"stsd", &[&n32(&[0, 1]), descricao]),
            &caixa(b"stts", &[&[0; 8]]),
            &caixa(b"stsc", &[&[0; 8]]),
            &caixa(b"stsz", &[&[0; 12]]),
            &caixa(b"stco", &[&[0; 8]]),
        ],
    );
    caixa(b"mdia", &[&mdhd, &hdlr, &caixa(b"minf", &[cab, &dinf, &stbl])])
}

fn trilha_som(f: &som::Formato) -> Vec<u8> {
    let c = [0, f.canais as u8];
    let descricao = caixa(f.codigo(), &[&n32(&[0, 1, 0, 0]), &c, &[0, 16, 0, 0, 0, 0], &n32(&[f.taxa << 16])]);
    // Volume 1,0 e grupo alternativo 1.
    let tkhd = caixa(b"tkhd", &[&n32(&[3, 0, 0, 2, 0, 0, 0, 0, 1, 0x0100_0000]), &n32(&MATRIZ), &[0; 8]]);
    caixa(b"trak", &[&tkhd, &midia(f.taxa, b"soun", &caixa(b"smhd", &[&[0; 8]]), &descricao)])
}

fn cabecalho(descricao: &[u8], largura: u16, altura: u16, som: Option<&som::Formato>) -> Vec<u8> {
    let mvhd = caixa(b"mvhd", &[&n32(&[0, 0, 0, ESCALA, 0, 0x10000, 0x0100_0000, 0, 0]), &n32(&MATRIZ), &[0; 24], &n32(&[2 + u32::from(som.is_some())])]);
    let tkhd = caixa(b"tkhd", &[&n32(&[3, 0, 0, 1, 0, 0, 0, 0, 0, 0]), &n32(&MATRIZ), &n32(&[u32::from(largura) << 16, u32::from(altura) << 16])]);
    let trak = caixa(b"trak", &[&tkhd, &midia(ESCALA, b"vide", &caixa(b"vmhd", &[&n32(&[1, 0, 0])]), descricao)]);
    let trex = |n: u32| caixa(b"trex", &[&n32(&[0, n, 1, 0, 0, 0])]);
    let (trak2, trex2) = som.map(|f| (trilha_som(f), trex(2))).unwrap_or_default();
    let mvex = caixa(b"mvex", &[&caixa(b"mehd", &[&[0; 8]]), &trex(1), &trex2]);
    let mut b = caixa(b"ftyp", &[b"iso5", &n32(&[0x200]), b"iso5iso6mp41"]);
    b.extend(caixa(b"moov", &[&mvhd, &trak, &trak2, &mvex]));
    b
}

impl Mp4 {
    /// `descricao`: a entrada `avc1` ou `hvc1` completa.
    pub fn novo(mut arq: File, descricao: &[u8], largura: u16, altura: u16, som: Option<&som::Formato>) -> io::Result<Self> {
        let cab = cabecalho(descricao, largura, altura, som);
        arq.write_all(&cab)?;
        let depois = |tipo: &[u8; 4], n: usize| cab.windows(4).rposition(|w| w == tipo).map_or(0, |p| (p + 4 + n) as u64);
        let posicoes_duracao = [depois(b"mvhd", 16), depois(b"mehd", 4)];
        Ok(Self { arq, sequencia: 0, gravado: 0, ultima_duracao: DURACAO_PADRAO, quadros: vec![], dados: vec![], posicoes_duracao, som: som.map(|f| Som { formato: f.clone(), gravado: 0, espera: vec![] }) })
    }

    /// `instante` no relógio de 90 kHz; só as diferenças importam.
    pub fn quadro(&mut self, instante: i64, chave: bool, dados: &[u8]) -> io::Result<()> {
        if self.quadros.first().is_some_and(|p| chave || instante.saturating_sub(p.instante) > MAX_TRECHO as i64) {
            self.descarregar(Some(instante))?;
        }
        self.quadros.push(Quadro { instante, tamanho: dados.len() as u32, chave });
        self.dados.extend_from_slice(dados);
        Ok(())
    }

    /// Som da câmera; `instante` no mesmo relógio do vídeo. Vai para o arquivo junto com o próximo trecho.
    pub fn som(&mut self, instante: i64, dados: &[u8]) {
        if let Some(s) = &mut self.som {
            s.espera.push((instante, dados.to_vec()));
        }
    }

    fn descarregar(&mut self, proximo: Option<i64>) -> io::Result<()> {
        let Some(inicio) = self.quadros.first().map(|q| q.instante) else { return Ok(()) };
        let base = self.gravado;
        let mut amostras = Vec::with_capacity(self.quadros.len() * 12);
        for (i, q) in self.quadros.iter().enumerate() {
            // Relógio da câmera parado, voltando ou saltando: repete a duração anterior.
            let d = self.quadros.get(i + 1).map(|p| p.instante).or(proximo).map(|p| p.saturating_sub(q.instante));
            if let Some(d) = d.and_then(|d| u32::try_from(d).ok()).filter(|d| (1..=10 * ESCALA).contains(d)) {
                self.ultima_duracao = d;
            }
            self.gravado += u64::from(self.ultima_duracao);
            amostras.extend(n32(&[self.ultima_duracao, q.tamanho, if q.chave { 0x0200_0000 } else { 0x0101_0000 }]));
        }
        self.sequencia += 1;
        let fim = proximo.unwrap_or(inicio.saturating_add((self.gravado - base) as i64));
        let (som, som_base, canais) = match &mut self.som {
            Some(s) => {
                let antes = s.gravado;
                (s.trecho(inicio, fim, base), antes, u32::from(s.formato.canais))
            }
            None => (vec![], 0, 1),
        };
        let video = self.dados.len() as u32;
        let moof = |posicao: u32| {
            let tfdt = caixa(b"tfdt", &[&n32(&[0x0100_0000]), &base.to_be_bytes()]);
            let trun = caixa(b"trun", &[&n32(&[0x701, self.quadros.len() as u32, posicao]), &amostras]);
            let traf = caixa(b"traf", &[&caixa(b"tfhd", &[&n32(&[0x02_0000, 1])]), &tfdt, &trun]);
            let mut traf2 = vec![];
            if !som.is_empty() {
                let tfdt = caixa(b"tfdt", &[&n32(&[0x0100_0000]), &som_base.to_be_bytes()]);
                // Todas as amostras iguais: duração 1 e um byte por canal.
                let tfhd = caixa(b"tfhd", &[&n32(&[0x02_0018, 2, 1, canais])]);
                traf2 = caixa(b"traf", &[&tfhd, &tfdt, &caixa(b"trun", &[&n32(&[1, som.len() as u32 / canais, posicao + video])])]);
            }
            caixa(b"moof", &[&caixa(b"mfhd", &[&n32(&[0, self.sequencia])]), &traf, &traf2])
        };
        let mut b = moof(moof(0).len() as u32 + 8);
        b.extend_from_slice(&(video + som.len() as u32 + 8).to_be_bytes());
        b.extend_from_slice(b"mdat");
        // Uma escrita só: numa queda, sobra no máximo um trecho incompleto no fim.
        b.append(&mut self.dados);
        b.extend_from_slice(&som);
        self.quadros.clear();
        self.arq.write_all(&b)
    }

    /// Grava o que falta e anota a duração total, para o reprodutor mostrar a barra de tempo.
    pub fn terminar(mut self) -> io::Result<()> {
        self.descarregar(None)?;
        for p in self.posicoes_duracao {
            self.arq.seek(SeekFrom::Start(p))?;
            self.arq.write_all(&u32::try_from(self.gravado).unwrap_or(0).to_be_bytes())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn som() -> Som {
        Som { formato: som::Formato { lei_a: true, taxa: 8000, canais: 1 }, gravado: 0, espera: vec![] }
    }

    #[test]
    fn som_segue_o_relogio_do_video() {
        let s0 = 1_000_000;
        let ms = |n: i64| s0 + n * 90;
        let mut s = som();
        // Começa 500 ms depois da imagem: silêncio antes. Uma variação de 50 ms na chegada não abre buraco.
        s.espera = vec![(ms(500), vec![1; 800]), (ms(650), vec![2; 800]), (ms(1000), vec![3; 800])];
        let b = s.trecho(s0, ms(1000), 0);
        assert!(b == [vec![0xd5; 4000], vec![1; 800], vec![2; 800]].concat());
        // O que é do trecho seguinte esperou por ele. Duas faltas de 300 ms viram silêncio; 200 ms repetidos são cortados.
        s.espera.push((ms(1400), vec![4; 800]));
        s.espera.push((ms(1300), vec![[5; 800], [6; 800], [7; 800]].concat()));
        let b = s.trecho(ms(1000), ms(2000), 90_000);
        assert!(b == [vec![0xd5; 2400], vec![3; 800], vec![0xd5; 2400], vec![4; 800], vec![7; 800]].concat());
        assert_eq!(s.gravado, 12_800);
    }

    #[test]
    fn relogio_com_defeito_nao_enche_o_disco() {
        let mut s = som();
        s.espera = vec![(-1 << 62, vec![1; 80]), (i64::MAX - 1, vec![2; 80])];
        assert!(s.trecho(0, i64::MAX, 0).len() <= 80 + 15 * 8000);
    }
}
