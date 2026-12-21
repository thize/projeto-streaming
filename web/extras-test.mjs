import {chromium,firefox,webkit} from "playwright-core"
import {spawn} from "node:child_process"
import {once} from "node:events"
import {createInterface} from "node:readline"
import {tmpdir} from "node:os"
import {join} from "node:path"
import {mkdtemp,rm,writeFile} from "node:fs/promises"
import {strict as assert} from "node:assert"
import {fileURLToPath} from "node:url"

const engine=process.argv[2]||"chrome"
const binary=fileURLToPath(new URL("../target/"+(process.env.PROFILE||"debug")+"/stream"+(process.platform==="win32"?".exe":""),import.meta.url))
const tempDir=await mkdtemp(join(tmpdir(),"stream-extras-"))
const catalogPath=join(tempDir,"catalog.json")
await writeFile(catalogPath,JSON.stringify({
    alpha:{program:process.execPath,favorite:true},
    beta:{program:process.execPath},
}))
const server=spawn(binary,["web","127.0.0.1:0"],{
    windowsHide:true,
    stdio:["ignore","pipe","inherit"],
    env:{...process.env,STREAM_LIBRARY:"1",STREAM_CATALOG_FILE:catalogPath},
})
const errors=[]
let browser,external=0
function pass(label){console.log(engine,label)}

