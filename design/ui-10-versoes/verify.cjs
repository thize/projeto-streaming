// Verificação das 10 interfaces: node design/ui-10-versoes/verify.cjs [--shots <pasta>]
// Precisa de Playwright (ou playwright-core) e do Google Chrome. PLAYWRIGHT_MODULE aponta outro caminho.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')

function loadPlaywright() {
  const root = path.resolve(__dirname, '../..')
  const tries = [process.env.PLAYWRIGHT_MODULE, 'playwright', 'playwright-core', path.join(root, 'web/node_modules/playwright-core')]
  try {
    const common = execFileSync('git', ['rev-parse', '--path-format=absolute', '--git-common-dir'], { cwd: __dirname, encoding: 'utf8' }).trim()
    tries.push(path.join(path.dirname(common), 'web/node_modules/playwright-core'))
  } catch {}
  for (const t of tries.filter(Boolean)) {
    try { return require(t) } catch {}
  }
  throw new Error('Playwright não encontrado. Instale em web/ (npm i) ou defina PLAYWRIGHT_MODULE.')
}

const FILE = path.join(__dirname, 'index.html')
const SHOTS = process.argv.includes('--shots') ? process.argv[process.argv.indexOf('--shots') + 1] : null
const VIEWS = ['cliente', 'host', 'sessao', 'config', 'logs']
const PASS = 'Permite que novos clientes pareiem sozinhos na primeira conexão, sem digitar PIN.'
const LOCK_TOAST = 'Mouse liberado — clique na tela ou pressione Ctrl+Alt+Shift+Z para capturar'

