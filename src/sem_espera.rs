//! Tira do cabeçalho H.265 a permissão para quadros fora de ordem.
//!
//! O decodificador segura tantos quadros quanto a câmera declara em `sps_max_num_reorder_pics`. Câmeras ao vivo
//! não usam quadros B, mas algumas declaram um valor alto mesmo assim, e cada quadro retido vira atraso.

struct Leitor<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Leitor<'_> {
    fn bit(&mut self) -> Option<bool> {
        let v = self.b.get(self.pos / 8)? >> (7 - self.pos % 8) & 1;
        self.pos += 1;
        Some(v == 1)
    }
    fn bits(&mut self, n: u32) -> Option<u32> {
        (0..n).try_fold(0, |v, _| Some(v << 1 | u32::from(self.bit()?)))
    }
    /// Exp-Golomb sem sinal.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.bit()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.bits(zeros)?)
    }
}

#[derive(Default)]
struct Escritor {
    b: Vec<u8>,
    n: usize,
}

impl Escritor {
    fn bit(&mut self, v: bool) {
        if self.n.is_multiple_of(8) {
            self.b.push(0);
        }
        if v {
            *self.b.last_mut().expect("byte criado acima") |= 0x80 >> (self.n % 8);
        }
        self.n += 1;
    }
    fn ue(&mut self, v: u32) {
        let v = u64::from(v) + 1;
        let bits = 64 - v.leading_zeros();
        for _ in 1..bits {
            self.bit(false);
        }
        for i in (0..bits).rev() {
            self.bit(v >> i & 1 == 1);
        }
    }
}

/// Devolve o SPS sem reordenação e o valor que a câmera declarava. `None` se não conseguir entender o SPS.
fn sps(nal: &[u8]) -> Option<(Vec<u8>, u32)> {
    let cru = desproteger(nal);
    let mut r = Leitor { b: &cru, pos: 16 };
    r.bits(4)?;
    let camadas = r.bits(3)?;
    r.bit()?;
    // profile_tier_level: 88 bits gerais, 8 de nível e, se houver, as subcamadas.
    r.pos += 96;
    let mut sub = Vec::new();
    for _ in 0..camadas {
        sub.push((r.bit()?, r.bit()?));
    }
    if camadas > 0 {
        r.pos += 2 * (8 - camadas as usize);
    }
    for (perfil, nivel) in sub {
        r.pos += if perfil { 88 } else { 0 } + if nivel { 8 } else { 0 };
    }
    r.ue()?;
    if r.ue()? == 3 {
        r.bit()?;
    }
    r.ue()?;
    r.ue()?;
    if r.bit()? {
        for _ in 0..4 {
            r.ue()?;
        }
    }
    r.ue()?;
    r.ue()?;
    r.ue()?;
    let todas = r.bit()?;
    let mut w = Escritor::default();
    let mut copia = Leitor { b: &cru, pos: 0 };
    while copia.pos < r.pos {
        w.bit(copia.bit()?);
    }
    let mut maior = 0;
    for _ in 0..if todas { camadas + 1 } else { 1 } {
        w.ue(r.ue()?); // sps_max_dec_pic_buffering_minus1
        maior = maior.max(r.ue()?);
        r.ue()?;
        w.ue(0); // sps_max_num_reorder_pics
        w.ue(0); // sps_max_latency_increase_plus1
    }
    // O resto vai até o bit de parada, o último 1 do SPS.
    let ultimo = cru.iter().rposition(|x| *x != 0)?;
    let fim = ultimo * 8 + 8 - cru[ultimo].trailing_zeros() as usize;
    if r.pos >= fim {
        return None;
    }
    while r.pos < fim {
        w.bit(r.bit()?);
    }
    Some((proteger(&w.b), maior))
}

fn desproteger(nal: &[u8]) -> Vec<u8> {
    let (mut out, mut zeros) = (Vec::with_capacity(nal.len()), 0);
    for &x in nal {
        if zeros >= 2 && x == 3 {
            zeros = 0;
            continue;
        }
        zeros = if x == 0 { zeros + 1 } else { 0 };
        out.push(x);
    }
    out
}

fn proteger(cru: &[u8]) -> Vec<u8> {
    let (mut out, mut zeros) = (Vec::with_capacity(cru.len() + 4), 0);
    for &x in cru {
        if zeros >= 2 && x <= 3 {
            out.push(3);
            zeros = 0;
        }
        zeros = if x == 0 { zeros + 1 } else { 0 };
        out.push(x);
    }
    out
}

/// Aplica a correção a todos os SPS de um `HEVCDecoderConfigurationRecord` (hvcC).
/// Devolve o novo cabeçalho e o maior valor declarado, ou `None` para usar o original.
pub fn hvcc(orig: &[u8]) -> Option<(Vec<u8>, u32)> {
    let mut out = orig.get(..23)?.to_vec();
    let mut p = 23;
    let mut maior = 0;
    let u16_em = |p: usize| Some(usize::from(u16::from_be_bytes(orig.get(p..p + 2)?.try_into().ok()?)));
    for _ in 0..orig[22] {
        let tipo = orig.get(p)? & 0x3f;
        let n = u16_em(p + 1)?;
        out.extend_from_slice(orig.get(p..p + 3)?);
        p += 3;
        for _ in 0..n {
            let tam = u16_em(p)?;
            let nal = orig.get(p + 2..p + 2 + tam)?;
            p += 2 + tam;
            let novo = if tipo == 33 {
                let (s, m) = sps(nal)?;
                maior = maior.max(m);
                s
            } else {
                nal.to_vec()
            };
            out.extend_from_slice(&u16::try_from(novo.len()).ok()?.to_be_bytes());
            out.extend_from_slice(&novo);
        }
    }
    Some((out, maior))
}

#[cfg(test)]
mod testes {
    use super::*;

    // SPS gerados pelo x265 (640x360): um com quatro quadros B, outro sem nenhum.
    const COM_B: &str = "4201010408000003009e0800000300003f9000a0402d2cb2b349265780b7020200040000030004000003002820";
    const SEM_B: &str = "4201010408000003009e0800000300003f9000a0402d2cb2549265780b702020004000000300400000030282";

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn zera_a_reordenacao_e_preserva_o_resto() {
        let (novo, antes) = sps(&hex(COM_B)).unwrap();
        assert_eq!(antes, 2);
        let (de_novo, agora) = sps(&novo).unwrap();
        assert_eq!((de_novo, agora), (novo, 0));
        assert_eq!(sps(&hex(SEM_B)).unwrap().1, 0);
    }

    #[test]
    fn protecao_vai_e_volta() {
        let cru = [1, 0, 0, 0, 0, 1, 0, 0, 3, 7];
        assert_eq!(desproteger(&proteger(&cru)), cru);
    }

    #[test]
    fn cabecalho_invalido_e_recusado_sem_panico() {
        let s = hex(COM_B);
        for n in 0..s.len() {
            let _ = sps(&s[..n]);
        }
        assert!(hvcc(&[0; 10]).is_none());
        assert!(hvcc(&[255; 40]).is_none());
    }
}
