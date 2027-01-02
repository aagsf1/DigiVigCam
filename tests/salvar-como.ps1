# Usa a janela "Salvar como" aberta pelo programa, como a pessoa faria. So para tests/janela.mjs.
# Por mensagens do Windows: a leitura por acessibilidade nao encontra o campo do nome nesta janela.
param([string]$Acao, [string]$Arquivo)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class J {
  delegate bool Cada(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] static extern bool EnumWindows(Cada f, IntPtr p);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h, Cada f, IntPtr p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint c);
  [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, StringBuilder l, uint f, uint t, out IntPtr r);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static string Classe(IntPtr h) { var s = new StringBuilder(200); GetClassName(h, s, 200); return s.ToString(); }
  public static string Texto(IntPtr h) { var s = new StringBuilder(500); IntPtr r; SendMessageTimeout(h, 13, (IntPtr)500, s, 2, 2000, out r); return s.ToString(); }
// Letra por letra, sobre o nome sugerido: trocar o texto de uma vez nao chega ao dialogo, que salva com o nome antigo.
  public static void Escrever(IntPtr h, string t) {
    IntPtr r;
    SendMessageTimeout(h, 0xB1, IntPtr.Zero, new IntPtr(-1), 2, 2000, out r);
    foreach (char c in t) SendMessageTimeout(h, 0x102, (IntPtr)c, (IntPtr)1, 2, 2000, out r);
  }
  public static int Numero(IntPtr h) { return GetDlgCtrlID(h); }
  public static List<IntPtr> Filhas(IntPtr h) { var l = new List<IntPtr>(); EnumChildWindows(h, (f, p) => { l.Add(f); return true; }, IntPtr.Zero); return l; }
  // A caixa de dialogo que pertence a janela do programa.
  public static IntPtr Dialogo() {
    IntPtr a = IntPtr.Zero;
    EnumWindows((h, p) => { if (IsWindowVisible(h) && Classe(h) == "#32770" && Classe(GetWindow(h, 4)) == "DigiVigCamJanela") a = h; return true; }, IntPtr.Zero);
    return a;
  }
  public static void Botao(IntPtr dialogo, int id) {
    foreach (var f in Filhas(dialogo)) if (Classe(f) == "Button" && Numero(f) == id) { PostMessage(f, 0xF5, IntPtr.Zero, IntPtr.Zero); return; }
    throw new Exception("botao " + id + " nao encontrado");
  }
}
'@
$d = [IntPtr]::Zero
for ($i = 0; $i -lt 30; $i++) {
  $d = [J]::Dialogo()
  if ($d -ne [IntPtr]::Zero) {
    $campo = [J]::Filhas($d) | Where-Object { [J]::Classe($_) -eq 'Edit' -and [J]::Texto($_) -like 'DigiVigCam-*' } | Select-Object -First 1
    if ($campo) {
      "janela: $([J]::Texto($d)); nome sugerido: $([J]::Texto($campo))"
      if ($Acao -eq 'salvar') { Start-Sleep 1; [J]::Escrever($campo, $Arquivo); Start-Sleep 1; "digitado: $([J]::Texto($campo))"; [J]::Botao($d, 1) } else { [J]::Botao($d, 2) }
      exit 0
    }
  }
  Start-Sleep -Milliseconds 500
}
"a janela Salvar como nao foi encontrada: $d $([J]::Texto($d))"
if ($d -ne [IntPtr]::Zero) { foreach ($f in [J]::Filhas($d)) { "  [$([J]::Classe($f))] $([J]::Numero($f)) $([J]::Texto($f))" } }
exit 1