try{
    const [url]=await once(createInterface({input:server.stdout}),"line")
    const origin=new URL(url).origin
    const runner=engine==="webkit"?webkit:engine==="firefox"?firefox:chromium
    browser=await runner.launch({
        headless:true,
        ...(runner===chromium?{channel:engine,args:[
            "--autoplay-policy=no-user-gesture-required",
            "--disable-background-timer-throttling",
            "--disable-renderer-backgrounding",
            "--disable-backgrounding-occluded-windows",
            "--mute-audio",
            ...(process.platform==="darwin"?["--disable-features=WebRtcHideLocalIpsWithMdns"]:[]),
        ]}:{}),
    })
    const ctx=await browser.newContext({viewport:{width:1280,height:800}})
    ctx.on("page",p=>p.on("pageerror",e=>errors.push(e.name+": "+e.message)))
    ctx.on("request",req=>{
        const reqUrl=req.url()
        if(reqUrl.startsWith("blob:"))return
        if(!reqUrl.startsWith(origin))external++
    })

    const host=await ctx.newPage()
    host.setDefaultTimeout(18000)
    await host.goto(url)
    await host.waitForFunction(()=>!location.hash)

    await host.waitForSelector("#catalog-box:visible")
    const hostCatalog=await host.textContent("#catalog-box")
    assert.ok(hostCatalog.includes("alpha"),"owner catalog missing alpha")
    assert.ok(hostCatalog.includes("beta"),"owner catalog missing beta")
    assert.ok(!hostCatalog.includes(process.execPath),"owner catalog leaked exec path")
    assert.ok(!/\.exe|[A-Za-z]:\\/i.test(hostCatalog),"owner catalog leaked file path")
    pass("owner catalog lists safe IDs without paths")

    await host.click("#demo")
    await host.click("#invite")
    await host.waitForFunction(()=>document.querySelector("#url").value)
    const link=await host.inputValue("#url")

    const guest=await ctx.newPage()
    guest.setDefaultTimeout(18000)
    await guest.addInitScript(()=>{
        const emptyButtons=()=>Array.from({length:17},()=>({pressed:false,touched:false,value:0}))
        window.mockPad={
            id:"Synthetic XInput Pad",
            index:0,
            connected:true,
            mapping:"standard",
            timestamp:0,
            axes:[0,0,0,0],
            buttons:emptyButtons(),
            vibrationActuator:{
                playEffect(type,params){
                    window.rumbleCalls.push({type,params})
                    return Promise.resolve("complete")
                },
                reset(){
                    window.rumbleResets++
                    return Promise.resolve("complete")
                },
            },
        }
        window.rumbleCalls=[]
        window.rumbleResets=0
        window.gumCalls=0
        window.gumTracks=[]
        window.controlSent=[]
        Object.defineProperty(navigator,"getGamepads",{configurable:true,value:()=>[window.mockPad,null,null,null]})
        window.setPad=(buttons,axes=[0,0,0,0])=>{
            window.mockPad.buttons=emptyButtons()
            for(const [idx,val] of Object.entries(buttons)){
                window.mockPad.buttons[Number(idx)]={pressed:val>0.5,touched:val>0,value:val}
            }
            window.mockPad.axes=axes
            window.mockPad.timestamp=performance.now()
        }
        Object.defineProperty(navigator,"mediaDevices",{configurable:true,value:{
            getUserMedia:async constraints=>{
                window.gumCalls++
                const stream=new MediaStream()
                if(constraints?.video){
                    const c=document.createElement("canvas")
                    c.width=320;c.height=180
                    const x=c.getContext("2d")
                    x.fillStyle="#22aa88";x.fillRect(0,0,320,180)
                    for(const t of c.captureStream(10).getVideoTracks()){
                        window.gumTracks.push(t);stream.addTrack(t)
                    }
                }
                if(constraints?.audio){
                    const ac=new AudioContext()
                    const osc=ac.createOscillator()
                    const dst=ac.createMediaStreamDestination()
                    osc.connect(dst);osc.start()
                    for(const t of dst.stream.getAudioTracks()){
                        t.addEventListener("ended",()=>void ac.close().catch(()=>{}))
                        window.gumTracks.push(t);stream.addTrack(t)
                    }
                }
                return stream
            },
        }})
        const nativeSend=RTCDataChannel.prototype.send
        RTCDataChannel.prototype.send=function(data){
            if(this.label==="control"&&typeof data==="string"){
                try{window.controlSent.push(JSON.parse(data))}catch{/* ignore */}
            }
            return nativeSend.call(this,data)
        }
    })
    await guest.goto(link)
    await guest.waitForFunction(()=>document.querySelector("#screen").videoWidth>0&&document.querySelector("#status").textContent==="Conectado")
    await host.waitForFunction(()=>document.querySelectorAll("#peers button").length===3)
    assert.equal(await guest.evaluate(()=>window.gumCalls),0)
    assert.equal(await guest.evaluate(()=>document.querySelectorAll("video").length),1)
    pass("peer connected with 3 peer buttons and zero auto getUserMedia prompt")

    assert.equal(await guest.evaluate(()=>document.querySelector("#hud").hidden),true)
    await guest.click("#hud-toggle")
    await guest.waitForSelector("#hud:visible")
    assert.equal(await guest.evaluate(()=>getComputedStyle(document.querySelector("#hud")).pointerEvents),"none")
    await guest.waitForFunction(()=>/FPS/.test(document.querySelector("#hud-body").textContent||""))
    const hudText=await guest.textContent("#hud-body")
    assert.ok(hudText.includes("STREAM")&&hudText.includes("FPS")&&hudText.includes("Taxa")&&hudText.includes("Rede"),"unexpected HUD text: "+hudText)
    await guest.click("#hud-toggle")
    assert.equal(await guest.evaluate(()=>document.querySelector("#hud").hidden),true)
    await guest.keyboard.press("Control+Alt+Shift+O")
    await guest.waitForSelector("#hud:visible")
    pass("Artemis HUD overlay toggles via button and shortcut, stays click-through, and renders live WebRTC stats")

    await host.check("#share-catalog")
    await guest.waitForSelector("#catalog-box:visible")
    const guestCatalog=await guest.textContent("#catalog-box")
    assert.ok(guestCatalog.includes("alpha")&&guestCatalog.includes("beta"))
    assert.ok(!guestCatalog.includes(process.execPath)&&!/\.exe|[A-Za-z]:\\/i.test(guestCatalog))
    assert.equal(await guest.locator("#catalog-box button").count(),0)
    await host.uncheck("#share-catalog")
    await guest.waitForFunction(()=>document.querySelector("#catalog-box").hidden)
    await host.check("#share-catalog")
    await guest.waitForSelector("#catalog-box:visible")
    pass("read-only catalog sharing toggles cleanly without leaking paths")

    await host.getByText("Dar controle",{exact:true}).first().click()
    await guest.waitForFunction(()=>document.querySelector("#rights").textContent==="Controle ativo")
    await guest.evaluate(()=>window.setPad({0:1,6:0.5},[0.5,-0.5,0,0]))
    await host.waitForFunction(()=>{
        const v=document.querySelector("canvas").dataset.gamepad||""
        return v.startsWith("0:4096:")
    })
    const padAttr=await host.locator("canvas").getAttribute("data-gamepad")
    const [,btnStr,stickStr]=padAttr.split(":")
    const [lx,ly]=stickStr.split(",").map(Number)
    assert.equal(Number(btnStr),0x1000)
    assert.ok(lx>10000&&ly>10000,"expected positive lx and inverted positive ly: "+padAttr)
    assert.equal(await host.locator("canvas").getAttribute("data-cursor"),null)
    pass("gamepad state updates owner canvas without affecting cursor")

    await host.waitForSelector("#test-rumble:visible")
    await host.click("#test-rumble")
    await guest.waitForFunction(()=>window.rumbleCalls.length>0)
    const rumble=await guest.evaluate(()=>window.rumbleCalls[0])
    assert.equal(rumble.type,"dual-rumble")
    assert.ok(rumble.params.strongMagnitude>0&&rumble.params.weakMagnitude>0)
    pass("rumble message triggers vibrationActuator.playEffect")

    await guest.evaluate(()=>window.dispatchEvent(new Event("blur")))
    await host.waitForFunction(()=>document.querySelector("canvas").dataset.gamepad==="0:0:0,0")
    assert.ok(await guest.evaluate(()=>window.rumbleResets>0))
    pass("blur neutralizes gamepad state and resets rumble")

    await guest.evaluate(()=>{
        window.dispatchEvent(new Event("focus"))
        window.setPad({1:1},[0,0,0,0])
    })
    await host.waitForFunction(()=>document.querySelector("canvas").dataset.gamepad==="0:8192:0,0")
    const beforeRevoke=await guest.evaluate(()=>window.controlSent.filter(m=>m.kind==="gamepad"&&m.attached===0).length)
    await host.getByText("Retirar controle",{exact:true}).first().click()
    await guest.waitForFunction(()=>document.querySelector("#rights").textContent==="Observador")
    await guest.waitForFunction(n=>window.controlSent.filter(m=>m.kind==="gamepad"&&m.attached===0).length>n,beforeRevoke)
    pass("revoke neutralizes active gamepad slot")

    await host.check("#allow-media")
    await guest.click("#cam-opt")
    await guest.waitForFunction(()=>window.gumCalls===1&&document.querySelector("#local-cam"))
    await host.waitForSelector("#remote-cam:visible")
    assert.ok(await host.evaluate(()=>document.querySelector("#remote-cam").src.startsWith("blob:")))
    await guest.click("#mic-opt")
    await guest.waitForFunction(()=>window.gumCalls===2&&!document.querySelector("#mic-meter-box").hidden)
    pass("opt-in camera preview (blob CSP) and mic meter start only on click")

    await guest.evaluate(()=>{
        Object.defineProperty(document,"hidden",{configurable:true,value:true})
        document.dispatchEvent(new Event("visibilitychange"))
    })
    await guest.waitForFunction(()=>window.gumTracks.length>=2&&window.gumTracks.every(t=>t.readyState==="ended"))
    assert.equal(await guest.evaluate(()=>document.querySelector("#local-cam")),null)
    assert.equal(await guest.evaluate(()=>document.querySelector("#mic-meter-box").hidden),true)
    pass("visibilitychange hidden stops all local media tracks and clears UI")

    await guest.evaluate(()=>{
        delete document.hidden
        document.dispatchEvent(new Event("visibilitychange"))
    })
    await guest.click("#resume")
    await guest.waitForFunction(()=>!document.querySelector("#screen").hidden)
    await guest.click("#cam-opt")
    await guest.waitForFunction(()=>window.gumCalls===3&&document.querySelector("#local-cam"))
    const tracksBeforeLeave=await guest.evaluate(()=>window.gumTracks.length)
    await guest.click("#leave")
    await guest.waitForFunction(n=>window.gumTracks.length===n&&window.gumTracks.every(t=>t.readyState==="ended"),tracksBeforeLeave)
    assert.equal(await guest.evaluate(()=>document.querySelector("#catalog-box").hidden),true)
    assert.equal(await guest.evaluate(()=>document.querySelector("#hud").hidden),true)
    pass("leave stops local media tracks and clears guest catalog and HUD")

    assert.equal(external,0,"unexpected external requests: "+external)
    assert.deepEqual(errors,[])
    console.log(engine,"extras passed with zero page errors and zero external requests")
}finally{
    await browser?.close()
    server.kill()
    await rm(tempDir,{recursive:true,force:true})
}
