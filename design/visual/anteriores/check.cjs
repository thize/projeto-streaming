const {chromium}=require(process.env.HOME+'/.cache/codex-runtimes/codex-primary-runtime/dependencies/node/node_modules/playwright-core')
;(async()=>{
 const b=await chromium.launch({channel:'chrome',headless:true})
 try{
 const p=await b.newPage({viewport:{width:1440,height:900},deviceScaleFactor:.72})
 p.setDefaultTimeout(2500)
 p.on('pageerror',console.error)
 await p.goto('file://'+__dirname+'/index.html')
 const click=(a,m='')=>p.locator(m+' [data-a="'+a+'"]').first().click()
 await p.screenshot({path:'comparador.png',fullPage:true})
 for(const [tab,file] of [['r0','windows.png'],['r1','novas.png']]){
  await click(tab)
  const sheet=await p.addStyleTag({content:'header,footer,.frame:nth-child(n+11){display:none}main.trio{grid-template-columns:repeat(2,47vw);gap:1vw;padding:0 0 2vw}'})
  await p.screenshot({path:file,fullPage:true})
  await sheet.evaluate(el=>el.remove())
 }
 await p.selectOption('select','12')
 await p.locator('.theme12').waitFor()
 await click('v13')
 for(let i=0;i<13;i++){
 await p.goto("file://"+__dirname+"/"+'serra fluxo neon orbita papel radar coral grid tinta pulso porto prisma campo'.split(' ')[i]+".html");await p.locator(".theme"+i).first().waitFor()
 await click('connect');await click('allow');await click('allow')
 await p.locator(".player").waitFor();await p.getByText('Em sessão',{exact:true}).first().waitFor()
 await p.keyboard.press('Escape')
 await click('access');await click('revoke');await click('confirm')
 await click('pause');await click('blocked');await click('close');await click('resume')
 await click("r1")
 console.log(i,'OK')
 }
 }finally{await b.close()}
})()
