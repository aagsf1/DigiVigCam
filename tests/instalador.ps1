# Instala, abre, reinstala com o programa aberto e desinstala. Uso: pwsh tests/instalador.ps1 <instalador> <versão>
param([string]$Instalador, [string]$Versao)
$ErrorActionPreference = 'Stop'
$pasta = "$env:LOCALAPPDATA\Programs\DigiVigCam"
$chave = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\DigiVigCam'
$atalho = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\DigiVigCam.lnk"
function Conferir($nome, $ok) { if (-not $ok) { throw "FALHA $nome" }; "ok    $nome" }

Start-Process $Instalador '/S' -Wait
Conferir 'arquivos instalados' ((Test-Path "$pasta\digivigcam.exe") -and (Test-Path "$pasta\LICENCAS-TERCEIROS.txt"))
Conferir 'versão registrada' ((Get-ItemProperty $chave).DisplayVersion -eq $Versao)
Conferir 'versão do executável' ((Get-Item "$pasta\digivigcam.exe").VersionInfo.ProductVersion -like "$Versao*")
Conferir 'atalho no menu Iniciar' (Test-Path $atalho)

$p = Start-Process "$pasta\digivigcam.exe" -PassThru
Start-Sleep 8; $p.Refresh()
Conferir 'programa instalado abre' (-not $p.HasExited -and $p.MainWindowTitle -eq 'DigiVigCam')
Start-Process $Instalador '/S' -Wait
Conferir 'reinstalação fecha o programa aberto' $p.WaitForExit(3000)

# _?= faz o desinstalador rodar no lugar, para dar para esperar por ele.
Start-Process "$pasta\Desinstalar.exe" "/S _?=$pasta" -Wait
Conferir 'desinstalado' (-not (Test-Path "$pasta\digivigcam.exe") -and -not (Test-Path $chave) -and -not (Test-Path $atalho))
Conferir 'cadastro mantido por padrão' (Test-Path "$env:APPDATA\DigiVigCam\config.json")
Start-Process target\release\digivigcam.exe '--apagar-dados' -Wait
Conferir 'apagar tudo remove o cadastro' (-not (Test-Path "$env:APPDATA\DigiVigCam"))
