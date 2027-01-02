# Histórico de versões

A versão do programa é a do `Cargo.toml` (X.Y.Z). Cada versão nova tem uma release com a tag `vX.Y.Z`; se a versão não mudar, o fluxo não publica outra release. Enquanto o primeiro número for 0, o programa está em teste.

## 0.8.14 (2027-01-02)

Feita a partir da 0.8.12, com uma única mudança. O número 0.8.13 foi pulado e não existe como versão.

- Mudou: o alto da tela passou de seis para **quatro botões**: **Tela cheia**, **Gravações** (antes, Abrir gravações), **Câmeras** e **Ferramentas**. O menu Ferramentas reúne **Testar transmissão**, **Medir atraso** e **Exportar e importar**. Nenhuma função foi retirada, e as teclas F11 e M continuam valendo.

## 0.8.12 (2027-01-02)

Feita a partir da 0.8.11, com uma única mudança.

- Novo: ao exportar as configurações, a janela **Salvar como** do Windows deixa **escolher a pasta e o nome do arquivo**. Ela começa em Downloads e depois lembra a última pasta usada. Cancelar não grava nada, e o vídeo e as gravações seguem com ela aberta.

## 0.8.11 (2027-01-02)

Feita a partir da 0.8.10, com uma única mudança.

- Mudou: os avisos de câmera fora do ar ficaram **mais rápidos**: cerca de 20 segundos depois da queda, em vez de 1 minuto, e cerca de 10 segundos depois que a câmera volta a responder na rede. Com a janela oculta, a porta das câmeras que não gravam é conferida a cada 5 segundos, em vez de 20.
- Uma câmera que sumiu da rede é reconectada assim que reaparece; antes, a espera entre as tentativas chegava a 30 segundos.
- Nos primeiros 40 segundos depois de abrir o programa ou de o computador sair da suspensão, não há aviso de queda. A partir da terceira queda em 30 minutos, a volta só é avisada depois de 5 minutos no ar.

## 0.8.10 (2027-01-02)

Feita a partir da 0.8.9.

- Novo: opção **Gravar o som** no cadastro de cada câmera, para as gravações pelo botão e contínuas. Vem desligada. O som vai para o arquivo como a câmera envia, em G.711, sem conversão: toca no VLC, mas pode ficar mudo em outros reprodutores.
- Mudar a opção não interrompe o vídeo na tela; uma gravação em andamento continua em outro arquivo.
- Se a câmera não tiver som em G.711, ou cair seguidamente ao enviá-lo, a gravação segue só com a imagem e mostra **(sem som)**.
- Novo: a **versão do programa** aparece ao lado do nome, no alto da tela.

## 0.8.9 (2027-01-02)

Feita a partir da 0.8.8, com uma única mudança.

- Novo: o Windows **avisa quando uma câmera cai**, depois de 1 minuto sem sinal, e avisa de novo quando ela volta, também com o programa na bandeja. Quedas mais curtas, em que o programa reconecta sozinho, não geram aviso, e várias câmeras que caem juntas geram um só. Se a câmera estava gravando, o aviso diz que a gravação dela parou.
- Ao pousar o mouse no ícone da bandeja, aparecem as câmeras que estão fora do ar.
- Com a janela oculta, as câmeras que não gravam continuam sem transmitir vídeo. Para saber se estão no ar, o programa só confere, a cada 20 segundos, se a porta de vídeo delas atende, sem enviar usuário nem senha. Uma câmera travada que ainda atenda na rede só é percebida com a janela aberta ou gravando.

## 0.8.8 (2027-01-02)

Feita a partir da 0.8.6, só com mudanças nos controles sobre a imagem. A 0.8.7 não foi publicada.

- Mudou: o botão **Gravar** passou para o canto inferior direito de cada câmera. Com o mouse parado ele some e, no mosaico, o **ponto vermelho** ocupa o lugar dele se a câmera estiver gravando. Ao mexer o mouse, o botão volta, como **Parar** na gravação manual.
- O quadro de **Medir atraso** subiu um pouco para não cobrir o botão, e nomes longos de câmera são abreviados.
- Corrigido: o botão **Gravar** ficava na tela quando, depois de clicar nele, se usava uma tecla como G, Esc ou F11. O mesmo valia para os outros controles. A tecla Tab continua a mostrá-los.
- Corrigido: o aviso **Voltar ao mosaico (Esc)** ficava sobre a imagem da câmera em tela cheia com o mouse parado. Ele e o aviso **Tela cheia**, no mosaico, foram retirados; o clique na imagem, o ícone do canto e a tecla Esc funcionam como antes.

## 0.8.6 (2027-01-02)

Feita a partir da 0.8.5, com uma única mudança.

- Novo: no mosaico, um **ponto vermelho** no canto inferior direito marca as câmeras que estão gravando, pelo botão ou de forma contínua, também com os controles ocultos. Na câmera ampliada ele não aparece.

## 0.8.5 (2027-01-02)

Feita a partir da 0.8.4, com uma única mudança.

