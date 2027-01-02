; Instalador do DigiVigCam (NSIS). Instala só para o usuário atual: não exige administrador.
; Uso: makensis -DEXE=caminho\digivigcam.exe -DICONE=caminho\icon.ico -DVERSAO=0.8.12 -DSAIDA=caminho\Setup.exe digivigcam.nsi
Unicode true
SetCompressor /SOLID lzma

!ifndef VERSAO
  !define VERSAO "0.8.12"
!endif
!define NOME "DigiVigCam"

Name "${NOME}"
OutFile "${SAIDA}"
InstallDir "$LOCALAPPDATA\Programs\${NOME}"
InstallDirRegKey HKCU "Software\${NOME}" "Dir"
RequestExecutionLevel user

VIProductVersion "${VERSAO}.0"
VIAddVersionKey /LANG=1046 "ProductName" "${NOME}"
VIAddVersionKey /LANG=1046 "FileDescription" "Instalador do ${NOME}"
VIAddVersionKey /LANG=1046 "FileVersion" "${VERSAO}"
VIAddVersionKey /LANG=1046 "CompanyName" "Ary S. Filho"
VIAddVersionKey /LANG=1046 "LegalCopyright" "Copyright (c) 2026 Ary S. Filho. Licença MIT."

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "WinMessages.nsh"
!define MUI_ICON "${ICONE}"
!define MUI_UNICON "${ICONE}"
!define MUI_FINISHPAGE_RUN "$INSTDIR\digivigcam.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Abrir o DigiVigCam agora"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "PortugueseBR"

; Pede que o programa encerre (ele pode estar só na bandeja) e espera até 5 s. Se ela continuar aberta, cancela em vez de encerrar à força.
!macro FecharPrograma un
Function ${un}FecharPrograma
  StrCpy $1 0
  System::Call 'user32::RegisterWindowMessage(t "DigiVigCam.Sair") i .r2'
  ${Do}
    FindWindow $0 "DigiVigCamJanela"
    ${If} $0 == 0
      Sleep 500
      Return
    ${EndIf}
    System::Call 'user32::PostMessage(p r0, i r2, p 0, p 0)'
    ; Até a 0.7.2, fechar a janela encerrava o programa.
    SendMessage $0 ${WM_CLOSE} 0 0 /TIMEOUT=1000
    Sleep 500
    IntOp $1 $1 + 1
  ${LoopUntil} $1 >= 10
  MessageBox MB_OK|MB_ICONEXCLAMATION "Feche o DigiVigCam e tente de novo." /SD IDOK
  Abort
FunctionEnd
!macroend
!insertmacro FecharPrograma ""
!insertmacro FecharPrograma "un."

Section "DigiVigCam" SecPrincipal
  Call FecharPrograma
  ; O DigiVigCam usa o WebView2 (já vem no Windows 11).
  ; /SD IDOK: na instalação silenciosa (/S, usada pelo Winget) o aviso não aparece, para não travar à espera de clique.
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${If} $0 == ""
    ReadRegStr $0 HKCU "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${EndIf}
  ${If} $0 == ""
    MessageBox MB_OK|MB_ICONINFORMATION "Não encontrei o Microsoft Edge WebView2 Runtime. Sem ele, o programa não abre. Instale-o pela página de downloads do WebView2 da Microsoft." /SD IDOK
  ${EndIf}

  SetOutPath "$INSTDIR"
  File "${EXE}"
  File "..\LICENSE"
  File "..\LICENCAS-TERCEIROS.txt"
  WriteUninstaller "$INSTDIR\Desinstalar.exe"
  CreateShortcut "$SMPROGRAMS\${NOME}.lnk" "$INSTDIR\digivigcam.exe"

  WriteRegStr HKCU "Software\${NOME}" "Dir" "$INSTDIR"
  !define CHAVE_DESINSTALAR "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NOME}"
  WriteRegStr HKCU "${CHAVE_DESINSTALAR}" "DisplayName" "${NOME}"
  WriteRegStr HKCU "${CHAVE_DESINSTALAR}" "DisplayVersion" "${VERSAO}"
  WriteRegStr HKCU "${CHAVE_DESINSTALAR}" "DisplayIcon" "$INSTDIR\digivigcam.exe"
  WriteRegStr HKCU "${CHAVE_DESINSTALAR}" "Publisher" "Ary S. Filho"
  WriteRegStr HKCU "${CHAVE_DESINSTALAR}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${CHAVE_DESINSTALAR}" "UninstallString" '"$INSTDIR\Desinstalar.exe"'
  WriteRegDWORD HKCU "${CHAVE_DESINSTALAR}" "NoModify" 1
  WriteRegDWORD HKCU "${CHAVE_DESINSTALAR}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Call un.FecharPrograma
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Apagar também o cadastro das câmeras e as senhas guardadas neste computador?" /SD IDNO IDNO manter
  ExecWait '"$INSTDIR\digivigcam.exe" --apagar-dados'
manter:
  Delete "$INSTDIR\digivigcam.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\LICENCAS-TERCEIROS.txt"
  Delete "$INSTDIR\Desinstalar.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NOME}.lnk"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NOME}"
  DeleteRegKey HKCU "Software\${NOME}"
  ; Criado só se a pessoa ligou "Iniciar com o Windows".
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${NOME}"
SectionEnd
