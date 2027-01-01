# Instala, abre, reinstala com o programa aberto e desinstala. Uso: pwsh tests/instalador.ps1 <instalador> <versão>
param([string]$Instalador, [string]$Versao)
$ErrorActionPreference = 'Stop'
$pasta = "$env:LOCALAPPDATA\Programs\DigiVigCam"
$chave = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\DigiVigCam'
$atalho = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\DigiVigCam.lnk"
Add-Type -Namespace Win -Name Api -MemberDefinition @'
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string classe, string titulo);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr j);
[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr j, uint m, IntPtr w, IntPtr l);
'@
function Janela { [Win.Api]::FindWindowW('DigiVigCamJanela', [NullString]::Value) }
function Visivel { [Win.Api]::IsWindowVisible((Janela)) }
function Fechar { $null = [Win.Api]::PostMessageW((Janela), 0x10, 0, 0) }
$inicio = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
function Conferir($nome, $ok) { if (-not $ok) { throw "FALHA $nome" }; "ok    $nome" }

Start-Process $Instalador '/S' -Wait
Conferir 'arquivos instalados' ((Test-Path "$pasta\digivigcam.exe") -and (Test-Path "$pasta\LICENCAS-TERCEIROS.txt"))
Conferir 'versão registrada' ((Get-ItemProperty $chave).DisplayVersion -eq $Versao)
Conferir 'versão do executável' ((Get-Item "$pasta\digivigcam.exe").VersionInfo.ProductVersion -like "$Versao*")
Conferir 'atalho no menu Iniciar' (Test-Path $atalho)

$p = Start-Process "$pasta\digivigcam.exe" -PassThru
Start-Sleep 8; $p.Refresh()
Conferir 'programa instalado abre' (-not $p.HasExited -and $p.MainWindowTitle -eq 'DigiVigCam')
Conferir 'não inicia com o Windows por padrão' ($null -eq (Get-ItemProperty $inicio -ErrorAction SilentlyContinue).DigiVigCam)
Fechar; Start-Sleep 2
Conferir 'fechar a janela mantém o programa na bandeja' (-not $p.HasExited -and (Janela) -ne 0 -and -not (Visivel))
$q = Start-Process "$pasta\digivigcam.exe" -PassThru
Conferir 'abrir de novo não cria outro programa' $q.WaitForExit(5000)
Start-Sleep 1
Conferir 'e mostra a janela que estava na bandeja' (-not $p.HasExited -and (Visivel))
Fechar; Start-Sleep 1
Start-Process $Instalador '/S' -Wait
Conferir 'reinstalação encerra o programa na bandeja' $p.WaitForExit(3000)
$p = Start-Process "$pasta\digivigcam.exe" '--bandeja' -PassThru; Start-Sleep 6
Conferir 'início com o Windows abre só na bandeja' (-not $p.HasExited -and (Janela) -ne 0 -and -not (Visivel))
Set-ItemProperty $inicio DigiVigCam "`"$pasta\digivigcam.exe`" --bandeja"

# _?= faz o desinstalador rodar no lugar, para dar para esperar por ele.
Start-Process "$pasta\Desinstalar.exe" "/S _?=$pasta" -Wait
Conferir 'desinstalação encerra o programa aberto' $p.WaitForExit(3000)
Conferir 'desinstalar remove o início com o Windows' ($null -eq (Get-ItemProperty $inicio -ErrorAction SilentlyContinue).DigiVigCam)
Conferir 'desinstalado' (-not (Test-Path "$pasta\digivigcam.exe") -and -not (Test-Path $chave) -and -not (Test-Path $atalho))
Conferir 'cadastro mantido por padrão' (Test-Path "$env:APPDATA\DigiVigCam\config.json")
Start-Process target\release\digivigcam.exe '--apagar-dados' -Wait
Conferir 'apagar tudo remove o cadastro' (-not (Test-Path "$env:APPDATA\DigiVigCam"))
