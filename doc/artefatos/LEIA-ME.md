# Artefatos do Stream no git

Todo artefato do claude.ai do projeto tem a página guardada aqui, para atualizar ou publicar de novo de qualquer computador que tenha o repositório.

| Artefato | Link | Página | Dados |
|---|---|---|---|
| Stream · Auditoria | https://claude.ai/artifact/BhLyrE1hcQNjcUA57FgNvS | `auditoria-desempenho/pagina/index.html` | sem banco: tudo embutido no `index.html` (`<script id="data">`) |
| Stream · Roadmap | https://claude.ai/artifact/8HDkYrxEF2YL4cgk2rXRYZ | `roadmap/pagina/index.html` | banco do artefato, com cópia em `roadmap/db/<coleção>/<id>.json`; coleções `melhorias`, `testes` e `meta`; capabilities `db` (leitura de quem abre, escrita só de quem administra) e `user` |

## Regra

- Página nova ou alterada sai daqui: editar `<artefato>/pagina/index.html` e publicar esse arquivo no mesmo link.
- Antes de publicar de novo, ler a versão no ar: outra sessão pode ter mudado a página.
- Artefato novo ganha uma pasta aqui e uma linha na tabela.
- Numa conta nova do claude.ai, publicar sem link e trocar o endereço na tabela.

## O que é a auditoria

Leitura do commit `0b209e9` em 22/12/2026 por quatro modelos, com debate até uma lista única. As mudanças saíram depois, na branch `thize/measure-and-fix-defects`; a aba Resultado mostra a situação de cada item (campo `s` dos dados) e os números medidos. Cada item da página tem um "Detalhe técnico" com a redação combinada e os arquivos e linhas onde foi visto.

## O que é o roadmap

As 11 melhorias que deixam o PC Windows com o comportamento do Mac, com a etapa de cada uma, o antes e o depois e uma lista de conferência. O campo `etapa` das melhorias vai de 0 (na fila) a 6 (completa): 1 em execução, 2 em revisão, 3 integrada, 4 testada, 5 no app do Mac. `medido` diz que o número de "depois" foi medido, e não é só a meta. Mudou um documento no banco, a cópia em `roadmap/db/` muda junto, e `meta/info.atualizado` sobe.