- Novo: opção **Tem PTZ (movimento)** no cadastro de cada câmera. Desmarcada, os controles de movimento não aparecem e o programa não consulta a câmera sobre eles. Mudar a opção não interrompe o vídeo nem a gravação.
- Câmeras já cadastradas ou importadas da 0.8.4 vêm marcadas, menos as do tipo CareCam (YGTek), que o programa ainda não move. A opção vai no arquivo exportado.

## 0.8.4 (2027-01-02)

- Novo: **Exportar e importar** as configurações, para usar as mesmas câmeras em outro computador. O arquivo leva o cadastro, as senhas das câmeras e os ajustes de gravação, cifrado com uma senha de pelo menos 12 caracteres escolhida na hora. Sem essa senha não há como abri-lo.
- Importar substitui o cadastro do computador de destino. Se a pasta das gravações do arquivo não existir nele, vale a pasta padrão.
- As gravações e a opção **Iniciar com o Windows** não vão no arquivo.

## 0.8.3 (2027-01-01)

Feita a partir da 0.8.2, com uma única mudança.

- Novo: tipo **CareCam (YGTek)**, para câmeras com vídeo em `/profile0` e `/profile1`. Se o vídeo secundário não abrir, o mosaico usa o principal. O programa ainda não move este tipo de câmera.

## 0.8.2 (2027-01-01)

Versão de teste, feita a partir da 0.8.1 com uma única mudança, depois que o Kaspersky barrou a 0.9.0.

- Novo: **mosaico em tela cheia**, pelo botão **Tela cheia** ou pela tecla F11. Clicar numa câmera abre só ela; Esc volta ao mosaico em tela cheia e, nele, Esc ou F11 volta à janela.

## 0.8.1 (2027-01-01)

- No mosaico, como na tela cheia, nome, Gravar, a indicação de gravação contínua e o botão de tela cheia aparecem ao mexer o mouse e somem 3 segundos depois que ele para. Avisos de falha continuam visíveis.

## 0.8.0 (2027-01-01)

- Novo: fechar a janela no X deixa o programa rodando na **bandeja do sistema**, perto do relógio, e as gravações continuam. Duplo clique no ícone reabre a janela; botão direito → **Sair** encerra de fato. Com a janela oculta, o vídeo ao vivo para, para poupar o computador e a rede.
- Novo: opção **Iniciar com o Windows**, no menu do ícone da bandeja. Vem desligada; ligada, o programa abre direto na bandeja ao entrar no Windows. Desinstalar remove a opção.
- Abrir o programa quando ele já está rodando mostra a janela existente, em vez de iniciar outro.

## 0.7.2 (2027-01-01)

- Em tela cheia, a imagem fica limpa: nome, Gravar, movimento e o botão de sair aparecem ao mexer o mouse e somem 3 segundos depois que ele para. Setas, +, −, G e Esc funcionam com tudo oculto. Avisos de falha continuam visíveis.
- Corrigido: câmera que só cai no mosaico. Depois de quatro quedas seguidas do vídeo secundário, o mosaico passa a usar o vídeo principal dela, que exige um pouco mais do computador.
- Corrigido: abrir ou fechar a tela cheia de uma câmera que recusou a senha repetia o login recusado. Agora ele só é repetido quando você salva o cadastro.
- Salvar o cadastro sem mudanças não regrava o arquivo nem as senhas no Windows; só tenta conectar de novo.
- Aviso: o instalador não tem assinatura digital, e um antivírus pode bloqueá-lo. Um bloqueio já ocorreu na 0.7.0; a causa não foi comprovada, e estas correções não garantem que ele não se repita.

## 0.7.1 (2027-01-01)

- Corrigido: um pacote de vídeo com defeito derrubava a conexão, e a câmera ficava caindo e voltando. Agora ele é ignorado e o vídeo segue.
- O programa abre menos conexões: a consulta da proporção da imagem é feita uma vez por câmera, e não a cada reconexão. Câmera que cai logo depois de conectar espera até 8 segundos entre as tentativas.
- O aviso sobre a imagem só aparece depois de 5 segundos sem vídeo, diz há quanto tempo ela está parada e não chama mais qualquer queda de "sem resposta". **Medir atraso** mostra quantas quedas houve e o motivo da última.
- Na busca, câmeras que se identificam com o mesmo nome recebem o fim do IP para distingui-las.

## 0.7.0 (2027-01-01)

- Novo: **Buscar na rede**, em **Câmeras**, lista as câmeras que respondem na rede local e preenche nome, IP e tipo; falta só informar usuário e senha. A busca pergunta a todos e escuta as respostas, sem testar portas nem tentar login.

## 0.6.0 (2027-01-01)

- Novo: **gravação**. Cada câmera tem um botão **Gravar** (tecla G em tela cheia), e em **Câmeras** dá para marcar as que gravam continuamente enquanto o programa estiver aberto.
- As gravações contínuas são divididas em arquivos de 10 minutos e respeitam um limite de espaço (50 GB de início): ao atingi-lo, as mais antigas são apagadas. As feitas pelo botão nunca são apagadas pelo programa.
- Os arquivos são MP4 com o vídeo principal, sem perda de qualidade e ainda sem som. Se o programa ou o computador cair, o que já foi gravado continua legível.
- Com menos de 2 GB livres no disco, a gravação para e avisa. Enquanto grava, o programa impede a suspensão automática do computador.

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
