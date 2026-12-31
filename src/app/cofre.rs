//! Senhas no Gerenciador de Credenciais do Windows, protegidas pela conta do usuário.
use digivigcam::ponte::Cofre;
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
};

pub struct CofreWindows;

fn alvo(id: u32) -> HSTRING {
    HSTRING::from(format!("DigiVigCam/camera/{id}"))
}

impl Cofre for CofreWindows {
    fn ler(&self, id: u32) -> Option<String> {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: em caso de sucesso `p` aponta para uma credencial válida até o CredFree abaixo.
        unsafe {
            CredReadW(&alvo(id), CRED_TYPE_GENERIC, None, &mut p).ok()?;
            let c = &*p;
            let senha = if c.CredentialBlob.is_null() {
                None
            } else {
                let b = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
                String::from_utf8(b.to_vec()).ok()
            };
            CredFree(p as *const _);
            senha
        }
    }

    fn gravar(&self, id: u32, senha: &str) -> Result<(), String> {
        let nome = alvo(id);
        let mut dados = senha.as_bytes().to_vec();
        let c = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(PCWSTR(nome.as_ptr()).0 as *mut u16),
            CredentialBlobSize: dados.len() as u32,
            CredentialBlob: dados.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // SAFETY: `nome` e `dados` vivem até o fim da chamada, que copia o conteúdo.
        unsafe { CredWriteW(&c, 0) }.map_err(|_| "O Windows não conseguiu guardar a senha.".to_string())
    }

    fn apagar(&self, id: u32) {
        // SAFETY: chamada sem ponteiros além do nome.
        let _ = unsafe { CredDeleteW(&alvo(id), CRED_TYPE_GENERIC, None) };
    }
}
