//! "Iniciar com o Windows": o valor comum em HKEY_CURRENT_USER\...\Run, que aparece em Aplicativos de Inicialização.
//! Só é criado quando a pessoa liga a opção, e o desinstalador o remove.
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
use winreg::RegKey;

const CHAVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Onde o Windows anota o que foi desativado em Aplicativos de Inicialização. Só é lido.
const DESATIVADOS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NOME: &str = "DigiVigCam";
/// Abre sem mostrar a janela.
pub const ARGUMENTO: &str = "--bandeja";

fn abrir(chave: &str, acesso: u32) -> std::io::Result<RegKey> {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(chave, acesso)
}

fn ativo_em(nome: &str) -> bool {
    let existe = abrir(CHAVE, KEY_READ).is_ok_and(|k| k.get_value::<String, _>(nome).is_ok());
    let desativado = abrir(DESATIVADOS, KEY_READ).and_then(|k| k.get_raw_value(nome)).is_ok_and(|v| v.bytes.first().is_some_and(|b| b & 1 == 1));
    existe && !desativado
}

fn definir_em(nome: &str, ligado: bool) -> std::io::Result<()> {
    if ligado {
        // Num Windows novo, a chave pode ainda não existir.
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey_with_flags(CHAVE, KEY_WRITE)?;
        return k.set_value(nome, &format!("\"{}\" {ARGUMENTO}", std::env::current_exe()?.display()));
    }
    match abrir(CHAVE, KEY_WRITE).and_then(|k| k.delete_value(nome)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

pub fn ativo() -> bool {
    ativo_em(NOME)
}

/// Liga ou desliga. O erro é um texto para a pessoa.
pub fn definir(ligado: bool) -> Result<(), &'static str> {
    definir_em(NOME, ligado).map_err(|_| "Não foi possível mudar a inicialização com o Windows.")?;
    if ligado && !ativo() {
        return Err("O DigiVigCam está desativado nos Aplicativos de Inicialização do Windows. Ative-o em Configurações → Aplicativos → Inicialização.");
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn liga_e_desliga() {
        let nome = "DigiVigCam-teste";
        assert!(!ativo_em(nome));
        definir_em(nome, true).unwrap();
        let valor: String = abrir(CHAVE, KEY_READ).unwrap().get_value(nome).unwrap();
        assert!(ativo_em(nome) && valor.starts_with('"') && valor.ends_with("\" --bandeja"), "{valor}");
        definir_em(nome, false).unwrap();
        definir_em(nome, false).unwrap();
        assert!(!ativo_em(nome));
    }
}
