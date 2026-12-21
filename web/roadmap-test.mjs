import assert from 'node:assert/strict'
import {chromium} from 'playwright-core'
import {readFileSync} from 'node:fs'
const data=JSON.parse(readFileSync(new URL('../planejamento.json',import.meta.url)))
const isDone=t=>t.status==='concluída'
const isImplemented=t=>isDone(t)||t.implemented===true||(t.implemented!==false&&Boolean(t.implementation&&!/^coleta disponível/i.test(t.implementation.trim())))
const isLocalChecked=t=>isDone(t)||Boolean(t.localCheck&&t.localCheck.trim())
const pct=(count,total)=>total?(100*count/total).toLocaleString('pt-BR',{maximumFractionDigits:1})+'%':'0%'
const browser=await chromium.launch({headless:true,channel:process.env.CHROME_CHANNEL || 'chrome'})
try{
 for(const width of [360,1280]){
  const page=await browser.newPage({viewport:{width,height:800}})
  const errors=[]
  page.on('pageerror',error=>errors.push(error.message))
  await page.goto(new URL('../roadmap.html',import.meta.url).href)
  for(const tv of [false,true,false]){
   await page.locator('#tv').setChecked(tv)
   const tasks=data.flatMap(m=>m.tasks).filter(t=>tv||t.area!=='TV')
   const impl=tasks.filter(isImplemented).length
   const local=tasks.filter(isLocalChecked).length
   const n=tasks.filter(isDone).length
   assert.equal(await page.locator('article').count(),tasks.length)
   assert.equal(await page.locator('#metrics > div').count(),6)
   assert.equal(await page.locator('#metrics b').nth(0).textContent(),pct(impl,tasks.length))
   assert.equal(await page.locator('#metrics b').nth(1).textContent(),pct(local,tasks.length))
   assert.equal(await page.locator('#metrics b').nth(2).textContent(),pct(n,tasks.length))
   assert.equal(await page.locator('#metrics b').nth(3).textContent(),n+' / '+tasks.length)
   assert.equal(await page.locator('#progress button').count(),data.filter(m=>m.tasks.some(t=>tasks.includes(t))).length)
   assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth),width)
  }
  const mobile=page.locator('#progress [data-phase="M6A"]')
  assert.match(await mobile.innerText(),/6 de 6 com teste local documentado/)
  await mobile.click()
  assert.equal(await page.locator('article .local-check').count(),6)
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth),width)
  await page.locator('#progress [data-phase="M6B"]').click()
  assert.equal(await page.locator('article code').first().textContent().then(s=>s.split(' ')[0]),'G09')
  await page.locator('button[type=reset]').click()
  await page.locator('#q').fill('G02')
  assert.equal(await page.locator('article').count(),1)
  await page.locator('#q').fill('')
  await page.locator('#status').selectOption('concluída')
  assert.equal(await page.locator('article').count(),data.flatMap(m=>m.tasks).filter(t=>t.status==='concluída'&&t.area!=='TV').length)
  assert.deepEqual(errors,[])
  await page.close()
  console.log('OK scope, progress, task selection, reset and filters',width)
 }
}finally{await browser.close()}
