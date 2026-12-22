// Verificação das duas interfaces (1 · Obsidian e 9 · Compact Popover):
//   node design/ui-10-versoes/verify.cjs [--shots <pasta>] [--zero]
// --zero roda só a suíte de geometria (nada sai do lugar ao clicar).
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
const ZERO_ONLY = process.argv.includes('--zero')
const UIS = [1, 9]
const VIEWS = ['cliente', 'host', 'sessao', 'config', 'logs']
const ERROS = ['CAP0', 'ACC0', 'NET0', 'BLK0', 'FW43', 'BSY0', 'PINX', 'PWDX', 'REV0', 'LIM0']
const PASS = 'Permite que novos clientes pareiem sozinhos na primeira conexão, sem digitar PIN.'
const LOCK_TOAST = 'Mouse liberado — clique na tela ou pressione Ctrl+Alt+Shift+Z para capturar'
const PALETA = {
  dark: { panel: '#202127', panel2: '#2b2d35', field: '#17181d', line: '#3a3c47', text: '#f0f0f4', muted: '#9b9da9', accent: '#ff6a3d', 'on-accent': '#1e0a02', ok: '#3fd68b', warn: '#f7b541', err: '#ff6b70' },
  light: { panel: '#fbfbfd', panel2: '#f0f0f4', field: '#fff', line: '#dbdce3', text: '#1a1b21', muted: '#5f616d', accent: '#c2410c', 'on-accent': '#fff', ok: '#127a48', warn: '#925b00', err: '#c62a35' }
}
const BUSCAS = ['fps', 'bitrate', 'codec', 'monitor', 'mouse', 'debug', '4:4:4', 'hdr', 'áudio', 'permissões', 'senha', 'pausar', 'ip', 'pin', 'conectar', 'diagnóstico', 'logs', 'firewall', 'tela preta', 'microfone']

// Geometria no navegador: fotografa o botão e os vizinhos da mesma barra e diz quem saiu do lugar.
const SHIFT_LIB = () => {
  const GROUPS = '.chrome,.sc-row,nav,.row,.seg,.ips,.alrt-bar,.ctl,.o1-float,.fsbar,.found-acts,.pis,.acts,.bigpin,.filters,thead'
  const ALIAS = { diagStop: 'diagRun', wake: 'connect' }
  const visible = e => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden' }
  // a região separa botões de mesma ação (a aba "Cliente" e o "Ver computadores" do meio da tela)
  const region = e => String(e.closest('#bar,nav,header,.modal,.fsbar,.empty,.stagew,.o1-stage,.o1-body,.c9-body')?.className || '').split(' ')[0]
  const base = e => [region(e), e.tagName, ALIAS[e.dataset.a] || e.dataset.a, e.dataset.id, e.dataset.v, e.dataset.i, e.dataset.c, e.type].join('|')
  const all = () => [...document.querySelectorAll('#bar button,#stage button,#stage select,#stage input')]
  const sig = e => base(e) + '#' + all().filter(x => base(x) === base(e)).indexOf(e)
  const find = k => all().filter(x => base(x) === k.split('#')[0])[+k.split('#')[1]]
  const name = e => `${e.dataset.a || e.dataset.i || e.dataset.c || e.tagName}${e.dataset.v ? '=' + e.dataset.v : ''}${e.dataset.id ? '[' + e.dataset.id + ']' : ''}`
  window.__shift = {
    visible,
    snap(el) {
      const group = el.closest(GROUPS) || el.parentElement
      const members = new Set([el, ...group.querySelectorAll('button,select,input')])
      return [...members].filter(visible).map(e => { const r = e.getBoundingClientRect(); return { k: sig(e), n: name(e), x: r.left, y: r.top, clicked: e === el } })
    },
    diff(snap) {
      const out = []
      for (const m of snap) {
        const e = find(m.k)
        if (!e || !visible(e)) continue
        const r = e.getBoundingClientRect(), dx = r.left - m.x, dy = r.top - m.y
        if (Math.abs(dx) > 1 || Math.abs(dy) > 1) out.push(`${m.clicked ? 'o próprio ' : 'vizinho '}${m.n} andou ${Math.round(dx)},${Math.round(dy)}`)
      }
      return out
    }
  }
}

// Estados varridos: em cada um, todo botão visível é clicado a partir do zero.
const SHIFT_SWEEP = () => {
  const { S, A, render } = window.__stream
  const go = v => A.nav(null, v)
  const live = () => openSession(findComp('gamer'))
  const cfg = (scope, cat) => () => { go('config'); S.settingsScope = scope; S.cat = cat }
  const states = {
    'cliente': () => go('cliente'),
    'cliente, menu de erro aberto': () => { go('cliente'); S.errMenu = true },
    'cliente com erro': () => { go('cliente'); S.err = { key: 'ACC0' } },
    'cliente com erro e detalhes': () => { go('cliente'); S.err = { key: 'CAP0' }; S.errOpen = true },
    'cliente, IP com senha errada': () => { go('cliente'); Object.assign(S.ip, { addr: '192.168.1.50', usePass: true, pass: 'erro' }) },
    'cliente, IP com senha certa': () => { go('cliente'); Object.assign(S.ip, { addr: '192.168.1.50', usePass: true, pass: 'casa-2026' }) },
    'cliente conectando': () => { go('cliente'); A.connect('office') },
    'host': () => go('host'),
    'host, permissões 2/2': () => { go('host'); S.permOpen = true },
    'host, permissões 0/2': () => { go('host'); S.perm = { screen: false, access: false }; S.permDetail = true },
    'host pareando': () => { go('host'); A.simPair() },
    'host, pareamento com PIN errado': () => { go('host'); A.simPair(); S.pairing.entered = ['1', '1', '1', '1'] },
    'host em sessão': () => { go('host'); A.simPair(); A.pairSim() },
    'host, aparelho aberto': () => { go('host'); A.selDev('ipad') },
    'host sem senha': () => { go('host'); S.password = '' },
    'host, erro em janela': () => { go('host'); S.err = { key: 'FW43' }; S.errOpen = true },
    'sessão vazia': () => go('sessao'),
    'sessão': live,
    'sessão, mouse solto': () => { live(); S.session.locked = false },
    'sessão, biblioteca': () => { live(); S.session.apps = true },
    'sessão, tela cheia': () => { live(); S.session.full = true },
    'sessão, tela preta': () => { live(); S.session.wd = { phase: 'diag', cause: 'zero' }; S.wdOpen = true },
    'ajustes Tela': cfg('client', 'Tela'),
    'ajustes Vídeo': cfg('client', 'Vídeo'),
    'ajustes Áudio': cfg('client', 'Áudio'),
    'ajustes Entrada': cfg('client', 'Entrada'),
    'ajustes Extras': cfg('client', 'Extras'),
    'ajustes Host': cfg('host', 'Host'),
    'logs': () => go('logs'),
    'logs com diagnóstico': () => { go('logs'); S.diag = { running: false, res: Array.from({ length: 20 }, (_, i) => diagSample(i)) } },
    'janela de PIN': () => { go('cliente'); A.pairStart('ana') },
    'janela de senha': () => { go('cliente'); A.pwOpen('sala'); S.modal.value = 'erro' },
    'janela de nova senha': () => { go('host'); A.passOpen(); S.modal.value = '1' },
    'janela de renomear': () => { go('cliente'); A.rename('office'); S.modal.value = '' },
    'janela de permissões': () => { go('host'); A.sysOpen(null, 'screen') },
    'janela de texto': () => { live(); A.clipOpen(); S.modal.value = '' }
  }
  const { platform, version, themePref } = S
  const setup = name => {
    applyScenario('normal')
    S.platform = platform
    S.version = version
    A.theme(null, themePref)
    S.speed = 1000
    S.permDetail = false
    states[name]()
    S.toasts = []
    render()
    document.querySelectorAll('#stage *').forEach(e => { e.style && e.style.removeProperty('--hold'); if (e.scrollTop) e.scrollTop = 0 })
    window.scrollTo(0, 0)
  }
  const targets = () => [...document.querySelectorAll('#bar button,#stage button,#stage input[type=checkbox]')].filter(e => !e.disabled && window.__shift.visible(e))
  const problems = []
  let clicks = 0
  for (const name of Object.keys(states)) {
    setup(name)
    const total = targets().length
    for (let i = 0; i < total; i++) {
      setup(name)
      const el = targets()[i]
      if (!el) continue
      el.scrollIntoView({ block: 'center', inline: 'nearest' })
      const snap = window.__shift.snap(el)
      el.click()
      S.toasts = []
      render()
      clicks++
      const moved = window.__shift.diff(snap)
      if (moved.length) problems.push(`${name} · clique em ${snap.find(m => m.clicked)?.n}: ${moved.slice(0, 3).join('; ')}`)
    }
  }
  setup('cliente')
  S.speed = 0.2
  return { clicks, problems }
}

