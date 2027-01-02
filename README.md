# DigiVigCam

Reúne em um só programa para Windows câmeras de fabricantes diferentes, pela rede local e sem nuvem.

- Mosaico ao vivo; clique numa câmera para ampliar em tela cheia, Esc para voltar.
- Busca de câmeras na rede local, para não digitar IP nem tipo.
- Avisa pelo Windows quando uma câmera fica cerca de 20 segundos fora do ar e quando ela volta, mesmo com a janela fechada. O modo Não Incomodar do Windows oculta esses avisos.
- Continua gravando na bandeja do sistema quando a janela é fechada; para encerrar, botão direito no ícone → Sair.
- Gravação em MP4, pelo botão de cada câmera ou contínua, com limite de disco. No mosaico, com o mouse parado, um ponto vermelho toma o lugar do botão nas câmeras que estão gravando. O som é opcional, por câmera, e vai sem conversão (G.711): para ouvi-lo, prefira o VLC.
- O mosaico usa o vídeo secundário (mais leve); a tela cheia usa o principal.
- Movimento (PTZ) em tela cheia: segure os botões ou as setas do teclado; + e − para o zoom. Só aparece nas câmeras marcadas com **Tem PTZ** no cadastro e que respondem a ele.
- Tipos aceitos: câmeras do aplicativo Guard Home (`/media/video1`), do VMS (Xiongmai) e do CareCam (YGTek, `/profile0`).
- As senhas ficam no Gerenciador de Credenciais do Windows, nunca no arquivo de cadastro.
- Exporta e importa todas as configurações, com as senhas, em um arquivo cifrado por uma senha sua (Argon2id e XChaCha20-Poly1305).
- Se a câmera recusar a senha, o programa para de tentar, para não bloquear a conta.

O vídeo chega por RTSP, que não é criptografado: use só na rede de casa.

## Instalação

Baixe `DigiVigCam-Setup-X.Y.Z.exe` em [Releases](https://github.com/aagsf1/DigiVigCam/releases). O programa ainda está em teste e não tem assinatura digital, por isso o Windows pode avisar que o editor é desconhecido. As mudanças de cada versão estão no [CHANGELOG](CHANGELOG.md).

Desenvolvimento: `cargo test` e `cargo run --example servir` (abre a tela em 127.0.0.1). Licença MIT.
