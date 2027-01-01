# Histórico de versões

A versão do programa é a do `Cargo.toml` (X.Y.Z). Cada versão nova tem uma release com a tag `vX.Y.Z`; se a versão não mudar, o fluxo não publica outra release. Enquanto o primeiro número for 0, o programa está em teste.

## 0.5.0 (2027-01-01)

- Novo: **controle de movimento (PTZ)** com a câmera em tela cheia. Segure os botões na tela ou as setas do teclado para mover, e + ou − para o zoom; ao soltar, a câmera para. Se a tela deixar de responder, o programa manda parar em 1 segundo.
- Os controles só aparecem nas câmeras que respondem ao controle de movimento. O programa usa o padrão ONVIF e, nas câmeras do VMS que não atendem por ele, o protocolo próprio delas, que não informa se há zoom.
- Cada câmera mostra um botão de tela cheia no canto da imagem. Clicar em qualquer ponto dela continua funcionando.

## 0.4.0 (2026-12-31)

- Novo: **Testar transmissão** mede as câmeras por cerca de um minuto e gera um texto para copiar, sem imagens, endereços nem senhas. Compara TCP e UDP e mostra, quando a câmera informa o relógio dela, quanto o vídeo já sai atrasado.
- O medidor de atraso foi para o canto inferior direito, para não cobrir o relógio da imagem, e separa a oscilação do momento da diferença acumulada desde a conexão.

## 0.3.1 (2026-12-31)

- Corrigido: imagem deformada no mosaico quando a câmera envia o vídeo secundário espremido (por exemplo, 704×576 de uma imagem 16:9). O programa consulta o vídeo principal e usa a proporção dele. A imagem aparece inteira, sem cortes, com faixas nas sobras.

## 0.3.0 (2026-12-31)

- Novo: **Medir atraso** (ou tecla M) mostra sobre cada câmera quanto tempo o programa leva entre receber e exibir a imagem, e quantos quadros o decodificador está segurando.
- Menos atraso em H.265: o programa avisa ao decodificador que os quadros chegam em ordem, para ele não segurar imagens à espera de outras. Só faz diferença em câmeras que declaram o contrário.

## 0.2.1 (2026-12-31)

- Quando a câmera recusa o login, a mensagem mostra qual usuário foi enviado e o que ela respondeu. A senha nunca aparece.
- Novo: **Mostrar senha** no cadastro, para conferir o que foi digitado antes de salvar.
- O pedido de login passa a trazer os campos na ordem mais comum, a mesma do VLC, para câmeras menos tolerantes.

## 0.2.0 (2026-12-31)

- Novo: instalador para Windows 11, só para o usuário atual, sem exigir administrador. Na desinstalação, você escolhe se quer apagar também o cadastro e as senhas.
- Corrigido: câmeras que trocam o código de login a cada pedido podiam recusar a senha certa.
- Corrigido: bloqueio temporário e acesso negado apareciam como "senha recusada". Agora cada caso tem a sua mensagem.
- Corrigido: depois de salvar o cadastro, as câmeras já abertas demoravam alguns segundos para voltar.
- O programa lê cada senha do cofre do Windows uma única vez, ao abrir. Antes, relia todas a cada mudança no cadastro, sem necessidade.
- O programa tem ícone, mostra a versão na janela Câmeras e não depende mais do Visual C++ Redistributable.

## 0.1.0 (2026-12-31)

- Primeira versão de teste, sem instalador: cadastro das câmeras, mosaico ao vivo e tela cheia.
