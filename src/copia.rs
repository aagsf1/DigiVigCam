//! Cópia das configurações em um arquivo cifrado com uma senha escolhida pela pessoa, para levar a outro computador.
//!
//! Formato: `MARCA` + sal (16 bytes) + nonce (24) + conteúdo cifrado e autenticado. A chave vem da senha por
//! Argon2id e a cifra é XChaCha20-Poly1305. Mudar qualquer parâmetro exige outra `MARCA`.
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use rand::{rngs::OsRng, RngCore};

const MARCA: &[u8] = b"DigiVigCam configuracoes 1\n";
const SAL: usize = 16;
const NONCE: usize = 24;
/// Quem tiver o arquivo pode testar senhas à vontade; por isso ela não pode ser curta.
pub const SENHA_MINIMA: usize = 12;

fn cifra(senha: &str, sal: &[u8]) -> Result<XChaCha20Poly1305, String> {
    let falha = |_| "Não há memória suficiente para proteger o arquivo.".to_string();
    // 64 MiB e 3 passagens: a segunda recomendação da RFC 9106, com uma só linha de execução.
    let p = Params::new(64 * 1024, 3, 1, Some(32)).map_err(falha)?;
    let mut chave = Key::default();
    Argon2::new(Algorithm::Argon2id, Version::V0x13, p).hash_password_into(senha.as_bytes(), sal, &mut chave).map_err(falha)?;
    Ok(XChaCha20Poly1305::new(&chave))
}

pub fn fechar(conteudo: &[u8], senha: &str) -> Result<Vec<u8>, String> {
    if senha.chars().count() < SENHA_MINIMA {
        return Err(format!("Use uma senha com pelo menos {SENHA_MINIMA} caracteres."));
    }
    let mut arquivo = MARCA.to_vec();
    arquivo.resize(MARCA.len() + SAL + NONCE, 0);
    OsRng.fill_bytes(&mut arquivo[MARCA.len()..]);
    let (sal, nonce) = arquivo[MARCA.len()..].split_at(SAL);
    let cifrado = cifra(senha, sal)?
        .encrypt(XNonce::from_slice(nonce), Payload { msg: conteudo, aad: MARCA })
        .map_err(|_| "Não foi possível proteger o arquivo.")?;
    arquivo.extend(cifrado);
    Ok(arquivo)
}

pub fn abrir(arquivo: &[u8], senha: &str) -> Result<Vec<u8>, String> {
    let resto = arquivo
        .strip_prefix(MARCA)
        .filter(|r| r.len() > SAL + NONCE)
        .ok_or("Este arquivo não é uma cópia de configurações que esta versão do DigiVigCam reconheça.")?;
    let (sal, resto) = resto.split_at(SAL);
    let (nonce, cifrado) = resto.split_at(NONCE);
    cifra(senha, sal)?
        .decrypt(XNonce::from_slice(nonce), Payload { msg: cifrado, aad: MARCA })
        .map_err(|_| "A senha está errada ou o arquivo está danificado. Nada foi alterado.".into())
}