;(async () => {
  const bytes = fs.statSync(FILE).size
  assert.ok(bytes < 460 * 1024, `arquivo com ${bytes} bytes passa de 460 KB`)
  const html = fs.readFileSync(FILE, 'utf8')
  assert.ok(!/<img\b/i.test(html), 'há <img> no HTML')
  assert.ok(!/\b100vh\b/.test(html), 'há 100vh no HTML')
  assert.ok(!/\bfetch\(|XMLHttpRequest|WebSocket\(/.test(html), 'há chamada de rede no HTML')
  assert.ok(!/ipPaste|>\s*Colar\s*</.test(html), 'sobrou botão Colar no código')
  // O visualizador do Orca define estes tokens no :root; a página não pode sobrescrevê-los.
  const orca = /--(background|foreground|card|popover|primary|secondary|muted|accent|destructive|border|input|ring|radius|font-sans|font-mono|chart-\d)(-foreground)?\s*:/
  for (const rule of html.match(/(^|\})\s*(:root[^{]*|html[^{]*|body[^{]*)\{[^}]*\}/gm) || []) assert.ok(!orca.test(rule), 'token do Orca no :root: ' + rule.slice(0, 80))

  const { chromium } = loadPlaywright()
  const browser = await chromium.launch({ channel: 'chrome', headless: true }).catch(() => chromium.launch({ headless: true }))
  const errors = []
  const external = new Set()
  let checks = 0
  const ok = (cond, label) => { checks++; assert.ok(cond, label) }
  if (SHOTS) fs.mkdirSync(SHOTS, { recursive: true })
  try {
    const context = await browser.newContext({ viewport: { width: 1280, height: 860 }, colorScheme: 'dark' })
    await context.addInitScript(() => {
      window.__clip = []
      Object.defineProperty(navigator, 'clipboard', { value: { writeText: async v => { window.__clip.push(v) }, readText: async () => '' } })
    })
    await context.route(/^https?:/, route => {
      external.add(new URL(route.request().url()).host)
      route.fulfill({ contentType: 'text/css', body: '' })
    })
    await context.addInitScript(SHIFT_LIB)
    const page = await context.newPage()
    page.setDefaultTimeout(5000)
    page.on('pageerror', e => errors.push('pageerror: ' + e.message))
    page.on('console', m => { if (m.type() === 'error') errors.push('console: ' + m.text()) })
    await page.goto(pathToFileURL(FILE).href)

    const stage = sel => page.locator('#stage ' + sel).filter({ visible: true })
    const click = async sel => { await stage(sel).first().click() }
    const bar = async (a, v) => { await page.locator(`#bar [data-a="${a}"][data-v="${v}"]`).click() }
    const nav = v => click(`[data-a="nav"][data-v="${v}"]`)
    const state = (fn, arg) => page.evaluate(fn, arg)
    const text = async sel => (await stage(sel).first().innerText()).trim()
    const reset = async () => { await bar('scenario', 'normal'); await state(() => { window.__stream.S.speed = 0.2 }) }
    const session = () => state(() => ({ ...window.__stream.S.session }))
    const shot = async name => { if (SHOTS) { await page.waitForTimeout(350); await page.screenshot({ path: path.join(SHOTS, name + '.png') }) } }

    // Nada cortado, nenhuma palavra partida, nenhum texto maior que o controle e nada estourando para os lados.
    async function layout(where) {
      const problems = await page.evaluate(() => {
        const app = document.querySelector('#stage .app'), out = []
        const A = app.getBoundingClientRect()
        if (document.documentElement.scrollWidth > innerWidth) out.push('página estoura: ' + document.documentElement.scrollWidth)
        const visible = e => { const s = getComputedStyle(e), r = e.getBoundingClientRect(); return r.width > 1 && r.height > 1 && s.visibility !== 'hidden' && +s.opacity > 0.05 }
        const name = e => `${e.tagName.toLowerCase()}.${String(e.getAttribute('class') || '').split(' ')[0]} «${e.textContent.trim().replace(/\s+/g, ' ').slice(0, 30)}»`
        for (const e of app.querySelectorAll('*')) {
          const s = getComputedStyle(e)
          if (/(auto|scroll)/.test(s.overflowX) && !e.matches('input,select,textarea') && e.scrollWidth > e.clientWidth + 2) out.push('rolagem lateral: ' + name(e))
        }
        for (const e of app.querySelectorAll('button,input,select,h1,h2,h3,h4,label,b,strong,em,small,p,span,a,code,dt,dd')) {
          if (!visible(e) || e.closest('.sr-only,.sr,[aria-hidden="true"]')) continue
          const r = e.getBoundingClientRect()
          if (r.right > A.right + 1 || r.left < A.left - 1) out.push('fora da janela: ' + name(e))
          for (let a = e.parentElement; a && a !== document.body; a = a.parentElement) {
            const ox = getComputedStyle(a).overflowX
            if (ox === 'visible') continue
            const box = a.getBoundingClientRect()
            if (r.right > box.right + 2 || r.left < box.left - 2) { out.push('cortado: ' + name(e)); break }
          }
        }
        for (const e of app.querySelectorAll('button,.badge,.hpill,[data-crit]')) {
          let box = e
          while (box && getComputedStyle(box).display === 'inline') box = box.parentElement
          if (visible(e) && box && box.scrollWidth > box.clientWidth + 2) out.push('texto maior que o controle: ' + name(e))
        }
        const walk = document.createTreeWalker(app, NodeFilter.SHOW_TEXT)
        for (let t; (t = walk.nextNode());) {
          const el = t.parentElement
          if (!visible(el) || el.closest('.sr-only,.sr,pre')) continue
          const words = /[^\s\-/:.@_+→·]{3,}/g
          for (let m; (m = words.exec(t.data));) {
            const range = document.createRange()
            range.setStart(t, m.index)
            range.setEnd(t, m.index + m[0].length)
            const tops = [...range.getClientRects()].map(x => x.top)
            if (tops.length > 1 && Math.max(...tops) - Math.min(...tops) > 5) out.push(`palavra partida: ${m[0]} em ${name(el)}`)
          }
        }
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
          if (e.disabled || !e.getBoundingClientRect().width || getComputedStyle(e).visibility === 'hidden') return // lugar reservado de um botão oculto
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
    const canvasSignature = () => page.evaluate(() => {
      const c = document.querySelector('#stage .stage canvas')
      if (!c || !c.clientWidth || !c.width) return null
      const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data
      let lit = 0, sum = [0, 0, 0]
      for (let i = 0; i < d.length; i += 97 * 4) { if (d[i] + d[i + 1] + d[i + 2] > 40) lit++; sum[0] += d[i]; sum[1] += d[i + 1]; sum[2] += d[i + 2] }
      const n = d.length / (97 * 4)
      return { lit, mean: sum.map(x => x / n) }
    })
    async function canvasAlive(where) {
      await page.waitForFunction(() => {
        const c = document.querySelector('#stage .stage canvas')
        if (!c || !c.clientWidth || !c.width) return false
        const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data
        for (let i = 0; i < d.length; i += 4001 * 4) if (d[i] + d[i + 1] + d[i + 2] > 40) return true
        return false
      }, null, { timeout: 4000 }).catch(() => assert.fail(where + ': canvas vazio'))
      checks++
    }
    // Quantas vezes o estado do Host aparece na interface (fora de logs, avisos passageiros e busca).
    const hostStatusCount = () => page.evaluate(() => {
      const app = document.querySelector('#stage .app'), found = []
      const walk = document.createTreeWalker(app, NodeFilter.SHOW_TEXT)
      for (let t; (t = walk.nextNode());) {
        const el = t.parentElement
        if (el.closest('.lines,.tbl,.toasts,.pal,pre') || !el.getClientRects().length) continue
        if (/Recebendo conexões|Pausado/.test(t.data)) found.push(t.data.trim())
      }
      return { found, pause: app.querySelectorAll('[data-a="pause"]').length, pill: app.querySelectorAll('[data-host-status]').length }
    })
    // O card de alerta: superfície neutra, borda uniforme de 1 px, uma linha de ações e detalhes recolhidos.
    async function alertCard(sel, where) {
      const card = stage(sel).first()
      const style = await card.evaluate(e => {
        const s = getComputedStyle(e), probe = document.createElement('i')
        probe.style.cssText = 'background:var(--panel2);border-top:1px solid var(--line)'
        e.parentElement.appendChild(probe)
        const p = getComputedStyle(probe), want = [p.backgroundColor, p.borderTopColor]
        probe.remove()
        return { widths: [s.borderTopWidth, s.borderRightWidth, s.borderBottomWidth, s.borderLeftWidth], colors: [s.borderTopColor, s.borderLeftColor], shadow: s.boxShadow, bg: s.backgroundColor, want, inModal: !!e.closest('.modal,.wd'), before: getComputedStyle(e, '::before').content }
      })
      ok(style.widths.every(w => w === '1px'), `${where}: borda não uniforme ${style.widths}`)
      ok(style.colors[0] === style.colors[1] && style.colors[0] === style.want[1], `${where}: borda colorida ${style.colors}`)
      ok(style.inModal || style.shadow === 'none', `${where}: sombra ou faixa lateral ${style.shadow}`)
      ok(style.bg === style.want[0] && style.before === 'none', `${where}: fundo tingido ${style.bg}`)
      ok(await card.locator('.alrt-bar').count() === 1, `${where}: não tem uma única linha de ações`)
      const buttons = await card.locator('.alrt-bar button:not(.alrt-more)').count()
      ok(buttons >= 1 && buttons <= 2, `${where}: ${buttons} ações`)
      ok(await card.locator('.alrt-bar .btn.pri').count() === 1, `${where}: precisa de 1 ação principal`)
      const tops = await card.locator('.alrt-bar button').evaluateAll(l => l.map(e => { const r = e.getBoundingClientRect(); return r.top + r.height / 2 }))
      ok(Math.max(...tops) - Math.min(...tops) < 6, `${where}: ações em mais de uma linha`)
      ok(await card.locator('.alrt-code').count() === 1 && await card.locator('h3').count() === 1, `${where}: sem código ou título`)
      ok(await card.locator('[data-a="report"],[data-a="openLogs"],pre').count() === 0, `${where}: relatório, logs ou rastreio à mostra com detalhes fechados`)
      await card.locator('.alrt-more').click()
      ok(await card.locator('.alrt-detail [data-a="report"]').count() === 1 && await card.locator('.alrt-detail [data-a="openLogs"]').count() === 1, `${where}: detalhes sem relatório e logs`)
      await card.locator('.alrt-more').click()
      ok(await card.locator('.alrt-detail').count() === 0, `${where}: detalhes não fecham`)
    }
    const noPaste = async where => ok(await page.locator('button', { hasText: /\bColar\b/ }).count() === 0, `${where}: botão Colar`)

    // Vitrine: só as duas interfaces, abrindo direto na 1
    ok(await stage('.app.v1').count() === 1, 'não abre direto na UI 1')
    ok(await page.locator('#gallery,.g-card').count() === 0, 'galeria ainda existe')
    ok((await page.locator('#bar [data-a="ver"]').allInnerTexts()).join('|') === 'UI 1 · Obsidian|UI 9 · Compact Popover', 'seletor de interfaces')
    ok(await state(() => Object.keys(window.__stream.VERSIONS).join()) === '1,9', 'há outros conceitos no código')

    for (const n of ZERO_ONLY ? [] : UIS) {
      const tag = `UI ${n}`
      await bar('ver', n)

      // Paleta idêntica nas duas, nos dois temas, e botão sol/lua dentro da interface (req. 13)
      for (const theme of ['dark', 'light']) {
        await bar('theme', theme)
        await reset()
        const vars = await state(keys => { const s = getComputedStyle(document.querySelector('#stage .app')); return Object.fromEntries(keys.map(k => [k, s.getPropertyValue('--' + k).trim()])) }, Object.keys(PALETA[theme]))
        assert.deepEqual(vars, PALETA[theme], `${tag}: paleta ${theme}`)
        checks++
        for (const v of VIEWS) {
          await nav(v)
          ok((await stage('.app').innerText()).trim().length > 100, `${tag}/${theme}/${v}: vazio`)
          // busca e tema fixos na barra em todas as abas (req. 12 e 13)
          ok(await stage('.chrome [data-a="cmdk"]').count() === 1, `${tag}/${v}: sem botão de busca`)
          ok(await stage('.chrome [data-a="themeToggle"]').count() === 1, `${tag}/${v}: sem botão de tema`)
          // estado do Host em um único lugar (req. 11)
          const st = await hostStatusCount()
          ok(st.found.length === 1 && st.pause === 1 && st.pill === 1, `${tag}/${v}: estado repetido ${JSON.stringify(st)}`)
          await noPaste(`${tag}/${v}`)
          await layout(`${tag}/${theme}/${v}`)
          await reachable(`${tag}/${theme}/${v}`)
          await shot(`ui${n}-${theme}-${v}`)
        }
      }
      await bar('theme', 'dark')
      await reset()
      const modeBefore = await stage('.app').getAttribute('data-mode')
      ok(await stage('[data-a="themeToggle"] [data-sun]').count() === 1, tag + ': ícone de sol no escuro')
      await click('.chrome [data-a="themeToggle"]')
      ok(await stage('.app').getAttribute('data-mode') === 'light' && modeBefore === 'dark', tag + ': botão não trocou o tema')
      ok(await state(() => document.documentElement.dataset.theme) === 'light' && await page.locator('#bar [data-a="theme"][data-v="light"][aria-pressed="true"]').count() === 1, tag + ': barra não acompanhou o tema')
      ok(await stage('[data-a="themeToggle"] [data-moon]').count() === 1, tag + ': ícone de lua no claro')
      await click('.chrome [data-a="themeToggle"]')
      ok(await stage('.app').getAttribute('data-mode') === 'dark', tag + ': botão não voltou ao escuro')

      // Engrenagem de verdade (req. 10)
      ok(await stage('[data-a="nav"][data-v="config"] [data-gear]').count() === 1, tag + ': Configurações sem engrenagem')
      ok(await stage('[data-a="themeToggle"] [data-gear]').count() === 0, tag + ': tema com ícone de engrenagem')
      ok((await stage('[data-a="nav"][data-v="config"] [data-gear]').getAttribute('d')).split('L').length === 32, tag + ': engrenagem sem 8 dentes')

      // Encontrados: "Parear com PIN" sempre o mais à direita e alinhado (req. 2)
      await reset()
      await nav('cliente')
      const rows = await page.evaluate(() => [...document.querySelectorAll('#stage [data-found]')].map(row => {
        const btns = [...row.querySelectorAll('button')].map(b => ({ t: b.textContent.trim(), r: b.getBoundingClientRect().right }))
        const last = btns.reduce((a, b) => (b.r > a.r ? b : a))
        return { last: last.t, right: last.r, labels: btns.map(b => b.t) }
      }))
      ok(rows.length === 3 && rows.every(r => r.last === 'Parear com PIN'), `${tag}: PIN não é o mais à direita ${JSON.stringify(rows)}`)
      ok(Math.max(...rows.map(r => r.right)) - Math.min(...rows.map(r => r.right)) < 1.5, `${tag}: botões PIN desalinhados`)
      ok(rows.filter(r => r.labels.includes('Entrar com senha')).length === 2, `${tag}: Entrar com senha`)

      // Copiar o PIN (req. 3)
      await click('[data-a="pairStart"][data-id="ana"]')
      const code = await state(() => window.__stream.S.pairing.code)
      ok((await text('.modal .b-copypin')) === 'Copiar', tag + ': sem botão Copiar no PIN')
      await click('.modal .b-copypin')
      ok(await state(() => window.__clip.at(-1)) === code && (await text('.modal .b-copypin')) === 'Copiado', tag + ': PIN não copiado')
      await layout(`${tag}/PIN`)
      await shot(`ui${n}-pin`)
      await click('.modal [data-a="pairSim"]')
      await stage('.app[data-view="sessao"] .stage').first().waitFor()
      await click('[data-a="disconnect"]')

      // Card de erro em todos os casos (req. 4)
      await reset()
      await nav('cliente')
      for (const key of ERROS) {
        await click('[data-a="errMenu"]')
        await click(`[data-a="simErr"][data-v="${key}"]`)
        ok(await stage(`[data-error="${key}"]`).count() === 1, `${tag}: erro ${key} não apareceu`)
        if (key === 'LIM0') ok(await stage(`[data-error="${key}"] .alrt-bar .btn`).count() === 1, `${tag}: LIM0`)
        else await alertCard(`[data-error="${key}"]`, `${tag}/erro ${key}`)
        await layout(`${tag}/erro ${key}`)
        if (key === 'ACC0') await shot(`ui${n}-erro`)
        await click(`[data-error="${key}"] [data-a="errClose"]`)
        ok(await stage('[data-error]').count() === 0, `${tag}: erro ${key} não fecha`)
      }

      // Permissões compactas na pílula única (req. 9)
      await reset()
      await nav('host')
      ok((await text('[data-host-status] span')) === '● Recebendo conexões · 2/2', tag + ': pílula 2/2')
      ok(await stage('[data-a="perm"]').count() === 0, tag + ': lista de permissões aberta com 2/2')
      await shot(`ui${n}-host-2de2`)
      await click('[data-host-status]')
      ok(await stage('[data-a="perm"]').count() === 2 && await stage('[data-host-status][aria-expanded="true"]').count() === 1, tag + ': pílula não abre as permissões')
      await layout(`${tag}/permissões 2 de 2`)
      await click('[data-a="perm"][data-v="access"]')
      ok((await text('[data-host-status] span')) === '⚠ Permissões 1/2', tag + ': pílula 1/2')
      ok((await text('[data-k="permpanel"]')).includes('Acessibilidade') && await stage('[data-k="permpanel"] [data-a="sysOpen"]').count() === 1 && await stage('[data-k="permpanel"] [data-a="recheck"]').count() === 1, tag + ': sem passos para corrigir')
      await alertCard('[data-k="permpanel"]', `${tag}/permissão 1 de 2`)
      await layout(`${tag}/permissão 1 de 2`)
      await shot(`ui${n}-host-1de2`)
      await click('[data-a="perm"][data-v="screen"]')
      ok((await text('[data-host-status] span')) === '⚠ Permissões 0/2', tag + ': pílula 0/2')
      ok((await stage('[data-host-status]').count()) === 1 && !(await stage('.app').innerText()).includes('Recebendo conexões'), tag + ': selo mentindo sem permissão')
      await nav('cliente')
      ok((await text('[data-host-status] span')) === '⚠ Permissões 0/2', tag + ': pílula fora do Host')
      await click('[data-host-status]')
      ok(await stage('.app[data-view="host"] [data-k="permpanel"]').count() === 1, tag + ': pílula não leva às permissões')
      await click('[data-a="permDetail"]')
      for (const a of ['reopen', 'permSide', 'report', 'openLogs']) ok(await stage(`[data-k="permpanel"] [data-a="${a}"]`).count() === 1, `${tag}: detalhes sem ${a}`)
      await click('[data-a="perm"][data-v="screen"]')
      await click('[data-a="perm"][data-v="access"]')
      ok((await text('[data-host-status] span')) === '● Recebendo conexões · 2/2', tag + ': não voltou a 2/2')

      // Estado pausado também num lugar só (req. 11)
      await reset()
      await nav('host')
      await click('[data-a="pause"]')
      for (const v of VIEWS) {
        await nav(v)
        const st = await hostStatusCount()
        ok(st.found.length === 1 && st.found[0] === '⏸ Pausado' && st.pause === 1, `${tag}/${v}: pausado repetido ${JSON.stringify(st)}`)
      }
      await click('[data-a="pause"]')

      // Aparelhos pareados com os 6 ícones (req. 8)
      await reset()
      await nav('host')
      ok(await stage('.dev').count() === 3 && await stage('.dev .pi').count() === 18, tag + ': ícones de permissão')
      ok((await stage('.dev .pi').evaluateAll(l => l.every(e => e.querySelector('svg') && /: (permitido|bloqueado)/.test(e.title)))), tag + ': ícones sem SVG ou dica')
      const webcam = '.pi[data-id="ipad"][data-v="webcam"]'
      ok(await stage(webcam + '.off').count() === 1 && await stage(webcam).evaluate(e => getComputedStyle(e, '::after').content !== 'none'), tag + ': negada sem risco')
      await click(webcam)
      ok(await stage(webcam + '.on').count() === 1 && await state(() => window.__stream.S.devices[0].grants.webcam), tag + ': ícone não alterna')
      await click('[data-a="selDev"][data-id="pixel"]')
      ok(await stage('.dev-more .pill').count() === 6, tag + ': pílulas do aparelho')
      await click('.dev-more [data-a="renameDev"]')
      await stage('.modal input').fill('Celular da Ana')
      await page.keyboard.press('Enter')
      ok((await stage('.app').innerText()).includes('Celular da Ana'), tag + ': renomear aparelho')
      await layout(`${tag}/aparelho aberto`)
      await shot(`ui${n}-aparelhos`)
      await click('.dev-more [data-a="revoke"]')
      await click('.modal [data-a="revokeYes"]')
      ok(await state(() => window.__stream.S.devices.length === 2), tag + ': revogar')

      // Endereços e senha permanente
      ok((await stage('.app').innerText()).includes(PASS), tag + ': texto da senha permanente')
      for (const ip of ['192.168.1.27', '100.124.34.69', 'fd7a:115c:a1e0::5f28:2246', '4343']) {
        await click(`.ipc[data-v="${ip}"]`)
        ok(await state(() => window.__clip.at(-1)) === ip, `${tag}: chip copiou errado ${ip}`)
      }
      await click('[data-a="passRemove"]')
      ok((await stage('.app').innerText()).includes('Desativada'), tag + ': remover senha')
      await click('[data-a="passOpen"]')
      await stage('.modal input').fill('nova-senha')
      await page.keyboard.press('Enter')
      ok(await state(() => window.__stream.S.password === 'nova-senha'), tag + ': definir senha')

      // Monitor físico padrão mantido com explicação (req. 5)
      await nav('config')
      await click('[data-a="scope"][data-v="host"]')
      const mon = await text('[data-k="o-host-monitor"]')
      ok(mon.includes('Monitor físico padrão') && mon.includes('Usado quando o cliente escolhe o monitor físico do Host'), tag + ': Monitor físico padrão')
      await layout(`${tag}/config host`)

      // Sliders com valor digitado e volta ao padrão (req. 7)
      await click('[data-a="scope"][data-v="client"]')
      await click('[data-a="cat"][data-v="Vídeo"]')
      const num = id => stage(`input.num[data-id="client.${id}"]`)
      const range = id => stage(`input.range[data-id="client.${id}"]`)
      const cfg = k => state(k => window.__stream.S.cfg.client[k], k)
      const rst = id => stage(`[data-a="cfgReset"][data-id="client.${id}"]`)
      await num('fps').fill('')
      await num('fps').pressSequentially('144', { delay: 30 })
      ok(await num('fps').inputValue() === '144' && await cfg('fps') === 144 && await range('fps').inputValue() === '144', tag + ': digitar 144 fps')
      await num('fps').press('Enter')
      ok((await rst('fps').getAttribute('title')) === 'Voltar ao padrão (60 fps)', tag + ': dica do padrão')
      await num('fps').fill('9999')
      await num('fps').press('Enter')
      ok(await cfg('fps') === 500 && await num('fps').inputValue() === '500', tag + ': limite máximo de fps')
      await num('fps').fill('1')
      await num('fps').press('Tab')
      ok(await cfg('fps') === 30 && await num('fps').inputValue() === '30', tag + ': limite mínimo de fps')
      await rst('fps').click()
      ok(await cfg('fps') === 60 && await num('fps').inputValue() === '60', tag + ': padrão de fps')
      await num('fps').fill('240')
      await num('fps').press('Enter')
      await range('fps').dblclick()
      ok(await cfg('fps') === 60, tag + ': duplo clique no slider')
      await num('bitrate').fill('45')
      await num('bitrate').press('Enter')
      ok(await cfg('bitrate') === 45 && await cfg('brAuto') === false, tag + ': digitar bitrate')
      await rst('bitrate').click()
      ok(await cfg('bitrate') === 30 && await cfg('brAuto') === true, tag + ': padrão de bitrate')
      await layout(`${tag}/config vídeo`)
      await shot(`ui${n}-sliders`)
      await click('[data-a="cat"][data-v="Tela"]')
      await num('scale').fill('125')
      await num('scale').press('Enter')
      ok(await cfg('scale') === 125, tag + ': digitar escala')
      await rst('scale').click()
      ok(await cfg('scale') === 100, tag + ': padrão de escala')

      // Monitor do Host nas configurações e na sessão (req. 6)
      const opts = await stage('[data-k="o-client-monitor"] .seg button').allInnerTexts()
      ok(opts.join('|') === 'Monitor 1 (Principal)|Monitor 2 (Secundário)|Monitor Virtual', `${tag}: opções de monitor ${opts}`)
      await click('[data-k="o-client-monitor"] [data-v="Monitor 2 (Secundário)"]')
      await nav('cliente')
      await click('[data-a="connect"][data-id="gamer"]')
      await stage('.app[data-view="sessao"] .stage canvas').first().waitFor()
      ok((await session()).monitor === 'm2' && (await session()).res === '1920×1080', tag + ': configuração de monitor ignorada')
      const bars = await stage('[data-monitors] button').allInnerTexts()
      ok(bars.join('|') === 'Monitor 1 · 2560×1440|Monitor 2 · 1920×1080|Monitor Virtual', `${tag}: seletor de monitor ${bars}`)
      await click('[data-monitors] [data-v="m1"]')
      await canvasAlive(tag)
      await page.waitForTimeout(150)
      const first = await canvasSignature()
      ok((await text('[data-hud]')).includes('2560×1440'), tag + ': HUD monitor 1')
      await click('[data-monitors] [data-v="m2"]')
      await page.waitForTimeout(150)
      const second = await canvasSignature()
      ok((await session()).res === '1920×1080' && (await text('[data-hud]')).includes('1920×1080'), tag + ': HUD monitor 2')
      ok(first.mean.some((c, i) => Math.abs(c - second.mean[i]) > 8), tag + ': canvas não mudou de monitor')
      ok(await state(() => window.__stream.S.logs.some(l => l.msg === 'Monitor alterado: Monitor 2 · 1920×1080')), tag + ': troca de monitor sem log')
      await layout(`${tag}/sessão monitor 2`)
      await shot(`ui${n}-monitor2`)
      await click('[data-monitors] [data-v="vd"]')
      ok((await session()).monitor === 'vd', tag + ': monitor virtual')
      await click('[data-a="disconnect"]')

      // Conexão em cinco etapas, mouse lock e atalhos
      await reset()
      await nav('cliente')
      await click('[data-a="connect"][data-id="gamer"]')
      ok(await stage('[data-stepper] li').count() === 5, tag + ': etapas de conexão')
      await click('[data-stepper] [data-a="cancel"]')
      ok(await state(() => !window.__stream.S.conn), tag + ': cancelar')
      await click('[data-a="connect"][data-id="gamer"]')
      await stage('.app[data-view="sessao"] .stage canvas').first().waitFor()
      await canvasAlive(tag)
      await layout(`${tag}/sessão`)
      await reachable(`${tag}/sessão`)
      const locked = async () => (await session()).locked
      const cursor = () => page.locator('#stage .stage').evaluate(e => getComputedStyle(e).cursor)
      ok(await locked() && await cursor() === 'none', tag + ': não começa capturado')
      await click('[data-a="lockToggle"][data-lock]')
      ok(!(await locked()) && await cursor() !== 'none', tag + ': botão não liberou')
      ok((await stage('.toast').allInnerTexts()).includes(LOCK_TOAST), tag + ': aviso de mouse liberado')
      await page.keyboard.press('Control+Alt+Shift+KeyZ')
      ok(await locked(), tag + ': atalho não capturou')
      await page.keyboard.press('Control+Alt+Shift+KeyZ')
      await page.locator('#stage .stage canvas').click({ position: { x: 60, y: 140 } })
      ok(await locked(), tag + ': clique no vídeo não recapturou')
      const before = await session()
      for (const k of ['KeyO', 'KeyM', 'KeyX', 'KeyK']) await page.keyboard.press('Control+Alt+Shift+' + k)
      await page.keyboard.press('F8')
      const after = await session()
      ok(after.hud !== before.hud && after.mouse !== before.mouse && after.full && after.sysKeys !== before.sysKeys && after.mic !== before.mic, tag + ': atalhos da sessão')
      await click('.fsbar [data-a="full"]')
      await page.keyboard.press('Control+Alt+Shift+KeyO')
      await click('[data-a="codec"][data-v="AV1"]')
      ok((await text('[data-hud]')).includes('AV1'), tag + ': codec')
      await click('[data-a="webcam"]')
      await click('[data-a="clipOpen"]')
      await click('.modal [data-a="clipSend"]')
      await click('[data-a="apps"]')
      await click('[data-a="app"][data-v="Blender"]')
      ok((await session()).app === 'Blender' && (await session()).webcam, tag + ': biblioteca ou webcam')

      // Tela preta: mesmo card, recuperação em um toque
      await click('[data-a="codec"][data-v="HEVC"]')
      await click('[data-black]')
      await stage('[data-watchdog]').waitFor()
      ok(/0 quadros/i.test(await text('[data-watchdog]')), tag + ': watchdog sem diagnóstico')
      await alertCard('[data-watchdog] .alrt', `${tag}/watchdog`)
      await layout(`${tag}/watchdog`)
      await shot(`ui${n}-tela-preta`)
      await click('[data-watchdog] [data-v="h264"]')
      await stage('.wd').waitFor({ state: 'detached' })
      ok((await session()).codec === 'H.264' && (await session()).chroma === '4:2:0', tag + ': recuperação H.264')
      await click('[data-a="disconnect"]')
      ok(await state(() => !window.__stream.S.session), tag + ': desconectar')

      // Cenários da barra
      await bar('scenario', 'black')
      await stage('[data-watchdog]').waitFor()
      await click('[data-watchdog] [data-v="raw1"]')
      await stage('.wd').waitFor({ state: 'detached' })
      ok((await session()).transport.includes('RAW1'), tag + ': recuperação RAW1')
      await bar('scenario', 'perm')
      await bar('permSide', 'host')
      ok((await text('[data-host-status] span')) === '⚠ Permissões 0/2' && await stage('[data-k="permpanel"]').count() === 1, tag + ': cenário sem permissão no Host')
      await layout(`${tag}/cenário permissão`)
      await shot(`ui${n}-cenario-permissao`)
      await bar('permSide', 'client')
      await stage('[data-error="CAP0"]').first().waitFor()
      await alertCard('[data-error="CAP0"]', `${tag}/cenário permissão cliente`)
      await layout(`${tag}/cenário permissão cliente`)
      await bar('scenario', 'pin')
      ok(await stage('[data-pairing] .pinbox').count() === 4 && await stage('[data-pairing] [role="switch"]').count() === 6, tag + ': pedido de PIN')
      ok(await stage('[data-pairing] [data-a="approve"]').isDisabled(), tag + ': autoriza sem PIN')
      await stage('[data-pairing] .pinbox').first().pressSequentially('1111', { delay: 30 })
      await click('[data-pairing] [data-a="approve"]')
      ok((await text('[data-pairing]')).includes('PIN incorreto'), tag + ': PIN errado aceito')
      await layout(`${tag}/pareamento`)
      await click('[data-a="pinFill"]')
      await click('[data-pairing] [data-a="approve"]')
      ok(await state(() => window.__stream.S.devices.length === 4 && !window.__stream.S.pairing), tag + ': pareamento')
      const hosted = await hostStatusCount()
      ok(hosted.pill === 1 && hosted.pause === 1, tag + ': estado repetido em sessão recebida')
      await layout(`${tag}/host em sessão`)
      await bar('scenario', 'live')
      await canvasAlive(tag + ' (Em Sessão)')

      // Cliente: favorito, renomear, esquecer, perfil, IP e senha
      await reset()
      await nav('cliente')
      await click('[data-a="fav"][data-id="office"]')
      ok(await state(() => window.__stream.S.computers.find(c => c.id === 'office').fav), tag + ': favorito')
      await click('[data-a="rename"][data-id="office"]')
      await stage('.modal input').fill('Estação Azul')
      await page.keyboard.press('Enter')
      ok((await stage('.app').innerText()).includes('Estação Azul'), tag + ': renomear')
      await click('[data-a="forget"][data-id="office"]')
      await click('.modal [data-a="forgetYes"]')
      ok(await state(() => window.__stream.S.computers.length === 3), tag + ': esquecer')
      await click('[data-a="profile"][data-v="game"]')
      ok(await state(() => { const c = window.__stream.S.cfg.client; return !c.yuv444 && c.mouse === 'rel' && c.fec && c.fps === 120 }), tag + ': perfil Jogos')
      const ip = stage('[data-i="ipAddr"]').first()
      for (const [value, message] of [['300.1.1.1', 'IPv4 inválido'], ['fd7a:115c:a1e0::zz', 'IPv6 inválido']]) {
        await ip.fill(value)
        await click('[data-a="ipConnect"]')
        ok((await text('.ipform .err-text')).includes(message), `${tag}: ${message}`)
      }
      await click('.ipform [data-a="ipFill"]')
      ok(await ip.inputValue() === '192.168.1.42', tag + ': endereço recente')
      await click('.ipform .check')
      await noPaste(`${tag}/IP com senha`)
      await click('.ipform .check')
      await ip.fill('192.168.1.99')
      await click('[data-a="ipConnect"]')
      ok(await stage('.modal .bigpin b').count() === 4, tag + ': IP novo não pede PIN')
      await click('.modal [data-a="pairCancel"]')
      await click('[data-a="pwOpen"][data-id="sala"]')
      await noPaste(`${tag}/senha`)
      await stage('.modal input').fill('erro')
      await click('.modal [data-a="pwSubmit"]')
      ok((await text('.modal')).includes('incorreta'), tag + ': senha errada aceita')
      await stage('.modal input').fill('casa-2026')
      await click('.modal [data-a="pwSubmit"]')
      await stage('.app[data-view="sessao"] .stage').first().waitFor()
      await click('[data-a="disconnect"]')

      // Busca global (req. 12)
      await reset()
      for (const v of VIEWS) {
        await nav(v)
        await click('.chrome [data-a="cmdk"]')
        ok(await stage('.pal input').evaluate(e => e === document.activeElement), `${tag}/${v}: busca sem foco`)
        await page.keyboard.press('Escape')
        ok(await stage('.pal').count() === 0, `${tag}/${v}: busca não fecha`)
      }
      const search = async (q, key = 'Meta+KeyK') => {
        await page.keyboard.press(key)
        await stage('.pal input').fill(q)
      }
      for (const q of BUSCAS) {
        await search(q)
        ok(await stage('.pal li button').count() >= 1, `${tag}: busca "${q}" sem resultado`)
        await page.keyboard.press('Escape')
      }
      await search('monitor')
      await layout(`${tag}/busca`)
      await shot(`ui${n}-busca`)
      await page.keyboard.press('Escape')
      await search('fps', 'Slash')
      await page.keyboard.press('Enter')
      ok(await state(() => window.__stream.S.view === 'config' && window.__stream.S.cat === 'Vídeo') && await stage('.hl[data-k="o-client-fps"]').count() === 1, tag + ': busca não leva ao ajuste')
      ok(await stage('.hl[data-k="o-client-fps"]').evaluate(e => { const r = e.getBoundingClientRect(), b = e.closest('.scroll').getBoundingClientRect(); return r.top >= b.top - 1 && r.bottom <= b.bottom + 1 }), tag + ': ajuste destacado fora da vista')
      await search('encoder')
      await page.keyboard.press('Enter')
      ok(await stage('.hl[data-k="o-host-encoder"]').count() === 1, tag + ': busca não leva ao ajuste do Host')
      await search('ipad')
      await click('.pal li button')
      ok(await stage('.app[data-view="host"] .dev.hl .dev-more').count() === 1, tag + ': busca não leva ao aparelho')
      await search('permissões')
      await page.keyboard.press('Enter')
      ok(await stage('[data-k="permpanel"]').count() === 1, tag + ': busca não abre permissões')
      await search('pausar')
      await page.keyboard.press('Enter')
      ok(await state(() => window.__stream.S.paused), tag + ': busca não pausa')
      await search('retomar')
      await page.keyboard.press('Enter')
      await search('PC da Sala')
      await page.keyboard.press('Enter')
      ok(await stage('.modal .bigpin').count() === 1, tag + ': busca não pareia')
      await click('.modal [data-a="pairCancel"]')
      await search('firewall')
      await page.keyboard.press('Enter')
      ok(await stage('[data-error="FW43"]').count() === 1, tag + ': busca não simula erro')
      await search('PC Gamer')
      await page.keyboard.press('Enter')
      await stage('.app[data-view="sessao"] .stage').first().waitFor()
      await search('desconectar')
      await page.keyboard.press('Enter')
      ok(await state(() => !window.__stream.S.session), tag + ': busca não desconecta')

      // Logs e diagnóstico
      await reset()
      await nav('logs')
      const count = await state(() => window.__stream.S.logs.length)
      await click('[data-a="debug"]')
      ok(await state(() => window.__stream.S.logs.length) > count, tag + ': log não cresce')
      for (const f of ['warn', 'error', 'debug', 'info', 'all']) await click(`[data-a="logFilter"][data-v="${f}"]`)
      ok((await stage('.app').innerText()).includes('Senhas, PINs e clipboard redigidos'), tag + ': privacidade')
      if (n === 1) {
        const header = () => stage('th:has([data-v="src"][data-id="o1log"])')
        for (const want of ['ascending', 'descending', null]) {
          await header().locator('button').click()
          ok(await header().getAttribute('aria-sort') === want, `tabela: ordem ${want}`)
        }
      }
      await click('[data-a="exportLog"]')
      ok((await text('.modal pre')).includes('Stream 0.2.1'), tag + ': exportar .log')
      await click('.modal [data-a="copyLog"]')
      await state(() => { window.__stream.S.speed = 0.05 })
      await click('[data-a="diagRun"]')
      await page.waitForFunction(() => window.__stream.S.diag.res.length === 20 && !window.__stream.S.diag.running)
      ok((await text('.diag pre')).includes('"schema": 1'), tag + ': JSON do diagnóstico')
      await layout(`${tag}/diagnóstico`)

      // Moldura Windows
      await reset()
      await bar('plat', 'win')
      await nav('host')
      await click('[data-host-status]')
      const win = await stage('.app').innerText()
      ok(/Este PC/i.test(win) && win.includes('DXGI') && !/Este Mac/i.test(win), tag + ': moldura Windows')
      ok(await stage('.wc').count() >= 1 && await stage('.tl').count() === 0, tag + ': controles de janela')
      await bar('plat', 'mac')
      // Barra lateral da UI 1: sem os botões de janela do macOS, o menu sobe na moldura Windows
      if (n === 1) {
        const side = async plat => {
          await bar('plat', plat)
          await nav('cliente')
          await layout(`${tag}/barra lateral ${plat}`)
          await shot(`ui1-barra-${plat}`)
          return page.evaluate(() => {
            const app = document.querySelector('#stage .app'), top = e => e.getBoundingClientRect().top - app.getBoundingClientRect().top
            const brand = app.querySelector('.o1-brand'), first = app.querySelector('.o1-side .nav-b'), bar = app.querySelector('.o1-bar')
            const logo = brand.querySelector('i').getBoundingClientRect(), head = bar.getBoundingClientRect()
            return { brand: top(brand), menu: top(first), gap: first.getBoundingClientRect().top - brand.getBoundingClientRect().bottom, center: logo.top + logo.height / 2 - (head.top + head.height / 2), lights: app.querySelectorAll('.o1-side .tl').length }
          })
        }
        const mac = await side('mac'), win = await side('win')
        ok(mac.lights === 1 && win.lights === 0, `${tag}: botões de janela na barra lateral`)
        ok(win.brand < mac.brand - 20 && win.menu < mac.menu - 20, `${tag}: menu lateral não subiu no Windows ${JSON.stringify({ mac, win })}`)
        ok(win.gap >= 8 && mac.gap >= 8, `${tag}: marca encosta no menu`)
        ok(Math.abs(win.center) <= 2, `${tag}: marca desalinhada da barra de cima no Windows (${win.center})`)
        await bar('plat', 'mac')
      }
      console.log(`✓ ${tag} · ${await state(() => window.__stream.VERSIONS[window.__stream.S.version].name)}`)
    }

    // A barra lateral da UI 1 tem o mesmo visual da barra de baixo da UI 9: ícone, destaque, cor e hover
    for (const theme of ZERO_ONLY ? [] : ['dark', 'light']) {
      for (const platform of ['mac', 'win']) {
        await bar('theme', theme)
        const styles = {}
        for (const n of UIS) {
          await bar('ver', n)
          await reset()
          await bar('plat', platform)
          await nav('host')
          const read = v => stage(`.nav-b[data-v="${v}"]`).first().evaluate(e => {
            const s = getComputedStyle(e), icon = e.querySelector('svg')
            return { bg: s.backgroundColor, color: s.color, weight: s.fontWeight, radius: s.borderTopLeftRadius, icon: icon.getBoundingClientRect().width, iconColor: getComputedStyle(icon).color }
          })
          const active = await read('host'), idle = await read('logs')
          await stage('.nav-b[data-v="logs"]').hover()
          const hover = await read('logs')
          await page.mouse.move(0, 0)
          styles[n] = { active, idle, hover }
          if (n === 1) await shot(`ui1-menu-${theme}-${platform}`)
        }
        const where = `menu ${theme}/${platform}`
        assert.deepEqual(styles[1], styles[9], `${where}: UI 1 diferente da UI 9`)
        checks++
        const { active, idle, hover } = styles[1]
        ok(active.bg !== idle.bg && active.color !== idle.color && hover.bg !== idle.bg, `${where}: sem destaque ou hover`)
        ok([active, idle, hover].every(x => x.iconColor === x.color), `${where}: ícone com cor própria`)
      }
      await bar('plat', 'mac')
    }

    // Larguras menores e as duas molduras, com os estados mais densos abertos
    for (const [width, platform, theme] of ZERO_ONLY ? [] : [[1280, 'win', 'dark'], [1024, 'mac', 'dark'], [900, 'mac', 'light'], [760, 'mac', 'dark'], [760, 'mac', 'light'], [760, 'win', 'dark']]) {
      await page.setViewportSize({ width, height: 860 })
      await bar('theme', theme)
      for (const n of UIS) {
        await bar('ver', n)
        await reset()
        await bar('plat', platform)
        const where = s => `${width}px/${platform}/${theme} UI ${n}: ${s}`
        for (const v of VIEWS) { await nav(v); await layout(where(v)) }
        await nav('cliente')
        for (const key of ERROS) {
          // o simulador volta para a moldura do Mac nos erros de macOS; repõe a moldura em teste
          await state(([k, p]) => { window.__stream.A.simErr(null, k); window.__stream.S.platform = p; window.__stream.render() }, [key, platform])
          await layout(where('erro ' + key))
          await click('[data-a="errClose"]')
        }
        await click('[data-host-status]')
        await layout(where('permissões 2/2'))
        await click('[data-a="perm"][data-v="screen"]')
        await click('[data-a="perm"][data-v="access"]')
        await click('[data-a="selDev"][data-id="ipad"]')
        await layout(where('permissões 0/2 e aparelho aberto'))
        await shot(`w${width}-${platform}-${theme}-ui${n}-host`)
        await nav('config')
        for (const cat of ['Tela', 'Vídeo', 'Áudio', 'Entrada', 'Extras']) { await click(`[data-a="cat"][data-v="${cat}"]`); await layout(where('ajustes ' + cat)) }
        await click('[data-a="scope"][data-v="host"]')
        await layout(where('ajustes Host'))
        await click('.chrome [data-a="cmdk"]')
        await layout(where('busca'))
        await page.keyboard.press('Escape')
        await state(() => { window.__stream.A.startDemo() })
        await stage('.app[data-view="sessao"] .stage canvas').first().waitFor()
        await layout(where('sessão ativa'))
        await shot(`w${width}-${platform}-${theme}-ui${n}-sessao`)
        await click('[data-black]')
        await stage('[data-watchdog]').waitFor()
        await layout(where('tela preta'))
      }
      await bar('plat', 'mac')
    }

    // ===== Geometria: nada sai do lugar ao clicar =====
    await page.emulateMedia({ reducedMotion: 'reduce' })
    const moved = []
    const snap = sel => stage(sel).first().evaluate(e => window.__shift.snap(e))
    const diff = s => page.evaluate(s => window.__shift.diff(s), s)
    // clique de verdade, com o mouse: mede antes, clica, mede de novo; "volta" clica outra vez para desfazer
    async function still(where, sel, back = false) {
      await stage(sel).first().scrollIntoViewIfNeeded()
      const before = await snap(sel)
      ok(before.some(m => m.clicked), `${where}: ${sel} não está visível`)
      for (let i = 0; i < (back ? 2 : 1); i++) {
        await stage(sel).first().click()
        await state(() => { window.__stream.S.toasts = []; window.__stream.render() })
        const d = await diff(before)
        checks++
        if (d.length) moved.push(`${where} · ${sel}${i ? ' (de volta)' : ''}: ${d.join('; ')}`)
      }
    }
    for (const [width, platform, theme] of [[1280, 'mac', 'dark'], [760, 'mac', 'light'], [1280, 'win', 'light'], [760, 'win', 'dark']]) {
      await page.setViewportSize({ width, height: 860 })
      await bar('theme', theme)
      for (const n of UIS) {
        const tag = `${width}px/${platform}/${theme} UI ${n}`
        await bar('ver', n)
        await bar('plat', platform)
        await reset()
        await state(p => { window.__stream.S.platform = p; window.__stream.render() }, platform)
        const fresh = async view => { await reset(); await state(p => { window.__stream.S.platform = p; window.__stream.render() }, platform); await nav(view) }

        await fresh('cliente')
        await still(tag, '.chrome [data-a="pause"]', true)
        await still(tag, '.chrome [data-a="themeToggle"]', true)
        await still(tag, '[data-host-status]', true)
        await fresh('cliente')
        await still(tag, '[data-a="fav"][data-id="office"]', true)
        await still(tag, '[data-a="profile"][data-v="game"]')
        await still(tag, '[data-a="profile"][data-v="work"]')
        await click('.ipform .check')
        await still(tag, '[data-a="ipShow"]', true)
        await still(tag, '[data-a="errMenu"]', true)
        await click('[data-a="errMenu"]')
        await click('[data-a="simErr"][data-v="CAP0"]')
        await still(tag, '[data-a="errDetail"]', true)
        await click('[data-a="errDetail"]')
        await still(tag, '[data-a="report"]')
        await fresh('cliente')
        await still(tag, '[data-a="connect"][data-id="gamer"]')
        await state(() => window.__stream.A.cancel())

        await fresh('cliente')
        await click('[data-a="pairStart"][data-id="ana"]')
        await still(tag + ' PIN', '.modal .b-copypin', true)
        await click('.modal [data-a="pairCancel"]')
        await click('[data-a="pwOpen"][data-id="sala"]')
        await still(tag + ' senha', '.modal [data-a="pwShow"]', true)
        await stage('.modal input').fill('erro')
        await still(tag + ' senha errada', '.modal [data-a="pwSubmit"]')

        await fresh('host')
        for (const ip of ['192.168.1.27', '100.124.34.69']) await still(tag, `.ipc[data-v="${ip}"]`)
        for (const g of ['control', 'mic', 'webcam', 'clipboard', 'vdisplay', 'apps']) await still(tag, `.pi[data-id="ipad"][data-v="${g}"]`, true)
        await still(tag, '[data-a="selDev"][data-id="pixel"]', true)
        await still(tag, '[data-host-status]', true)
        await click('[data-host-status]')
        await still(tag, '[data-a="perm"][data-v="access"]', true)
        await still(tag, '[data-a="perm"][data-v="screen"]')
        await still(tag, '[data-a="permDetail"]', true)
        await still(tag, '.chrome [data-a="pause"]', true)
        await fresh('host')
        await still(tag, '[data-a="passRemove"]')

        await fresh('config')
        await click('[data-a="cat"][data-v="Vídeo"]')
        await still(tag, '[data-a="cfgSw"][data-id="client.brAuto"]', true)
        for (const [cat, id, value] of [['Vídeo', 'fps', '144'], ['Vídeo', 'bitrate', '45'], ['Tela', 'scale', '125']]) {
          await click(`[data-a="cat"][data-v="${cat}"]`)
          const num = stage(`input.num[data-id="client.${id}"]`)
          await num.scrollIntoViewIfNeeded()
          const before = await snap(`input.num[data-id="client.${id}"]`)
          const same = async step => { const d = await diff(before); checks++; if (d.length) moved.push(`${tag} · ${id}, ${step}: ${d.join('; ')}`) }
          if (await stage(`[data-a="cfgReset"][data-id="client.${id}"]`).count()) moved.push(`${tag} · ↺ Padrão de ${id} à mostra no padrão`)
          checks++
          await num.fill(value)
          await same('digitar')
          await still(tag, `[data-a="cfgReset"][data-id="client.${id}"]`)
          await same('voltar ao padrão')
        }
        await click('[data-a="cat"][data-v="Extras"]')
        await still(tag, '[data-a="cfgSw"][data-id="client.debug"]', true)
        for (const cat of ['Tela', 'Vídeo', 'Entrada']) await still(tag, `[data-a="cat"][data-v="${cat}"]`)
        await still(tag, '[data-a="scope"][data-v="host"]')
        await still(tag, '[data-a="scope"][data-v="client"]')

        await fresh('logs')
        await still(tag, '[data-a="debug"]', true)
        for (const f of ['warn', 'error', 'debug', 'info', 'all']) await still(tag, `[data-a="logFilter"][data-v="${f}"]`)
        if (n === 1) for (const col of ['t', 'lvl', 'src', 'msg']) await still(tag, `th [data-v="${col}"]`, true)
        await state(() => { window.__stream.S.speed = 1000 })
        await still(tag, '[data-a="diagRun"]')

        await fresh('sessao')
        await state(() => window.__stream.A.startDemo())
        await stage('.app[data-view="sessao"] .stage canvas').first().waitFor()
        for (const a of ['lockToggle', 'hud', 'mouseMode', 'sysKeys', 'mic', 'webcam', 'apps']) await still(tag, `.c9-sess [data-a="${a}"], .o1-sess [data-a="${a}"]`, true)
        for (const c of ['H.264', 'AV1', 'HEVC']) await still(tag, `[data-a="codec"][data-v="${c}"]`)
        for (const m of ['m2', 'vd', 'm1']) await still(tag, `[data-monitors] [data-v="${m}"]`)
        await click('[data-a="full"]')
        await still(tag + ' tela cheia', '.fsbar [data-a="lockToggle"]', true)
        await click('.fsbar [data-a="full"]')
        await still(tag, '[data-black]')
        await state(() => { const s = window.__stream.S.session; s.wd = { phase: 'diag', cause: 'zero' }; window.__stream.render() })
        await still(tag + ' watchdog', '[data-a="wdDetail"]', true)

        const r = await page.evaluate(SHIFT_SWEEP)
        checks += r.clicks
        moved.push(...r.problems.map(x => `${tag} · ${x}`))
        console.log(`✓ geometria ${tag}: ${r.clicks} cliques varridos`)
      }
      await bar('plat', 'mac')
    }
    // Pausar/Retomar parado em todas as larguras, nos dois temas
    for (const width of [1280, 1024, 900, 760]) {
      await page.setViewportSize({ width, height: 860 })
      for (const theme of ['dark', 'light']) {
        await bar('theme', theme)
        for (const n of UIS) {
          await bar('ver', n)
          await reset()
          for (const v of VIEWS) { await nav(v); await still(`${width}px/${theme} UI ${n}/${v}`, '.chrome [data-a="pause"]', true) }
        }
      }
    }
    assert.ok(!moved.length, `${moved.length} deslocamentos:\n  ` + [...new Set(moved)].slice(0, 80).join('\n  '))
    await page.emulateMedia({ reducedMotion: 'no-preference' })

    // Tema lembrado, teclas da vitrine e rede
    await page.setViewportSize({ width: 1280, height: 860 })
    await bar('theme', 'light')
    await page.reload()
    ok(await state(() => document.documentElement.dataset.theme) === 'light', 'tema não foi lembrado')
    await bar('theme', 'system')
    ok(await state(() => document.documentElement.dataset.theme) === 'dark', 'tema não segue o sistema')
    await bar('ver', 1)
    await page.locator('body').click({ position: { x: 4, y: 300 } })
    await page.keyboard.press('ArrowRight')
    ok(await stage('.app.v9').count() === 1, 'seta não troca de interface')
    await page.keyboard.press('Alt+Digit1')
    ok(await stage('.app.v1').count() === 1, 'Alt+1')

    ok([...external].every(h => h === 'fonts.googleapis.com'), 'rede externa inesperada: ' + [...external])
    assert.deepEqual(errors, [])
    console.log(`\nOK · ${checks} verificações · UI 1 e UI 9 · ${bytes} bytes (${(bytes / 1024).toFixed(1)} KB) · 0 console.error · 0 pageerror`)
  } catch (e) {
    if (errors.length) console.error(errors.join('\n'))
    throw e
  } finally {
    await browser.close()
  }
})().catch(e => { console.error(e.stack || e.message); process.exitCode = 1 })
