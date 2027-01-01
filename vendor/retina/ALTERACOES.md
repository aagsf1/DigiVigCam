# Alterações sobre a retina 0.4.23

Origem: https://github.com/scottlamb/retina (MIT ou Apache-2.0).

- `src/client/mod.rs`, `send`: quando a câmera já aceitou o login no DESCRIBE e depois responde 401, repete o pedido
  uma vez com o nonce novo. O DESCRIBE nunca é repetido, para não enviar duas vezes uma senha errada.
- `src/client/mod.rs`, `fill_req`: o cabeçalho de login traz `nonce` antes de `uri`, a ordem usual.
- `src/client/mod.rs`, `send`: o erro de login recusado inclui o texto da resposta da câmera.
- `src/error.rs`: `is_packet_error` separa um pacote com defeito, que pode ser ignorado, de uma conexão perdida.
- Removidos os benchmarks, exemplos e arquivos de teste.
