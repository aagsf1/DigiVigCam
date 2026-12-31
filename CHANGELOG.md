# Histórico de versões

A versão do programa é a do `Cargo.toml` (X.Y.Z). Cada versão nova tem uma release com a tag `vX.Y.Z`; se a versão não mudar, o fluxo não publica outra release. Enquanto o primeiro número for 0, o programa está em teste.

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
