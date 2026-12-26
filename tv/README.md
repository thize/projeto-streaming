# Stream na TV (Samsung Tizen e LG webOS)

O aplicativo instalado na TV é um casco pequeno (`shell/`): ele pede o endereço do computador e abre `<endereço>/tv`, servido pelo próprio `stream web`. Uso e pareamento estão em [docs/32-tv-web.md](../docs/32-tv-web.md).

## Montar os pacotes

```sh
node tv/build.mjs --check   # só valida os manifestos e ícones
node tv/build.mjs           # gera dist/local/tv/ e imprime o SHA-256
```

Saídas: `dist/local/tv/tizen/`, `dist/local/tv/webos/`, `Stream-tizen-unsigned.wgt` e `local.stream.tv_1.0.0_all.ipk`. O `.wgt` sem assinatura **não instala** numa Samsung. O `.ipk` é montado pelo próprio script e ainda não foi instalado num aparelho. Com as ferramentas oficiais no PATH use `--sign [perfil]` (Tizen) e `--ares` (LG).

## Endereço do servidor

Na TV só funciona **HTTPS** com certificado em que ela confie (proxy HTTPS e `STREAM_ORIGIN`, ver [docs/25-web.md](../docs/25-web.md)). Certificado autoassinado, HTTP na rede local e `http://127.0.0.1` não servem: o último aponta para a própria TV e é aceito apenas para desenvolvimento no computador.

## Samsung (modo desenvolvedor)

1. Instale o Tizen Studio com a extensão de TV e o Samsung Certificate Extension.
2. Na TV, abra **Apps**, digite `12345`, ligue o **Developer mode**, informe o IP do computador e reinicie a TV.
3. No Certificate Manager crie um certificado **Samsung** (autor e distribuidor) incluindo o DUID da TV.
4. Troque `StreamTv01` em `tizen/config.xml` pelo identificador de pacote do seu certificado, se ele exigir outro.
5. Rode:

```sh
node tv/build.mjs --sign <perfil>
sdb connect <IP-da-TV>
sdb devices
tizen install -n <arquivo.wgt> -t <nome-da-TV> -- dist/local/tv/signed
```

## LG (Developer Mode)

1. Crie uma conta de desenvolvedor LG, instale o app **Developer Mode** na TV, entre com a conta e ligue **Dev Mode Status** e **Key Server**.
2. Instale a CLI do webOS (`npm install -g @webos-tools/cli`).
3. Rode:

```sh
ares-setup-device            # cadastre a TV com o IP mostrado no app
ares-novacom --device tv --getkey
node tv/build.mjs --ares
ares-install --device tv dist/local/tv/ares/local.stream.tv_1.0.0_all.ipk
ares-launch --device tv local.stream.tv
```

A sessão do Developer Mode expira; renove no próprio app.

## Motores por ano

Versão do Chromium embutido segundo os fabricantes. O que cada um faz de WebRTC e HEVC está **a confirmar no aparelho**.

| Plataforma | Chromium | WebRTC H.264 | WebRTC HEVC | Gamepad e vibração |
|---|---|---|---|---|
| Tizen 5.5 (2020) | M69 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |
| Tizen 6.0 (2021) | M76 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |
| Tizen 6.5 (2022) | M85 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |
| Tizen 7.0 (2023) | M94 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |
| Tizen 8.0 (2024) | M108 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |
| Tizen 9.0 (2025) | M120 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |
| webOS 5 (2020) | M68 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |
| webOS 6 (2021) | M79 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |
| webOS 22 | M87 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |
| webOS 23 | M94 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |
| webOS 24 | M108 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |
| webOS 25 | M120 | a confirmar no aparelho | a confirmar no aparelho | a confirmar no aparelho |

## Resultados por aparelho

Abra **Diagnóstico** na TV durante uma sessão e copie os valores do JSON (no computador, `window.streamTvReport()` devolve o mesmo objeto).

| Modelo | Firmware | Chromium | Codec / resolução | fps sustentado em 30 min | Quadros descartados | RTT / fila (ms) | Controle físico | Cores e mídia no controle remoto | Decisão |
|---|---|---|---|---|---|---|---|---|---|

Regra de decisão: **web** se o aparelho sustentar 60 fps por 30 minutos com o controle funcionando; senão, **SDK do fabricante**; senão, **aparelho externo**.
