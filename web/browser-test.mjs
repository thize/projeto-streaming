import {chromium,firefox,webkit} from "playwright-core"
import {spawn} from "node:child_process"
import {once} from "node:events"
import {createInterface} from "node:readline"
import {tmpdir} from "node:os"
import {join} from "node:path"
import {mkdir,mkdtemp,rm,writeFile} from "node:fs/promises"
import {strict as assert} from "node:assert"
import {createHash} from "node:crypto"
import {fileURLToPath} from "node:url"
const engine=process.argv[2]||"chrome"
const binary=fileURLToPath(new URL("../target/"+(process.env.PROFILE||"debug")+"/stream"+(process.platform==="win32"?".exe":""),import.meta.url))
const server=spawn(binary,["web","127.0.0.1:0"],{windowsHide:true,stdio:["ignore","pipe","inherit"]})
const result={engine,steps:[],errors:[]}
let browser, temporaryHome
function pass(t){result.steps.push(t);console.log(engine,t)}
try{
    const [url]=await once(createInterface({input:server.stdout}),"line")
    const runner=engine==="webkit"?webkit:engine==="firefox"?firefox:chromium
    const env={...process.env}
    if(runner===firefox&&process.platform==="darwin"){
        temporaryHome=await mkdtemp(join(tmpdir(),"stream-firefox-"))
        env.HOME=env.CFFIXED_USER_HOME=temporaryHome
        for(const name of ["Downloads","Documents","Desktop"])await mkdir(join(temporaryHome,name))
        for(const folder of ["Application Support","Caches"]){
            await mkdir(join(temporaryHome,"Library",folder,"Firefox","Profiles"),{recursive:true})
        }
    }
    browser=await runner.launch({headless:true,env,
        ...(runner===firefox&&process.env.STREAM_TURN?.startsWith("turn:127.0.0.1:")?
            {firefoxUserPrefs:{"media.peerconnection.ice.loopback":true}}:{}),
        ...(runner===chromium?{channel:engine,args:["--autoplay-policy=no-user-gesture-required","--disable-background-timer-throttling","--disable-renderer-backgrounding","--disable-backgrounding-occluded-windows","--mute-audio",...(process.platform==="darwin"?["--disable-features=WebRtcHideLocalIpsWithMdns"]:[])]}:{})})
    result.version=browser.version()
    const ctx=await browser.newContext({acceptDownloads:true,viewport:{width:1280,height:800}})
    async function page(target,stall=false){
        const tab=await ctx.newPage()
        tab.setDefaultTimeout(18000)
        tab.on("pageerror",e=>result.errors.push(e.name))
        
        await tab.addInitScript(()=>{window.rtc=[];if(!window.RTCPeerConnection)return;const native=RTCPeerConnection;window.RTCPeerConnection=class extends native {constructor(o){super(o);window.rtc.push(this)}}})
        if(stall)await tab.route("**/api",route=>{
            if(route.request().postDataJSON().op==="poll")return route.fulfill({json:{offer:null}})
            return route.continue()
        })
        await tab.goto(target)
        await tab.waitForFunction(()=>!location.hash)
        return tab
    }
    const host=await page(url)
    assert.equal(await host.locator(".brand img").evaluate(img=>img.naturalWidth),96)
    assert.equal(await host.locator('link[rel="icon"]').getAttribute("href"),"/stream.png")
    const forbidden=await host.evaluate(async()=> (await fetch("/api",{method:"POST",headers:{"Content-Type":"application/json"},body:'{"op":"list"}'})).status)
    assert.equal(forbidden,401)
    pass("unauthenticated request rejected")
    result.capabilities=await host.evaluate(()=>({rtc:!!window.RTCPeerConnection,canvas:typeof HTMLCanvasElement.prototype.captureStream==="function",share:!!navigator.mediaDevices?.getDisplayMedia,crypto:!!crypto.subtle}))
    if(!result.capabilities.rtc||!result.capabilities.canvas){
        await host.waitForFunction(()=>document.querySelector("#status").textContent==="Incompatível")
        pass("unsupported WebRTC reported")
        throw Error("WebRTC ou captura sintética indisponível neste motor")
    }
    await host.click("#demo")
    async function invite(){
        const prior=await host.inputValue("#url")
        await host.click("#invite")
        await host.waitForFunction(prior=>document.querySelector("#url").value!==prior&&document.querySelector("#qr").naturalWidth>0,prior)
        return host.inputValue("#url")
    }
    const link=await invite()
    pass("temporary link and QR rendered")
    const a=await page(link)
    const playing=async tab=>tab.waitForFunction(()=>document.querySelector("#screen").videoWidth>0&&document.querySelector("#screen").currentTime>.35&&document.querySelector("#status").textContent==="Conectado")
    await playing(a)
    result.tracks=await a.evaluate(()=>document.querySelector("#screen").srcObject.getTracks().map(t=>t.kind).sort())
    assert.deepEqual(result.tracks,["audio","video"])
    pass("video playback and audio track")
    const replay=await page(link)
    await replay.waitForFunction(()=>document.querySelector("#status").textContent==="Indisponível")
    await replay.close()
    pass("replay rejected")
    const grant=()=>host.getByText("Dar controle",{exact:true})
    await grant().first().click()
    await a.waitForFunction(()=>document.querySelector("#rights").textContent==="Controle ativo")
    await a.locator("video").press("ArrowUp")
    await host.waitForFunction(()=>document.querySelector("canvas").dataset.cursor)
    pass("keyboard control of demo")
    await a.click("#sound")
    assert.equal(await a.locator("video").evaluate(video=>video.muted),false)
    await a.evaluate(()=>{
        const video=document.querySelector("video")
        const send=RTCDataChannel.prototype.send
        let points=0
        RTCDataChannel.prototype.send=function(data){
            if(this.label==="control"&&typeof data==="string"&&JSON.parse(data).kind==="point")points++
            return send.call(this,data)
        }
        const press=()=>video.dispatchEvent(new KeyboardEvent("keydown",{key:"ArrowUp"}))
        const visibility=hidden=>{
            Object.defineProperty(document,"hidden",{configurable:true,value:hidden})
            document.dispatchEvent(new Event("visibilitychange"))
        }
        try{
            visibility(true)
            press()
            visibility(false)
            press()
            if(points!==0)throw Error("Controle enviado com a reprodução pausada")
        }finally{
            delete document.hidden
            RTCDataChannel.prototype.send=send
        }
    })
    assert.deepEqual(await a.locator("video").evaluate(video=>[video.paused,video.muted,video.hidden]),[true,true,true])
    const pausedAt=await host.locator("canvas").getAttribute("data-cursor")
    await a.click("#resume")
    await a.waitForFunction(()=>{const video=document.querySelector("video");return !video.paused&&video.muted&&!video.hidden})
    await a.locator("video").press("ArrowUp")
    await host.waitForFunction(prior=>document.querySelector("canvas").dataset.cursor!==prior,pausedAt)
    pass("hidden guest pauses and mutes media and blocks input until explicit resume")
    await host.getByText("Autorizar envio",{exact:true}).first().click()
    await a.fill("#text","Exemplo <b>sem HTML</b>")
    await a.click("#send")
    await host.waitForFunction(()=>document.querySelector("#incoming").textContent==="Exemplo <b>sem HTML</b>"&&!document.querySelector("#incoming b"))
    const file=Buffer.alloc(3145729,129)
    const frames=()=>a.evaluate(async()=>{
        let n=0
        ;(await window.rtc[0].getStats()).forEach(r=>{if(r.type==="inbound-rtp"&&r.kind==="video")n+=r.framesDecoded})
        return n
    })
    const verified="Arquivo verificado no destino."
    async function upload(sender,name,buffer){
        await sender.setInputFiles("#file",{name,mimeType:"application/octet-stream",buffer})
        await sender.click("#upload")
    }
    async function partial(sender,receiver,minimum=1){
        const progress=await Promise.all([[sender,"send"],[receiver,"receive"]].map(async([tab,side])=>{
            const handle=await tab.waitForFunction(({side,minimum})=>{
                const n=document.querySelector("#"+side+"Progress").value
                return n>=minimum&&n<100?n:false
            },{side,minimum})
            return handle.jsonValue()
        }))
        assert.equal(await receiver.locator("#download").getAttribute("href"),null)
        assert.notEqual(await sender.textContent("#sendStatus"),verified)
        return progress
    }
    async function saved(sender,receiver,name,buffer){
        await receiver.waitForSelector("#download:visible")
        await sender.waitForFunction(text=>document.querySelector("#sendStatus").textContent===text,verified)
        assert.equal(await receiver.textContent("#receiveStatus"),"Arquivo verificado. Pronto para salvar.")
        assert.equal(await sender.locator("#sendProgress").evaluate(p=>p.value),100)
        assert.equal(await receiver.locator("#receiveProgress").evaluate(p=>p.value),100)
        const [download]=await Promise.all([receiver.waitForEvent("download"),receiver.click("#download")])
        assert.equal(download.suggestedFilename(),name)
        const sha=createHash("sha256")
        for await(const block of await download.createReadStream())sha.update(block)
        assert.equal(sha.digest("hex"),createHash("sha256").update(buffer).digest("hex"))
    }
    const cleared=tab=>tab.waitForFunction(()=>!document.querySelector("#download").hasAttribute("href")
        &&document.querySelector("#sendProgress").value===0&&document.querySelector("#receiveProgress").value===0)
    async function cancelled(sender,receiver){
        await Promise.all([cleared(sender),cleared(receiver)])
        await Promise.all([[sender,"send"],[receiver,"receive"]].map(([tab,side])=>
            tab.waitForFunction(side=>document.querySelector("#"+side+"Status").textContent==="Transferência cancelada.",side)))
    }
    const startFrames=await frames(),startTime=Date.now()
    await upload(a,"test.bin",file)
    const first=await partial(a,host)
    const before=await frames()
    const second=await partial(a,host,Math.max(45,...first.map(n=>n+1)))
    const during=await frames()-before
    assert.ok(during>0,"video must decode while the transfer is still incomplete")
    await saved(a,host,"test.bin",file)
    result.transfer={bytes:file.length,decoded:await frames()-startFrames,ms:Date.now()-startTime,first,second,during}
    assert.ok(result.transfer.decoded>0)
    pass("text and SHA-256 verified file")
    await a.click("#cancel")
    await host.waitForSelector("#download:visible",{state:"detached"})
    await cancelled(a,host)
    pass("cancel after saving clears the download")
    for(const [name,buffer] of [["bad.bin",Buffer.alloc(4194305)],["CON.txt",Buffer.from("invalid")],["empty.bin",Buffer.alloc(0)]]){
        await upload(a,name,buffer)
        await a.waitForFunction(()=>document.querySelector("#message").textContent.includes("Não foi")&&/inválido|4 MiB/i.test(document.querySelector("#sendStatus").textContent))
        await Promise.all([cleared(a),cleared(host)])
    }
    pass("transfer cancellation and size limit")
    pass("reserved name and empty file rejected")

    await upload(a,"cancel.bin",file)
    result.transfer.cancelAt=await partial(a,host)
    await a.click("#cancel")
    await cancelled(a,host)
    pass("in-flight cancellation clears both peers")

    // Capture only the start and first binary block of our synthetic transfer.
    // Replay them after a fresh grant, over the same real ordered data channel.
    await a.evaluate(()=>{
        const send=RTCDataChannel.prototype.send
        const replay=[]
        RTCDataChannel.prototype.send=function(data){
            if(this.label==="transfer"){
                replay.push(data)
                if(typeof data!=="string"){
                    RTCDataChannel.prototype.send=send
                    window.replayOldTransfer=()=>{for(const part of replay)send.call(this,part)}
                }
            }
            return send.call(this,data)
        }
    })
    // Freeze a synthetic clipboard read until this grant has been replaced.
    await a.evaluate(()=>{
        Object.defineProperty(navigator,"clipboard",{configurable:true,value:{
            readText:()=>new Promise(resolve=>{window.finishRead=resolve})
        }})
    })
    await a.click("#paste")
    await a.waitForFunction(()=>typeof window.finishRead==="function")
    await upload(a,"revoked.bin",file)
    result.transfer.revokedAt=await partial(a,host)
    await host.getByText("Bloquear envio",{exact:true}).first().click()
    await a.waitForFunction(()=>document.querySelector("#exchange").hidden)
    await Promise.all([cleared(a),cleared(host)])
    for(const tab of [host,a]){
        assert.equal(await tab.textContent("#sendStatus"),"")
        assert.equal(await tab.textContent("#receiveStatus"),"")
    }
    await host.getByText("Autorizar envio",{exact:true}).first().click()
    await a.waitForSelector("#exchange:visible")
    await a.evaluate(async()=>{
        window.finishRead("texto da autorização anterior")
        await Promise.resolve()
        delete navigator.clipboard
        delete window.finishRead
    })
    assert.equal(await a.inputValue("#text"),"")
    pass("pending clipboard read discarded after reauthorization")
    await a.evaluate(()=>window.replayOldTransfer())
    await a.fill("#text","nova autorização")
    await a.click("#send")
    await host.waitForFunction(()=>document.querySelector("#incoming").textContent==="nova autorização")
    await Promise.all([cleared(a),cleared(host)])
    pass("in-flight revocation and reauthorization reject stale transfer frames")

    // Alter payload only, leaving the application's declared SHA-256 untouched.
    await a.evaluate(()=>{
        const send=RTCDataChannel.prototype.send
        RTCDataChannel.prototype.send=function(data){
            if(this.label==="transfer"&&typeof data!=="string"){
                RTCDataChannel.prototype.send=send
                const bytes=data instanceof ArrayBuffer?new Uint8Array(data.slice(0)):
                    new Uint8Array(data.buffer,data.byteOffset,data.byteLength).slice()
                bytes[bytes.length-1]^=1
                return send.call(this,bytes.buffer)
            }
            return send.call(this,data)
        }
    })
    await upload(a,"corrupt.bin",file.subarray(0,65537))
    await host.waitForFunction(()=>/integridade/i.test(document.querySelector("#receiveStatus").textContent))
    await a.waitForFunction(()=>/integridade/i.test(document.querySelector("#sendStatus").textContent))
    assert.equal(await host.locator("#download").getAttribute("href"),null)
    assert.notEqual(await a.textContent("#sendStatus"),verified)
    pass("corrupt payload rejected before download or confirmation")
    await a.click("#cancel")
    await cancelled(a,host)
    if(process.env.STREAM_STALL_TEST==="1"){
        // Drop the last chunk only. Both peers must expire without publishing a file.
        await a.evaluate(()=>{
            const send=RTCDataChannel.prototype.send
            RTCDataChannel.prototype.send=function(data){
                if(this.label==="transfer"&&data instanceof ArrayBuffer&&data.byteLength<16384){
                    RTCDataChannel.prototype.send=send
                    return
                }
                return send.call(this,data)
            }
        })
        await upload(a,"incomplete.bin",file.subarray(0,65537))
        await partial(a,host)
        await Promise.all([[a,"send"],[host,"receive"]].map(([tab,side])=>
            tab.waitForFunction(side=>document.querySelector("#"+side+"Status").textContent.includes("esgotado"),side,{timeout:40000})))
        await Promise.all([cleared(a),cleared(host)])
        assert.equal(await a.isEnabled("#upload"),true)
        pass("incomplete file expires on both peers without a download")
    }
    const reverse=Buffer.alloc(524289,67)
    await upload(host,"reverse.bin",reverse)
    result.transfer.reverseAt=await partial(host,a)
    await saved(host,a,"reverse.bin",reverse)
    pass("host-to-guest verified download after reauthorization")
    await host.getByText("Bloquear envio",{exact:true}).first().click()
    await a.waitForFunction(()=>document.querySelector("#exchange").hidden)
    assert.equal(await host.locator("#exchange").isVisible(),false)
    pass("revoked sharing")
    result.metrics=await a.textContent("#metrics")
    result.media=await a.evaluate(async()=>{
        const report=await window.rtc[0].getStats()
        const stats=[]
        report.forEach(r=>{
            if(r.type==="inbound-rtp")stats.push({kind:r.kind,codec:report.get(r.codecId)?.mimeType,received:r.packetsReceived,lost:r.packetsLost,frames:r.framesDecoded,dropped:r.framesDropped,jitterMs:r.jitter*1000})
        })
        return stats
    })
    assert.ok(result.media.some(r=>r.kind==="video"&&r.frames>0))
    pass("decoded video during transfer")
    const b=await page(await invite())
    await playing(b)
    await grant().last().click()
    await b.waitForFunction(()=>document.querySelector("#rights").textContent==="Controle ativo")
    await a.waitForFunction(()=>document.querySelector("#rights").textContent==="Observador")
    await host.getByText("Revogar",{exact:true}).last().click()
    await b.waitForFunction(()=>!document.querySelector("#screen").srcObject)
    await grant().first().click()
    await a.waitForFunction(()=>document.querySelector("#rights").textContent==="Controle ativo")
    pass("handoff, revoke, restore")
    if(process.env.STREAM_STALL_TEST==="1"){
        const stalled=await page(await invite(),true)
        await stalled.waitForFunction(()=>document.querySelector("#message").textContent.includes("TURN"),null,{timeout:27000})
        assert.equal(await stalled.textContent("#status"),"Não foi possível conectar")
        assert.equal(await a.textContent("#rights"),"Controle ativo")
        await playing(a)
        await host.waitForFunction(()=>document.querySelectorAll("#peers button").length===3)
        pass("stalled guest timed out without ending active session")
    }
    if(process.env.STREAM_RELAY_ONLY==="1"){
        await host.locator("#relay summary").click()
        await host.fill("#price","2.50")
        await host.waitForFunction(()=>document.querySelector("#usage").textContent.includes("R$"))
        result.usage=await host.textContent("#usage")
        assert.ok(parseFloat(result.usage)>0)
        await host.fill("#quota","1")
        await a.waitForFunction(()=>!document.querySelector("#screen").srcObject)
        await host.waitForFunction(()=>document.querySelector("#message").textContent.includes("Limite de TURN"))
        pass("relay accounting and quota shutdown")
    }
    assert.equal(result.errors.length,0)
    result.passed=true
}catch(e){
    for(const pg of browser?.contexts()[0]?.pages()||[]) console.log(await pg.evaluate(()=>[document.querySelector("#status")?.textContent,document.querySelector("video")?.videoWidth,document.querySelector("video")?.currentTime,window.rtc.map(pc=>[pc.connectionState,pc.iceConnectionState,pc.signalingState,pc.iceGatheringState,pc.getConfiguration?.()?.iceTransportPolicy,pc.localDescription?.sdp.match(/typ \w+/g)])]).catch(()=>[]))
    result.passed=false
    result.failure=e.name+" "+e.message.split("\n")[0].replace(/https?:\S+/g,"[url]").slice(0,180)
    console.error(result.failure,e.stack.split("\n").filter(t=>t.includes("browser-test.mjs")).map(t=>t.split("mjs:").at(-1)))
    process.exitCode=1
}finally{
    await browser?.close()
    server.kill()
    if(temporaryHome)await rm(temporaryHome,{recursive:true,force:true})
    const reports=fileURLToPath(new URL("../runs/web/",import.meta.url))
    await mkdir(reports,{recursive:true})
    await writeFile(join(reports,engine+(process.env.STREAM_RELAY_ONLY==="1"?"-relay":"")+".json"),JSON.stringify(result,null,2))
}