;(async () => {
  const bytes = fs.statSync(FILE).size
  assert.ok(bytes < 460 * 1024, `arquivo com ${bytes} bytes passa de 460 KB`)
  const html = fs.readFileSync(FILE, 'utf8')
  assert.ok(!/<img\b/i.test(html), 'há <img> no HTML')
  assert.ok(!/\b100vh\b/.test(html), 'há 100vh no HTML')
  assert.ok(!/\bfetch\(|XMLHttpRequest|WebSocket\(/.test(html), 'há chamada de rede no HTML')

  const { chromium } = loadPlaywright()
  const browser = await chromium.launch({ channel: 'chrome', headless: true }).catch(() => chromium.launch({ headless: true }))
  const errors = []
  const external = new Set()
  let checks = 0
  const ok = (cond, label) => { checks++; assert.ok(cond, label) }
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 860 }, colorScheme: 'light' })
    await context.addInitScript(() => {
      window.__clip = []
      Object.defineProperty(navigator, 'clipboard', { value: { writeText: async v => { window.__clip.push(v) }, readText: async () => '100.101.7.22' } })
    })
    await context.route(/^https?:/, route => {
      external.add(new URL(route.request().url()).host)
      route.fulfill({ contentType: 'text/css', body: '' })
    })
    const page = await context.newPage()
    page.setDefaultTimeout(5000)
    page.on('pageerror', e => errors.push('pageerror: ' + e.message))
    page.on('console', m => { if (m.type() === 'error') errors.push('console: ' + m.text()) })
    await page.goto(pathToFileURL(FILE).href)

    const stage = sel => page.locator('#stage ' + sel).filter({ visible: true })
    const click = async sel => { await stage(sel).first().click() }
    const bar = async (a, v) => { await page.locator(`#bar [data-a="${a}"][data-v="${v}"]`).click() }
    const nav = v => click(`[data-a="nav"][data-v="${v}"]`)
    const state = fn => page.evaluate(fn)
    const reset = async () => { await bar('scenario', 'normal'); await state(() => { window.__stream.S.speed = 0.25 }) }
    const shot = async name => { if (SHOTS) await page.screenshot({ path: path.join(SHOTS, name + '.png') }) }

    // Texto crítico inteiro, nada estourando para os lados e todo controle alcançável.
    async function layout(where) {
      const problems = await page.evaluate(() => {
        const out = []
        const app = document.querySelector('#stage .app')
        const A = app.getBoundingClientRect()
        if (document.documentElement.scrollWidth > innerWidth) out.push('página ' + document.documentElement.scrollWidth + ' > ' + innerWidth)
        const name = e => e.tagName.toLowerCase() + '.' + String(e.getAttribute('class') || '').split(' ').join('.') + ' "' + (e.textContent || '').trim().slice(0, 30) + '"'
        app.querySelectorAll('*').forEach(e => {
          const s = getComputedStyle(e)
          if (/(auto|scroll)/.test(s.overflowX) && !e.matches('input,select,textarea,[data-hscroll]') && e.scrollWidth > e.clientWidth + 2) out.push('rolagem lateral ' + name(e))
        })
        app.querySelectorAll('[data-crit],button,input,select').forEach(e => {
          const r = e.getBoundingClientRect()
          if (!r.width || e.closest('[data-hscroll]')) return
          if (r.right > A.right + 1 || r.left < A.left - 1) out.push('fora da janela ' + name(e))
          if (!e.matches('[data-crit]')) return
          let box = e
          while (box && getComputedStyle(box).display === 'inline') box = box.parentElement
          if (box && box.scrollWidth > box.clientWidth + 2) out.push('texto cortado ' + name(e))
          for (let p = e.parentElement; p && p !== app; p = p.parentElement) {
            if (getComputedStyle(p).overflowX === 'visible') continue
            const P = p.getBoundingClientRect()
            if (r.right > P.right + 2 || r.left < P.left - 2) { out.push('texto escondido ' + name(e)); break }
          }
        })
        return [...new Set(out)].slice(0, 6)
      })
      ok(!problems.length, `${where}: ${problems.join(' | ')}`)
    }
    async function reachable(where) {
      const blocked = await page.evaluate(() => {
        const toasts = window.__stream.S.toasts.splice(0)
        if (toasts.length) window.__stream.render()
        const out = []
        document.querySelectorAll('#stage .app :is(button,input,select)').forEach(e => {
          if (e.disabled || !e.getBoundingClientRect().width) return
          e.scrollIntoView({ block: 'center', inline: 'nearest' })
          const r = e.getBoundingClientRect()
          const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)
          if (!hit || !(e === hit || e.contains(hit) || hit.closest('label')?.contains(e))) out.push((e.getAttribute('data-a') || e.getAttribute('data-i') || e.tagName) + ' coberto por ' + (hit ? hit.className : 'nada'))
        })
        document.querySelectorAll('#stage .app *').forEach(e => { if (e.scrollTop) e.scrollTop = 0; if (e.scrollLeft) e.scrollLeft = 0 })
        window.scrollTo(0, 0)
        return [...new Set(out)].slice(0, 6)
      })
      ok(!blocked.length, `${where}: ${blocked.join(' | ')}`)
    }
    async function canvasAlive(where) {
      await page.waitForFunction(() => {
        const c = document.querySelector('#stage .stage canvas')
        if (!c || !c.clientWidth || !c.clientHeight || !c.width) return false
        const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data
        for (let i = 0; i < d.length; i += 4001 * 4) if (d[i] + d[i + 1] + d[i + 2] > 40) return true
        return false
      }, null, { timeout: 4000 }).catch(() => assert.fail(where + ': canvas vazio'))
      checks++
    }

    // Galeria
    ok(await page.locator('#gallery .g-card').count() === 10, 'galeria não mostra 10 cartões')
    for (let n = 1; n <= 10; n++) ok((await page.locator(`#gallery .g-card .pv-wrap .app.v${n}`).innerText()).length > 80, `prévia ${n} vazia`)
    await shot('galeria')
    await page.locator('#gallery .g-open').nth(2).click()
    ok(await stage('.app.v3').count() === 1, 'cartão da galeria não abre o conceito')

    for (let n = 1; n <= 10; n++) {
      const tag = `conceito ${n}`
      await bar('ver', n)
      await reset()
      ok(await stage(`.app.v${n}`).count() === 1, tag + ' não abriu')

      // 1. Todas as superfícies, sem sessão e com sessão
      for (const v of VIEWS) {
        await nav(v)
        ok(await stage(`.app[data-view="${v}"]`).count() === 1, `${tag}: ${v} não abriu`)
        ok((await stage('.app').innerText()).trim().length > 120, `${tag}: ${v} vazio`)
        await layout(`${tag}/${v}`)
        await reachable(`${tag}/${v}`)
      }

      // 2. Permissões do Host
      await nav('host')
      ok((await stage('[data-host-status]').first().innerText()).includes('Recebendo conexões'), tag + ': estado inicial do host')
      ok((await stage('.app').innerText()).includes(PASS), tag + ': texto da senha permanente incompleto')
      for (const [label, ip] of [['LAN', '192.168.1.27'], ['Tailscale', '100.124.34.69'], ['IPv6', 'fd7a:115c:a1e0::5f28:2246'], ['UDP', '4343']]) {
        await click(`.ipc[data-v="${ip}"]`)
        ok(await state(() => window.__clip.at(-1)) === ip, `${tag}: chip ${label} copiou valor errado`)
        ok((await stage(`.ipc[data-v="${ip}"]`).first().innerText()).includes('Copiado!'), `${tag}: chip ${label} sem retorno`)
      }
      for (const perm of ['screen', 'access']) {
        await click(`[data-a="perm"][data-v="${perm}"]`)
        const badges = await stage('[data-host-status]').allInnerTexts()
        ok(badges.length && badges.every(t => t.includes('Permissão necessária') && !t.includes('Recebendo')), `${tag}: selo mentindo sem ${perm}: ${badges}`)
        ok(await stage('[data-perm-banner]').count() >= 1, `${tag}: sem aviso de ${perm}`)
        for (const a of ['sysOpen', 'recheck', 'reopen']) ok(await stage(`[data-perm-banner] [data-a="${a}"]`).count() >= 1, `${tag}: aviso sem ${a}`)
        await layout(`${tag}/host sem ${perm}`)
        await click(`[data-a="perm"][data-v="${perm}"]`)
      }
      await click('[data-a="perm"][data-v="screen"]')
      await click('[data-a="perm"][data-v="access"]')
      if (await stage('[data-a="permModal"]').count()) ok((await stage('[data-a="permModal"]').first().innerText()).includes('2'), tag + ': botão Permissões sem contador')
      await shot(`v${n}-host-sem-permissao`)

      // 3. Conectar: cinco etapas, sessão e canvas
      await reset()
      await nav('cliente')
      await click('[data-a="connect"][data-id="gamer"]')
      ok(await stage('[data-stepper]').count() >= 1, tag + ': sem etapas de conexão')
      ok(await stage('[data-stepper] li').count() === 5, tag + ': etapas diferentes de 5')
      await click('[data-stepper] [data-a="cancel"]')
      ok(await state(() => !window.__stream.S.conn), tag + ': cancelar não cancelou')
      await click('[data-a="connect"][data-id="gamer"]')
      await stage('.app[data-view="sessao"] .stage canvas').first().waitFor()
      await canvasAlive(tag)
      await layout(`${tag}/sessão ativa`)
      await reachable(`${tag}/sessão ativa`)
      await shot(`v${n}-sessao`)

      // 4. Mouse Lock por botão, atalho e clique no vídeo
      const locked = () => state(() => window.__stream.S.session.locked)
      const cursor = () => page.locator('#stage .stage').evaluate(e => getComputedStyle(e).cursor)
      ok(await locked() && await cursor() === 'none', tag + ': não começa capturado')
      await click('[data-a="lockToggle"][data-lock]')
      ok(!(await locked()) && await cursor() !== 'none', tag + ': botão não liberou o mouse')
      ok((await stage('.toast').allInnerTexts()).includes(LOCK_TOAST), tag + ': sem aviso de mouse liberado')
      await page.keyboard.press('Control+Alt+Shift+KeyZ')
      ok(await locked() && await cursor() === 'none', tag + ': atalho não capturou')
      await page.keyboard.press('Control+Alt+Shift+KeyZ')
      ok(!(await locked()), tag + ': atalho não liberou')
      ok((await stage('[data-lockhint]').innerText()).includes('Mouse liberado'), tag + ': sem dica no vídeo')
      await page.locator('#stage .stage canvas').click({ position: { x: 60, y: 140 } })
      ok(await locked(), tag + ': clique no vídeo não recapturou')

      // 5. Atalhos e controles da sessão
      const s = () => state(() => ({ ...window.__stream.S.session }))
      const before = await s()
      for (const k of ['KeyO', 'KeyM', 'KeyX', 'KeyK']) await page.keyboard.press('Control+Alt+Shift+' + k)
      await page.keyboard.press('F8')
      const after = await s()
      ok(after.hud !== before.hud && after.mouse !== before.mouse && after.full && after.sysKeys !== before.sysKeys && after.mic !== before.mic, tag + ': atalhos da sessão')
      ok(await stage('.app.fs').count() === 1, tag + ': sem tela cheia')
      await click('.fsbar [data-a="full"]')
      await page.keyboard.press('Control+Alt+Shift+KeyO')
      ok(await stage('[data-hud]').count() === 1, tag + ': HUD não voltou')
      await click('[data-a="codec"][data-v="AV1"]')
      ok((await stage('[data-hud]').innerText()).includes('AV1'), tag + ': codec não trocou')
      await click('[data-a="webcam"]')
      await click('[data-a="clipOpen"]')
      await click('.modal [data-a="clipSend"]')
      await click('[data-a="apps"]')
      await click('[data-a="app"][data-v="Blender"]')
      ok((await s()).app === 'Blender' && (await s()).webcam, tag + ': biblioteca ou webcam')

      // 6. Tela preta: watchdog e recuperação
      await click('[data-a="codec"][data-v="HEVC"]')
      await click('[data-black]')
      await stage('[data-watchdog]').waitFor()
      ok(await stage('[data-watchdog] [data-a="recover"]').count() === 2, tag + ': watchdog sem botões de recuperação')
      ok(/0 quadros/i.test(await stage('[data-watchdog]').innerText()), tag + ': watchdog sem diagnóstico')
      await layout(`${tag}/watchdog`)
      await shot(`v${n}-watchdog`)
      await click('[data-watchdog] [data-a="recover"][data-v="h264"]')
      await stage('.wd').waitFor({ state: 'detached' })
      const fixed = await s()
      ok(fixed.codec === 'H.264' && fixed.chroma === '4:2:0' && !fixed.wd, tag + ': recuperação H.264 4:2:0')
      await click('[data-a="disconnect"]')
      ok(await state(() => !window.__stream.S.session), tag + ': não desconectou')

      // 7. Cenários da barra
      await bar('scenario', 'black')
      await stage('[data-watchdog]').waitFor()
      await click('[data-watchdog] [data-a="recover"][data-v="raw1"]')
      await stage('.wd').waitFor({ state: 'detached' })
      ok((await s()).transport.includes('RAW1'), tag + ': recuperação RAW1')

      await bar('scenario', 'perm')
      if (n !== 10) await bar('permSide', 'host')
      ok((await stage('[data-host-status]').first().innerText()).includes('Permissão necessária'), tag + ': cenário sem permissão no host')
      ok(await stage('[data-perm-banner]').count() >= 1, tag + ': cenário sem aviso no host')
      await layout(`${tag}/cenário permissão host`)
      await shot(`v${n}-cenario-permissao-host`)
      if (n !== 10) await bar('permSide', 'client')
      await stage('[data-error="CAP0"]').first().waitFor()
      for (const a of ['sysOpen', 'retry', 'report', 'openLogs']) ok(await stage(`[data-error] [data-a="${a}"]`).count() >= 1, `${tag}: erro CAP0 sem ${a}`)
      await layout(`${tag}/cenário permissão cliente`)
      await shot(`v${n}-cenario-permissao-cliente`)

      await bar('scenario', 'pin')
      ok(await stage('[data-pairing] .pinbox').count() === 4 && await stage('[data-pairing] [role="switch"]').count() === 6, tag + ': pedido de PIN incompleto')
      ok(await stage('[data-pairing] [data-a="approve"]').first().isDisabled(), tag + ': autoriza sem PIN')
      await stage('[data-pairing] .pinbox').first().pressSequentially('1111', { delay: 30 })
      await click('[data-pairing] [data-a="approve"]')
      ok((await stage('[data-pairing]').innerText()).includes('PIN incorreto'), tag + ': PIN errado aceito')
      await layout(`${tag}/pareamento`)
      await shot(`v${n}-pin`)
      await click('[data-pairing] [data-a="pinFill"]')
      await click('[data-pairing] [data-a="approve"]')
      ok(await state(() => window.__stream.S.devices.length === 4 && !window.__stream.S.pairing), tag + ': pareamento não concluiu')

      await bar('scenario', 'live')
      await canvasAlive(tag + ' (cenário Em Sessão)')

      // 8. Todos os erros do simulador
      await reset()
      const keys = await state(() => Object.keys(window.__stream.VERSIONS && { CAP0: 1, ACC0: 1, NET0: 1, BLK0: 1, FW43: 1, BSY0: 1, PINX: 1, PWDX: 1, REV0: 1, LIM0: 1 }))
      await nav('cliente')
      for (const key of keys) {
        await click('[data-a="errMenu"]')
        await click(`[data-a="simErr"][data-v="${key}"]`)
        ok(await stage(`[data-error="${key}"]`).count() === 1, `${tag}: erro ${key} não apareceu`)
        ok(await stage(`[data-error="${key}"] .errc-actions button`).count() >= 1, `${tag}: erro ${key} sem ação`)
        ok(await stage(`[data-error="${key}"] [data-a="report"]`).count() === 1 && await stage(`[data-error="${key}"] [data-a="openLogs"]`).count() === 1, `${tag}: erro ${key} sem relatório/logs`)
        await layout(`${tag}/erro ${key}`)
        await click(`[data-error="${key}"] header [data-a="errClose"]`)
      }

      // 9. Cliente: favorito, renomear, esquecer, IP, senha, PIN e perfil
      await reset()
      await nav('cliente')
      if (n !== 3) await click('[data-a="fav"][data-id="office"]')
      else { await click('[data-a="deckSel"][data-id="office"]'); await click('.d3-main [data-a="fav"]') }
      ok(await state(() => window.__stream.S.computers.find(c => c.id === 'office').fav), tag + ': favorito')
      await click('[data-a="rename"][data-id="office"]')
      await stage('.modal input').fill('Estação Azul')
      await page.keyboard.press('Enter')
      ok((await stage('.app').innerText()).toUpperCase().includes('ESTAÇÃO AZUL'), tag + ': renomear')
      await click('[data-a="forget"][data-id="office"]')
      await click('.modal [data-a="forgetYes"]')
      ok(await state(() => window.__stream.S.computers.length === 3), tag + ': esquecer')
      await click('[data-a="profile"][data-v="game"]')
      ok(await state(() => { const c = window.__stream.S.cfg.client; return !c.yuv444 && c.mouse === 'rel' && c.fec && c.fps === 120 }), tag + ': perfil Jogos')
      await stage('[data-i="ipAddr"]').first().fill('300.1.1.1')
      await click('[data-a="ipConnect"]')
      ok((await stage('.ipform .err-text').first().innerText()).includes('IPv4 inválido'), tag + ': validação de IPv4')
      await stage('[data-i="ipAddr"]').first().fill('fd7a:115c:a1e0::zz')
      await click('[data-a="ipConnect"]')
      ok((await stage('.ipform .err-text').first().innerText()).includes('IPv6 inválido'), tag + ': validação de IPv6')
      await stage('[data-i="ipAddr"]').first().fill('192.168.1.99')
      await click('[data-a="ipConnect"]')
      ok(await stage('.modal .bigpin b').count() === 4, tag + ': IP novo não pede PIN')
      await click('.modal [data-a="pairCancel"]')
      await click('[data-a="pwOpen"][data-id="sala"]')
      await stage('.modal input').fill('erro')
      await click('.modal [data-a="pwSubmit"]')
      ok((await stage('.modal').innerText()).includes('incorreta'), tag + ': senha errada aceita')
      await stage('.modal input').fill('casa-2026')
      await click('.modal [data-a="pwSubmit"]')
      await stage('.app[data-view="sessao"] .stage').first().waitFor()
      await click('[data-a="disconnect"]')
      await click('[data-a="pairStart"][data-id="ana"]')
      await click('.modal [data-a="pairSim"]')
      await stage('.app[data-view="sessao"] .stage').first().waitFor()
      await click('[data-a="disconnect"]')

      // 10. Host: senha, dispositivos, pausa
      await reset()
      await nav('host')
      await click('[data-a="passRemove"]')
      ok((await stage('.app').innerText()).includes('Desativada'), tag + ': remover senha')
      await click('[data-a="passOpen"]')
      await stage('.modal input').fill('nova-senha')
      await page.keyboard.press('Enter')
      ok(await state(() => window.__stream.S.password === 'nova-senha'), tag + ': definir senha')
      await click('[data-a="grant"][data-v="webcam"]')
      ok(await state(() => window.__stream.S.devices[0].grants.webcam), tag + ': permissão por aparelho')
      await click(n === 4 ? '[data-a="revoke"][data-id="ipad"]' : '[data-a="revoke"]')
      await click('.modal [data-a="revokeYes"]')
      ok(await state(() => window.__stream.S.devices.length === 2), tag + ': revogar')
      await click('[data-a="pause"]')
      ok((await stage('[data-host-status]').first().innerText()).includes('Pausado'), tag + ': pausar')
      await click('[data-a="pause"]')

      // 11. Configurações (dois escopos) e logs
      await nav('config')
      if (n === 10) ok(await stage('.s10-cfg .pane').count() === 2, tag + ': escopos lado a lado')
      else {
        await click('[data-a="scope"][data-v="host"]')
        ok((await stage('.app').innerText()).includes('Monitor'), tag + ': escopo Host')
        await layout(`${tag}/config host`)
        await click('[data-a="scope"][data-v="client"]')
      }
      await nav('logs')
      const count = await state(() => window.__stream.S.logs.length)
      await click('[data-a="debug"]')
      ok(await state(() => window.__stream.S.logs.length) > count, tag + ': log não cresce')
      for (const f of ['warn', 'error', 'debug', 'info', 'all']) await click(`[data-a="logFilter"][data-v="${f}"]`)
      ok((await stage('.app').innerText()).includes('Senhas, PINs e clipboard redigidos'), tag + ': selo de privacidade')
      await click('[data-a="exportLog"]')
      ok((await stage('.modal pre').innerText()).includes('Stream 0.2.1'), tag + ': exportar .log')
      await click('.modal [data-a="copyLog"]')
      await state(() => { window.__stream.S.speed = 0.05 })
      await click('[data-a="diagRun"]')
      await page.waitForFunction(() => window.__stream.S.diag.res.length === 20 && !window.__stream.S.diag.running)
      ok((await stage('.diag pre').innerText()).includes('"schema": 1'), tag + ': JSON do diagnóstico')
      await layout(`${tag}/diagnóstico`)
      await shot(`v${n}-logs`)

      // 12. Windows
      await bar('plat', 'win')
      await nav('host')
      const text = await stage('.app').innerText()
      ok(/Este PC/i.test(text) && text.includes('DXGI') && !/Este Mac/i.test(text), tag + ': moldura Windows')
      ok(await stage('.wc').count() >= 1 && await stage('.tl').count() === 0, tag + ': controles de janela')
      for (const v of VIEWS) { await nav(v); await layout(`${tag}/windows/${v}`) }
      await bar('plat', 'mac')
      console.log(`✓ ${tag} · ${await state(() => window.__stream.VERSIONS[window.__stream.S.version].name)}`)
    }

    // Recursos próprios de alguns conceitos
    await reset()
    await bar('ver', 4)
    await nav('cliente')
    await page.keyboard.press('Meta+KeyK')
    await stage('.pal input').fill('jogos')
    await page.keyboard.press('Enter')
    ok(await state(() => window.__stream.S.profile === 'game'), 'paleta ⌘K não executa')
    await page.keyboard.press('Control+KeyK')
    await stage('.pal input').fill('conectar pc gamer')
    await page.keyboard.press('Enter')
    await stage('.app[data-view="sessao"]').waitFor()
    await reset()
    await nav('cliente')
    const header = () => stage('th:has([data-v="name"][data-id="l4pc"])')
    for (const want of ['ascending', 'descending', null]) {
      await click('[data-a="sort"][data-id="l4pc"][data-v="name"]')
      ok(await header().getAttribute('aria-sort') === want, 'ordenação da tabela: ' + want)
    }
    await page.keyboard.press('KeyG')
    await page.keyboard.press('KeyH')
    ok(await stage('.app[data-view="host"]').count() === 1, 'atalho G H')

    await bar('ver', 9)
    await nav('cliente')
    await stage('[data-i="query"]').fill('workstation')
    await page.keyboard.press('Enter')
    await stage('.app[data-view="sessao"]').waitFor()
    ok(await state(() => window.__stream.S.session.hostId === 'office'), 'busca do popover não conecta')

    await reset()
    await bar('ver', 10)
    ok(await stage('.pane.cli').count() === 1 && await stage('.pane.hst').count() === 1, 'dupla não mostra os dois lados')
    await click('[data-a="connect"][data-id="gamer"]')
    await stage('.app[data-view="sessao"] .stage').first().waitFor()
    ok((await stage('[data-host-status]').first().innerText()).includes('Em sessão'), 'dupla: host não reage à sessão')
    await click('[data-a="perm"][data-v="screen"]')
    await stage('[data-watchdog]').waitFor()
    ok((await stage('[data-watchdog]').innerText()).includes('CAP0'), 'dupla: cliente não reage à permissão')
    await shot('v10-dupla-reagindo')

    // Navegação da vitrine e temas
    await reset()
    await bar('ver', 1)
    await page.locator('body').press('ArrowRight')
    ok(await stage('.app.v2').count() === 1, 'seta direita')
    await page.locator('body').press('ArrowLeft')
    await page.locator('body').press('Alt+Digit0')
    ok(await stage('.app.v10').count() === 1, 'Alt+0')
    await bar('theme', 'dark')
    ok(await state(() => document.documentElement.dataset.theme) === 'dark', 'tema escuro')
    await bar('ver', 2)
    ok(await stage('.app.v2[data-mode="light"]').count() === 1, 'cores originais deveriam manter o 02 claro')
    await page.locator('#bar [data-a="native"]').click()
    for (const theme of ['dark', 'light']) {
      await bar('theme', theme)
      for (let n = 1; n <= 10; n++) {
        await bar('ver', n)
        ok(await stage(`.app.v${n}[data-mode="${theme}"]`).count() === 1, `conceito ${n} não segue o tema ${theme}`)
        for (const v of ['cliente', 'host']) {
          await nav(v)
          await layout(`conceito ${n}/${theme}/${v}`)
          await shot(`tema-${theme}-v${n}-${v}`)
        }
      }
    }
    await page.reload()
    ok(await state(() => document.documentElement.dataset.theme) === 'light', 'tema não foi lembrado')
    await bar('theme', 'system')
    await page.locator('#bar [data-a="native"]').click()

    // Larguras menores (visualizador embutido e janela pequena): nada cortado, nenhuma palavra partida ao meio
    const clipped = () => state(() => {
      const app = document.querySelector('#stage .app'), out = []
      const visible = e => { const s = getComputedStyle(e), r = e.getBoundingClientRect(); return r.width > 1 && r.height > 1 && s.visibility !== 'hidden' && +s.opacity > 0.05 }
      const name = e => `${e.tagName.toLowerCase()} «${e.textContent.trim().replace(/\s+/g, ' ').slice(0, 30)}»`
      for (const e of app.querySelectorAll('button,input,select,h1,h2,h3,h4,td,th,label,b,strong,em,small,p,span,a,code')) {
        if (!visible(e) || e.closest('.sr-only,[aria-hidden="true"]')) continue
        const r = e.getBoundingClientRect()
        for (let a = e.parentElement; a && a !== document.body; a = a.parentElement) {
          const ox = getComputedStyle(a).overflowX
          if (ox === 'visible') continue
          if (ox !== 'hidden' && ox !== 'clip' && a.scrollWidth > a.clientWidth + 2) break
          const box = a.getBoundingClientRect()
          if (r.right > box.right + 2 || r.left < box.left - 2) { out.push('cortado: ' + name(e)); break }
        }
      }
      for (const e of app.querySelectorAll('button,.badge')) if (visible(e) && e.scrollWidth > e.clientWidth + 2) out.push('texto maior que o controle: ' + name(e))
      const walk = document.createTreeWalker(app, NodeFilter.SHOW_TEXT)
      for (let t; (t = walk.nextNode());) {
        const el = t.parentElement
        if (!visible(el) || el.closest('.sr-only,pre')) continue
        const words = /[^\s\-/:.@_+→·]{3,}/g
        for (let m; (m = words.exec(t.data));) {
          const range = document.createRange()
          range.setStart(t, m.index)
          range.setEnd(t, m.index + m[0].length)
          const tops = [...range.getClientRects()].map(x => x.top)
          if (tops.length > 1 && Math.max(...tops) - Math.min(...tops) > 5) out.push(`palavra partida: ${m[0]} em ${name(el)}`)
        }
      }
      return out
    })
    for (const [width, platform] of [[1024, 'mac'], [900, 'mac'], [760, 'mac'], [760, 'win']]) {
      await page.setViewportSize({ width, height: 860 })
      await bar('plat', platform)
      for (let n = 1; n <= 10; n++) {
        await bar('ver', n)
        for (const v of VIEWS) {
          if (v === 'sessao') await state(() => window.__stream.A.startDemo())
          else await nav(v)
          await page.waitForTimeout(200)
          const where = `${width}px/${platform}: conceito ${n}/${v}`
          ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${where} estoura a página`)
          const bad = await clipped()
          ok(bad.length === 0, `${where}: ${bad.slice(0, 5).join(' | ')}`)
        }
        await nav('host')
        await shot(`w${width}-${platform}-v${n}-host`)
      }
    }

    ok([...external].every(h => h === 'fonts.googleapis.com'), 'rede externa inesperada: ' + [...external])
    assert.deepEqual(errors, [])
    console.log(`\nOK · ${checks} verificações · 10 conceitos + galeria · ${(bytes / 1024).toFixed(1)} KB · 0 console.error · 0 pageerror`)
  } catch (e) {
    if (errors.length) console.error(errors.join('\n'))
    throw e
  } finally {
    await browser.close()
  }
})().catch(e => { console.error(e.stack || e.message); process.exitCode = 1 })
