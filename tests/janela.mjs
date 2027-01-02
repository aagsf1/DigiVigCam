// Abre o programa no Windows e confere tela, cadastro e cofre de senhas.
// Uso: cargo build --features teste-janela && node tests/janela.mjs target/debug/digivigcam.exe
import { execSync, spawn } from 'node:child_process';
import { existsSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';

const espera = (ms) => new Promise((r) => setTimeout(r, ms));
const conferir = (nome, ok, extra = '') => { console.log(ok ? 'ok   ' : 'FALHA', nome, extra); if (!ok) process.exitCode = 1; };
// Foto da tela inteira, guardada pelo fluxo de testes.
const fotografar = (nome) => {
  const foto = join(process.env.RUNNER_TEMP ?? tmpdir(), nome + '.png').replaceAll('\\', '/');
  try { execSync(`powershell -NoProfile -Command "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $t=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $b=New-Object Drawing.Bitmap $t.Width,$t.Height; [Drawing.Graphics]::FromImage($b).CopyFromScreen(0,0,0,0,$b.Size); $b.Save('${foto}')"`); } catch (e) { console.log('sem foto da tela:', e.message); }
};
const app = spawn(process.argv[2], [], { stdio: 'ignore' });
let saiu = null;
app.on('exit', (c) => { saiu = c; });
try {
  let alvo;
  for (let i = 0; i < 60 && !alvo && saiu === null; i++) {
    await espera(500);
    try { alvo = (await (await fetch('http://127.0.0.1:9222/json')).json()).find((t) => t.type === 'page'); } catch {}
  }
  conferir('janela aberta', !!alvo, alvo?.url ?? `saída ${saiu}`);
  if (!alvo) {
    // Diagnóstico: título da janela (ou da caixa de erro) e linha de comando do WebView2.
    const ps = (c) => { try { return execSync(`powershell -NoProfile -Command "${c}"`, { encoding: 'utf8' }); } catch (e) { return String(e); } };
    console.log(ps('Get-Process digivigcam | Format-List Id,MainWindowTitle,Responding'));
    console.log(ps("Get-CimInstance Win32_Process | Where-Object Name -eq 'msedgewebview2.exe' | Select-Object -First 2 -ExpandProperty CommandLine"));
    try { console.log(await (await fetch('http://127.0.0.1:9222/json')).text()); } catch (e) { console.log('porta de teste:', e.cause?.code ?? e.message); }
  }
  if (alvo) {
    const ws = new WebSocket(alvo.webSocketDebuggerUrl);
    await new Promise((r) => { ws.onopen = r; });
    let n = 0;
    const respostas = new Map();
    ws.onmessage = (m) => { const d = JSON.parse(m.data); respostas.get(d.id)?.(d.result?.result?.value); };
    const ev = (expression, userGesture = false) => new Promise((r) => {
      const id = ++n;
      respostas.set(id, r);
      ws.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true, userGesture } }));
    });
    await espera(1500);
    conferir('tela inicial', (await ev('document.body.innerText'))?.includes('Nenhuma câmera cadastrada'));
    conferir('versão ao lado do nome', /^DigiVigCam \d+\.\d+\.\d+$/.test(await ev("document.querySelector('h1').innerText")));
    conferir('WebCodecs disponível', await ev("isSecureContext && 'VideoDecoder' in window"));
    console.log('info  H.265 nesta máquina:', await ev("VideoDecoder.isConfigSupported({codec:'hvc1.1.6.L93.B0'}).then(r=>r.supported)"));
    const busca = await ev("fetch('/api/busca').then(async r=>r.status+' '+await r.text())");
    conferir('busca na rede termina', /^(200 \[|503 )/.test(busca ?? ''), busca);
    const menu = JSON.parse(await ev(`(async()=>{const q=(s)=>document.querySelector(s),aberto=()=>q('#menu').matches(':popover-open'),r={};
      r.botoes=[...document.querySelectorAll('header .acoes button')].map((b)=>b.innerText.trim()).join('|');r.fechado=!aberto();
      q('#ferramentas').click();r.abriu=aberto();r.itens=[...document.querySelectorAll('#menu button')].map((b)=>b.id).join('|');
      const m=q('#menu').getBoundingClientRect();r.naTela=m.left>=0&&m.right<=innerWidth&&m.bottom<=innerHeight&&m.top>=q('#ferramentas').getBoundingClientRect().bottom;
      q('#medir').click();r.mede=!aberto()&&document.body.classList.contains('medindo')&&q('#medir').getAttribute('aria-checked')==='true';
      q('#medir').click();r.para=!document.body.classList.contains('medindo');
      q('#ferramentas').click();await new Promise((r)=>setTimeout(r,500));return JSON.stringify(r)})()`));
    fotografar('menu');
    await ev("document.querySelector('#menu').hidePopover()");
    conferir('botões do cabeçalho', menu.botoes === 'Tela cheia|Gravações|Câmeras|Ferramentas ▾', menu.botoes);
    conferir('menu Ferramentas', menu.fechado && menu.abriu && menu.naTela && menu.itens === 'testar|medir|copia-abrir', JSON.stringify(menu));
    conferir('Medir atraso liga e desliga pelo menu', menu.mede && menu.para);
    // Cadastra pelo formulário, como a pessoa faria. Nada responde em 127.0.0.1:554.
    await ev(`(async()=>{document.querySelector('#abrir').click();await new Promise(r=>setTimeout(r,500));
      const f=document.querySelector('fieldset');for(const [k,v] of Object.entries({nome:'Portão',ip:'127.0.0.1',usuario:'ver',senha:'Ç@& #1'}))f.querySelector('[name='+k+']').value=v;
      document.querySelector('#form').requestSubmit();await new Promise(r=>setTimeout(r,6000))})()`);
    const lista = JSON.parse(await ev("fetch('/api/cameras').then(r=>r.text())"));
    conferir('senha guardada no Windows', lista[0]?.temSenha === true);
    conferir('câmera nova vem marcada com PTZ', lista[0]?.ptz === true);
    conferir('som desligado até a pessoa marcar', lista[0]?.som === false);
    const cfg = readFileSync(join(process.env.APPDATA, 'DigiVigCam', 'config.json'), 'utf8');
    conferir('cadastro salvo sem a senha', cfg.includes('Portão') && !cfg.includes('Ç@&') && !/senha/i.test(cfg));
    conferir('câmera desligada é avisada', (await ev('telas[0].aviso.textContent'))?.includes('Sem resposta'), await ev('telas[0].aviso.textContent'));
    await ev('telas[0].el.click()'); await espera(1000);
    conferir('tela cheia', await ev('innerWidth>=screen.width&&innerHeight>=screen.height'));
    conferir('nenhuma dica do navegador sobre a imagem', await ev('!telas[0].toque.title && !telas[0].el.title'));
    await ev("telas[0].gravar.focus({focusVisible:true})");
    // O aviso do PTZ, que chega quando a câmera não responde, mostra os controles de novo e reinicia os 3 s.
    for (let i = 0; i < 40 && !(await ev("document.body.classList.contains('limpa')")); i++) await espera(500);
    await espera(500);
    const limpo = await ev("[document.body.className,getComputedStyle(telas[0].gravar).opacity,document.activeElement.className,document.querySelector('#ptz p').textContent].join('|')");
    conferir('Gravar com foco some com o mouse parado', limpo?.startsWith('foco limpa|0|foco limpa|'), limpo);
    await ev("dispatchEvent(new KeyboardEvent('keydown',{key:'Escape'}))"); await espera(1000);
    conferir('volta à janela', await ev('innerHeight<screen.height'), await ev("innerWidth+'x'+innerHeight+' de '+screen.width+'x'+screen.height"));
    const cheia = () => ev('innerWidth>=screen.width&&innerHeight>=screen.height');
    const tecla = async (key) => { await ev(`dispatchEvent(new KeyboardEvent('keydown',{key:'${key}'}))`); await espera(1000); };
    await tecla('F11');
    conferir('mosaico em tela cheia', await cheia());
    await ev('telas[0].el.click()'); await espera(500); await tecla('Escape');
    conferir('Esc na câmera volta ao mosaico em tela cheia', await cheia() && await ev('!ampliada()'));
    await tecla('Escape');
    conferir('Esc no mosaico volta à janela', !(await cheia()));
    const ponto = (g) => ev(`(()=>{document.body.classList.add('limpa');telas[0].mostrarGravacao(${g});return getComputedStyle(telas[0].ponto).display!=='none'})()`);
    conferir('ponto de gravação no mosaico', !(await ponto('{}')) && await ponto('{manual:Date.now()}') && await ponto('{continua:Date.now()}') && !(await ponto('{pedida:true}')));
    conferir('com o mouse em uso, o botão toma o lugar do ponto', await ev("(()=>{telas[0].mostrarGravacao({pedida:true,manual:Date.now()});revelar();return getComputedStyle(telas[0].ponto).display==='none'&&/^Parar/.test(telas[0].gravar.textContent)})()"));
    const g = JSON.parse(await ev("fetch('/api/gravacao/ajustes').then(r=>r.text())"));
    conferir('pasta e espaço das gravações', g.pasta.endsWith('\\DigiVigCam') && g.livreGb > 0, `${g.livreGb?.toFixed(1)} GB livres`);
    conferir('gravação contínua salva', (await ev("fetch('/api/gravacao/ajustes',{method:'POST',body:JSON.stringify({pasta:'',limiteGb:5,continuas:[telas[0].cam.id]})}).then(r=>r.status)")) === 200
      && /"limiteGb": 5/.test(readFileSync(join(process.env.APPDATA, 'DigiVigCam', 'config.json'), 'utf8')));
    // A câmera que nunca respondeu vira um aviso do Windows poucos segundos depois do prazo inicial.
    for (let i = 0; i < 160 && !(await ev('window.avisos?.length')); i++) await espera(500);
    await espera(1000);
    fotografar('aviso');
    const avisos = await ev("(window.avisos??[]).join(' / ')");
    conferir('câmera fora do ar gera um aviso do Windows', /^true\|Portão está fora do ar\|Sem sinal desde \d\d:\d\d\.( A gravação dela está parada\.)?/.test(avisos) && !avisos.includes(' / '), avisos);
    // Sem a janela de escolha, o arquivo vai para Downloads. Exporta, apaga o cadastro e traz tudo de volta do disco.
    const copia = await ev(`(async()=>{window.escolher=showSaveFilePicker;window.showSaveFilePicker=undefined;document.querySelector('#copia-abrir').click();const f=document.querySelector('#exportar');
      f.senha.value=f.repetida.value='frase de teste 1';f.requestSubmit();
      for(let i=0;i<100&&!/gerado|problema/.test(f.querySelector('[role=status]').textContent+f.querySelector('[role=status]').className);i++)await new Promise(r=>setTimeout(r,200));
      return f.querySelector('[role=status]').textContent})()`);
    if (!/gerado/.test(copia)) fotografar('exportar');
    const arquivo = join(process.env.USERPROFILE, 'Downloads', copia?.match(/DigiVigCam-\S+\.digivigcam/)?.[0] ?? 'nenhum');
    for (let i = 0; i < 20 && !existsSync(arquivo); i++) await espera(500);
    conferir('arquivo exportado em Downloads', existsSync(arquivo), copia);
    const bytes = existsSync(arquivo) ? readFileSync(arquivo) : Buffer.alloc(0);
    conferir('arquivo não mostra nome, IP nem senha', bytes.length > 0 && !['Portão', '127.0.0.1', 'Ç@& #1'].some((t) => bytes.includes(t)));
    await ev('void (window.showSaveFilePicker=window.escolher)');
    // O mesmo, com a janela "Salvar como" de verdade: a pessoa escolhe ou cancela.
    const destino = join(tmpdir(), 'escolhido.digivigcam');
    rmSync(destino, { force: true });
    const salvarComo = async (acao) => {
      await ev("(()=>{const f=document.querySelector('#exportar');f.senha.value=f.repetida.value='frase de teste 1';f.querySelector('button').click()})()", true);
      await espera(2000);
      const responde = await ev("Promise.race([fetch('/api/cameras').then((r)=>r.status),new Promise((r)=>setTimeout(r,5000,'parado'))])");
      conferir('o programa segue respondendo com a janela aberta', responde === 200, responde);
      try { console.log(execSync(`powershell -NoProfile -ExecutionPolicy Bypass -File tests/salvar-como.ps1 ${acao} "${destino}"`, { encoding: 'utf8', timeout: 40000 }).trim()); } catch (e) { console.log(String(e.stdout ?? e)); }
      const texto = () => ev("document.querySelector('#exportar [role=status]').textContent");
      for (let i = 0; i < 20 && /^(Aguarde…)?$/.test(await texto() ?? ''); i++) await espera(500);
      return texto();
    };
    const cancelado = await salvarComo('cancelar');
    conferir('cancelar não grava nada', /^Exportação cancelada/.test(cancelado) && !existsSync(destino), cancelado);
    const escolhido = await salvarComo('salvar');
    conferir('arquivo salvo no local escolhido', /escolhido\.digivigcam salvo/.test(escolhido) && existsSync(destino) && readFileSync(destino).length === bytes.length, escolhido);
    await ev("fetch('/api/cameras',{method:'POST',body:'[]'}).then(r=>r.status)");
    const importado = await ev(`fetch('/api/importar',{method:'POST',body:JSON.stringify({senha:'frase de teste 1',arquivo:'${(existsSync(destino) ? readFileSync(destino) : bytes).toString('base64')}'})}).then(r=>r.text())`);
    const volta = JSON.parse(await ev("fetch('/api/cameras').then(r=>r.text())"));
    conferir('importação traz câmera e senha', volta[0]?.nome === 'Portão' && volta[0]?.temSenha === true && JSON.parse(importado).naoGuardadas?.length === 0, importado);
    await ev("fetch('/api/cameras',{method:'POST',body:'[]'}).then(r=>r.status)");
    ws.close();
  }
  conferir('programa continua aberto', saiu === null);
} finally { app.kill(); }
process.exit();
