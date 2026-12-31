// Abre o programa de verdade no Windows e confere tela, cadastro e cofre de senhas. Uso: node tests/janela.mjs <exe>
import { spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const espera = (ms) => new Promise((r) => setTimeout(r, ms));
const conferir = (nome, ok, extra = '') => { console.log(ok ? 'ok   ' : 'FALHA', nome, extra); if (!ok) process.exitCode = 1; };
const app = spawn(process.argv[2], [], { stdio: 'ignore', env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=9222' } });
let saiu = null;
app.on('exit', (c) => { saiu = c; });
try {
  let alvo;
  for (let i = 0; i < 60 && !alvo && saiu === null; i++) {
    await espera(500);
    try { alvo = (await (await fetch('http://127.0.0.1:9222/json')).json()).find((t) => t.type === 'page'); } catch {}
  }
  conferir('janela aberta', !!alvo, alvo?.url ?? `saída ${saiu}`);
  if (alvo) {
    const ws = new WebSocket(alvo.webSocketDebuggerUrl);
    await new Promise((r) => { ws.onopen = r; });
    let n = 0;
    const ev = (expression) => new Promise((r) => {
      const id = ++n;
      ws.addEventListener('message', (m) => { const d = JSON.parse(m.data); if (d.id === id) r(d.result?.result?.value); });
      ws.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true } }));
    });
    await espera(1500);
    conferir('tela inicial', (await ev('document.body.innerText'))?.includes('Nenhuma câmera cadastrada'));
    conferir('WebCodecs disponível', await ev("isSecureContext && 'VideoDecoder' in window"));
    console.log('info  H.265 nesta máquina:', await ev("VideoDecoder.isConfigSupported({codec:'hvc1.1.6.L93.B0'}).then(r=>r.supported)"));
    // Cadastra pelo formulário, como a pessoa faria. Nada responde em 127.0.0.1:554.
    await ev(`(async()=>{document.querySelector('#abrir').click();await new Promise(r=>setTimeout(r,500));
      const f=document.querySelector('fieldset');for(const [k,v] of Object.entries({nome:'Portão',ip:'127.0.0.1',usuario:'ver',senha:'Ç@& #1'}))f.querySelector('[name='+k+']').value=v;
      document.querySelector('#form').requestSubmit();await new Promise(r=>setTimeout(r,6000))})()`);
    const lista = JSON.parse(await ev("fetch('/api/cameras').then(r=>r.text())"));
    conferir('senha guardada no Windows', lista[0]?.temSenha === true);
    const cfg = readFileSync(join(process.env.APPDATA, 'DigiVigCam', 'config.json'), 'utf8');
    conferir('cadastro salvo sem a senha', cfg.includes('Portão') && !cfg.includes('Ç@&') && !/senha/i.test(cfg));
    conferir('câmera desligada é avisada', (await ev('telas[0].aviso.textContent'))?.includes('Sem resposta'), await ev('telas[0].aviso.textContent'));
    await ev('telas[0].el.click()'); await espera(1000);
    conferir('tela cheia', await ev('innerWidth>=screen.width&&innerHeight>=screen.height'));
    await ev("dispatchEvent(new KeyboardEvent('keydown',{key:'Escape'}))"); await espera(1000);
    conferir('volta à janela', await ev('innerHeight<screen.height'), await ev("innerWidth+'x'+innerHeight+' de '+screen.width+'x'+screen.height"));
    await ev("fetch('/api/cameras',{method:'POST',body:'[]'}).then(r=>r.status)");
    ws.close();
  }
  conferir('programa continua aberto', saiu === null);
} finally { app.kill(); }
process.exit();
