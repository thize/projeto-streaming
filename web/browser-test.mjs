import {chromium,firefox,webkit} from "playwright-core"
import {spawn} from "node:child_process"
import {once} from "node:events"
import {createInterface} from "node:readline"
import {mkdir,writeFile} from "node:fs/promises"
import {strict as assert} from "node:assert"
import {createHash} from "node:crypto"
import {fileURLToPath} from "node:url"
const engine=process.argv[2]||"chrome"
const binary=fileURLToPath(new URL("../target/"+(process.env.PROFILE||"debug")+"/stream"+(process.platform==="win32"?".exe":""),import.meta.url))
const server=spawn(binary,["web","127.0.0.1:0"],{windowsHide:true,stdio:["ignore","pipe","inherit"]})
const result={engine,steps:[],errors:[]}
let browser
function pass(t){result.steps.push(t);console.log(engine,t)}
try{
    const [url]=await once(createInterface({input:server.stdout}),"line")
    const runner=engine==="webkit"?webkit:engine==="firefox"?firefox:chromium
    browser=await runner.launch({headless:true,...(runner===chromium?{channel:engine,args:["--autoplay-policy=no-user-gesture-required","--disable-background-timer-throttling","--disable-renderer-backgrounding","--disable-backgrounding-occluded-windows","--mute-audio"]}:{})})
    result.version=browser.version()
    const ctx=await browser.newContext({acceptDownloads:true,viewport:{width:1280,height:800}})
    async function page(target){
        const tab=await ctx.newPage()
        tab.setDefaultTimeout(18000)
        tab.on("pageerror",e=>result.errors.push(e.name))
        
        await tab.addInitScript(()=>{window.rtc=[];if(!window.RTCPeerConnection)return;const native=RTCPeerConnection;window.RTCPeerConnection=class extends native {constructor(o){super(o);window.rtc.push(this)}}})
        await tab.goto(target)
        await tab.waitForFunction(()=>!location.hash)
        return tab
    }
    const host=await page(url)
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
    const startFrames=await frames(),startTime=Date.now()
    await a.setInputFiles("#file",{name:"test.bin",mimeType:"application/octet-stream",buffer:file})
    await a.click("#upload")
    await host.waitForSelector("#download:visible")
    const [download]=await Promise.all([host.waitForEvent("download"),host.click("#download")])
    assert.equal(download.suggestedFilename(),"test.bin")
    const sha=createHash("sha256")
    for await(const block of await download.createReadStream())sha.update(block)
    const digest=sha.digest("hex")
    assert.equal(digest,createHash("sha256").update(file).digest("hex"))
    result.transfer={bytes:file.length,decoded:await frames()-startFrames,ms:Date.now()-startTime}
    assert.ok(result.transfer.decoded>0)
    pass("text and SHA-256 verified file")
    await a.click("#cancel")
    await host.waitForSelector("#download:visible",{state:"detached"})
    await a.setInputFiles("#file",{name:"bad.bin",mimeType:"application/octet-stream",buffer:Buffer.alloc(4194305)})
    await a.click("#upload")
    await a.waitForFunction(()=>document.querySelector("#message").textContent.includes("Não foi"))
    pass("transfer cancellation and size limit")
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
    assert.equal(result.errors.length,0)
    result.passed=true
}catch(e){
    for(const pg of browser?.contexts()[0]?.pages()||[]) console.log(await pg.evaluate(()=>[document.querySelector("#status")?.textContent,document.querySelector("video")?.videoWidth,document.querySelector("video")?.currentTime,window.rtc.map(pc=>[pc.connectionState,pc.iceConnectionState,pc.signalingState])]).catch(()=>[]))
    result.passed=false
    result.failure=e.name+" "+e.message.split("\n")[0].replace(/https?:\S+/g,"[url]").slice(0,180)
    console.error(result.failure,e.stack.split("\n").filter(t=>t.includes("browser-test.mjs")).map(t=>t.split("mjs:").at(-1)))
    process.exitCode=1
}finally{
    await browser?.close()
    server.kill()
    await mkdir("../runs/web",{recursive:true})
    await writeFile("../runs/web/"+engine+".json",JSON.stringify(result,null,2))
}

