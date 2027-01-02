//! Janela "Salvar como" do Windows.
use std::path::PathBuf;
use windows::core::{w, GUID, HRESULT, HSTRING};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileSaveDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH,
};

/// Faz o Windows lembrar a última pasta usada só nesta janela.
const LEMBRANCA: GUID = GUID::from_u128(0x6b1f0c52_8a3e_4d0b_9c57_2f4be1a7d812);

/// Roda em linha de execução própria: com a janela aberta, o vídeo e o resto do programa continuam.
pub fn salvar_como(dona: isize, nome: &str) -> Result<Option<PathBuf>, String> {
    let nome = HSTRING::from(nome);
    let r = std::thread::spawn(move || {
        // SAFETY: COM é iniciado e encerrado nesta mesma linha, e `perguntar` solta tudo o que criou antes disso.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
            let r = perguntar(HWND(dona as _), &nome);
            CoUninitialize();
            r
        }
    });
    match r.join() {
        Ok(Ok(p)) => Ok(Some(p)),
        Ok(Err(e)) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(None),
        _ => Err("O Windows não abriu a janela de escolha.".into()),
    }
}

/// SAFETY: exige COM iniciado na linha atual.
unsafe fn perguntar(dona: HWND, nome: &HSTRING) -> windows::core::Result<PathBuf> {
    let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
    d.SetClientGuid(&LEMBRANCA)?;
    d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT)?;
    d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Configurações do DigiVigCam"), pszSpec: w!("*.digivigcam") }])?;
    d.SetDefaultExtension(w!("digivigcam"))?;
    d.SetFileName(nome)?;
    if let Some(p) = dirs::download_dir() {
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(p.as_path()), None) {
            let _ = d.SetDefaultFolder(&item);
        }
    }
    d.Show(Some(dona))?;
    let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    let caminho = PathBuf::from(p.to_hstring().to_os_string());
    CoTaskMemFree(Some(p.as_ptr() as _));
    Ok(caminho)
}
