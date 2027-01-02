# Usa a janela "Salvar como" aberta pelo programa, como a pessoa faria. Só para tests/janela.mjs.
param([string]$Acao, [string]$Arquivo)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -Namespace U -Name W -MemberDefinition '[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string c, string t);'
$A = [Windows.Automation.AutomationElement]
function Achar($raiz, $id, $tipo) {
  $c = New-Object Windows.Automation.AndCondition (New-Object Windows.Automation.PropertyCondition $A::AutomationIdProperty, $id), (New-Object Windows.Automation.PropertyCondition $A::ControlTypeProperty, $tipo)
  $raiz.FindFirst([Windows.Automation.TreeScope]::Descendants, $c)
}
$T = [Windows.Automation.ControlType]
for ($i = 0; $i -lt 40; $i++) {
  $h = [IntPtr]::Zero
  while (($h = [U.W]::FindWindowEx([IntPtr]::Zero, $h, '#32770', $null)) -ne [IntPtr]::Zero) {
    $j = $A::FromHandle($h)
    $nome = Achar $j '1001' $T::Edit
    if (-not $nome) { continue }
    "janela: $($j.Current.Name); nome sugerido: $($nome.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).Current.Value)"
    $id = '2'
    if ($Acao -eq 'salvar') { $nome.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($Arquivo); $id = '1' }
    (Achar $j $id $T::Button).GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
    exit 0
  }
  Start-Sleep -Milliseconds 500
}
'a janela Salvar como não apareceu'; exit 1
