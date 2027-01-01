//! Escritor de MP4 em fragmentos: cada trecho já gravado continua legível se o programa fechar ou faltar energia.
use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};

/// Relógio do vídeo em RTP.
const ESCALA: u32 = 90_000;
/// Sem quadro-chave por este tempo, grava o trecho assim mesmo, para não perder muito numa queda.
const MAX_TRECHO: u64 = 5 * ESCALA as u64;
const DURACAO_PADRAO: u32 = ESCALA / 25;

struct Quadro {
    instante: i64,
    tamanho: u32,
    chave: bool,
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

fn cabecalho(descricao: &[u8], largura: u16, altura: u16) -> Vec<u8> {
    const MATRIZ: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];
    let mvhd = caixa(b"mvhd", &[&n32(&[0, 0, 0, ESCALA, 0, 0x10000, 0x0100_0000, 0, 0]), &n32(&MATRIZ), &[0; 24], &n32(&[2])]);
    let tkhd = caixa(b"tkhd", &[&n32(&[3, 0, 0, 1, 0, 0, 0, 0, 0, 0]), &n32(&MATRIZ), &n32(&[u32::from(largura) << 16, u32::from(altura) << 16])]);
    let mdhd = caixa(b"mdhd", &[&n32(&[0, 0, 0, ESCALA, 0, 0x55c4_0000])]);
    let hdlr = caixa(b"hdlr", &[&[0; 8], b"vide", &[0; 12], b"Video\0"]);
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
    let minf = caixa(b"minf", &[&caixa(b"vmhd", &[&n32(&[1, 0, 0])]), &dinf, &stbl]);
    let trak = caixa(b"trak", &[&tkhd, &caixa(b"mdia", &[&mdhd, &hdlr, &minf])]);
    let mvex = caixa(b"mvex", &[&caixa(b"mehd", &[&[0; 8]]), &caixa(b"trex", &[&n32(&[0, 1, 1, 0, 0, 0])])]);
    let mut b = caixa(b"ftyp", &[b"iso5", &n32(&[0x200]), b"iso5iso6mp41"]);
    b.extend(caixa(b"moov", &[&mvhd, &trak, &mvex]));
    b
}

impl Mp4 {
    /// `descricao`: a entrada `avc1` ou `hvc1` completa.
    pub fn novo(mut arq: File, descricao: &[u8], largura: u16, altura: u16) -> io::Result<Self> {
        let cab = cabecalho(descricao, largura, altura);
        arq.write_all(&cab)?;
        let depois = |tipo: &[u8; 4], n: usize| cab.windows(4).rposition(|w| w == tipo).map_or(0, |p| (p + 4 + n) as u64);
        let posicoes_duracao = [depois(b"mvhd", 16), depois(b"mehd", 4)];
        Ok(Self { arq, sequencia: 0, gravado: 0, ultima_duracao: DURACAO_PADRAO, quadros: vec![], dados: vec![], posicoes_duracao })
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

    fn descarregar(&mut self, proximo: Option<i64>) -> io::Result<()> {
        if self.quadros.is_empty() {
            return Ok(());
        }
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
        let moof = |posicao: u32| {
            let tfdt = caixa(b"tfdt", &[&n32(&[0x0100_0000]), &base.to_be_bytes()]);
            let trun = caixa(b"trun", &[&n32(&[0x701, self.quadros.len() as u32, posicao]), &amostras]);
            let traf = caixa(b"traf", &[&caixa(b"tfhd", &[&n32(&[0x02_0000, 1])]), &tfdt, &trun]);
            caixa(b"moof", &[&caixa(b"mfhd", &[&n32(&[0, self.sequencia])]), &traf])
        };
        let mut b = moof(moof(0).len() as u32 + 8);
        b.extend_from_slice(&(self.dados.len() as u32 + 8).to_be_bytes());
        b.extend_from_slice(b"mdat");
        // Uma escrita só: numa queda, sobra no máximo um trecho incompleto no fim.
        b.append(&mut self.dados);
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
