const {chromium}=require(process.env.HOME+'/.cache/codex-runtimes/codex-primary-runtime/dependencies/node/node_modules/playwright-core')
;(async()=>{
 const b=await chromium.launch({channel:'chrome',headless:true})
 try{
 const p=await b.newPage({viewport:{width:1440,height:900},deviceScaleFactor:.72})
 p.setDefaultTimeout(2500)
 p.on('pageerror',console.error)
 await p.goto('file://'+__dirname+'/index.html')
 const click=(a,m='')=>p.locator(m+' [data-a="'+a+'"]').first().click()
 await p.screenshot({path:'compacto.png'})
 await click('v10')
 await p.screenshot({path:'comparador.png',fullPage:true})
 for(const [tab,file] of [['r0','windows.png'],['r1','novas.png']]){
  await click(tab)
  await p.screenshot({path:file,fullPage:true})
 }
 for(const [i,name] of 'orbita papel radar coral grid tinta pulso porto prisma campo'.split(' ').entries()){
 await p.goto('file://'+__dirname+'/'+name+'.html')
 await p.locator('.theme'+i+'.mac').waitFor()
 await click('net');await click('wifi')
 const input=p.locator('.mac input')
 await input.fill('999.0.0.0');await click('connect')
 if(await input.evaluate(el=>el.validity.valid))throw Error('IPv4')
 await input.fill('192.168.1.10');await input.press('Enter')
 await p.getByText('Não encontrado').waitFor()
 await click('discover');await click('connect')
 await p.locator('.mac .code').waitFor()
 if(!i)await p.screenshot({path:'pareamento.png'})
 await click('allow')
 await p.getByText("Em sessão").first().waitFor()
 await p.keyboard.press('Escape');await click('connect');await click('end')
 await click('access');await click('revoke');await click('confirm')
 await click('pause');await click('connect');await click('close');await click('resume')
 console.log(i,'OK')
 }
 }finally{await b.close()}
})()
