// Real WebRTC loopback with a synthetic canvas. Never request a display or a microphone.
import {strict as assert} from "node:assert"
import {spawn} from "node:child_process"
import {once} from "node:events"
import {createInterface} from "node:readline"
import {fileURLToPath} from "node:url"
import {mkdtemp,rm,mkdir} from "node:fs/promises"
import {join} from "node:path"
import {tmpdir} from "node:os"
import {chromium,firefox,webkit} from "playwright-core"

const name=process.argv[2]||"chrome"
const engine={chrome:chromium,msedge:chromium,firefox,webkit}[name]
assert.ok(engine)
const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith("STREAM_")))
const exe=fileURLToPath(new URL("../target/"+(process.env.PROFILE||"debug")+"/stream"+(process.platform==="win32"?".exe":""),import.meta.url))
const server=spawn(exe,["web","127.0.0.1:0"],{env,stdio:["ignore","pipe","inherit"]})
let browser,home
try{
    const [url]=await once(createInterface({input:server.stdout}),"line")
    if(engine===firefox&&process.platform==="darwin"){
        home=await mkdtemp(join(tmpdir(),"stream-input-"))
        env.HOME=env.CFFIXED_USER_HOME=home
        for(const dir of ["Downloads","Documents","Desktop","Library/Application Support/Firefox/Profiles","Library/Caches/Firefox/Profiles"])
            await mkdir(join(home,dir),{recursive:true})
    }
    browser=await engine.launch({headless:true,env,...(engine===chromium?{channel:name,args:["--mute-audio","--disable-renderer-backgrounding","--disable-background-timer-throttling",...(process.platform==="darwin"?["--disable-features=WebRtcHideLocalIpsWithMdns"]:[])]}:{})})
    const ctx=await browser.newContext({viewport:{width:1280,height:800}})
    ctx.setDefaultTimeout(15000)
    const errors=[]
    ctx.on("page",p=>p.on("pageerror",e=>errors.push(e.name)))
    const host=await ctx.newPage()
    // Replace the system picker before loading the app. Exercise a delayed promise using only a canvas.
    await host.addInitScript(()=>{
        window.mockPicker=()=>new Promise(resolve=>{
            window.finishPicker=()=>{
                const s=document.createElement("canvas").captureStream(5)
                window.lateTrack=s.getVideoTracks()[0]
                resolve(s)
            }
        })
        Object.defineProperty(navigator,"mediaDevices",{configurable:true,value:{getDisplayMedia:window.mockPicker}})
    })
    await host.goto(url)
    await host.evaluate(()=>{
        if(!window.mockPicker||navigator.mediaDevices.getDisplayMedia!==window.mockPicker)throw Error("picker mock missing")
        document.querySelector("#share").click()
    })
    await host.waitForFunction(()=>!!window.finishPicker)
    await host.click("#demo")
    await host.evaluate(()=>window.finishPicker())
    await host.waitForFunction(()=>window.lateTrack.readyState==="ended")
    console.log(name,"late picker track stopped")
    await host.click("#invite")
    await host.waitForFunction(()=>document.querySelector("#url").value)
    const guest=await ctx.newPage()
    await guest.addInitScript(()=>{
        window.points=[]
        document.addEventListener("pointerdown",e=>{if(e.isPrimary)window.mouseId=e.pointerId},true)
        const native=RTCDataChannel.prototype.send
        RTCDataChannel.prototype.send=function(data){
            if(this.label==="control"&&typeof data==="string"){
                const m=JSON.parse(data)
                if(m.kind==="point"){
                    if(window.failNext)throw new DOMException("synthetic","InvalidStateError")
                    window.points.push(m)
                }
            }
            return native.call(this,data)
        }
    })
    await guest.goto(await host.inputValue("#url"))
    await guest.waitForFunction(()=>document.querySelector("video").videoWidth>0)
    const grant=async active=>{
        // A real host and guest have distinct mice. Do not move the guest pointer while held.
        await host.getByText(active?"Dar controle":"Retirar controle",{exact:true}).evaluate(button=>button.click())
        await guest.waitForFunction(active=>document.querySelector("#rights").textContent===(active?"Controle ativo":"Observador"),active)
    }
    await grant(true)
    const video=guest.locator("video")
    await video.evaluate(v=>{v.style.width="600px";v.style.height="500px"})
    const box=await video.boundingBox()
    const pos=(x,y)=>[box.x+box.width*x,box.y+box.height*y]
    const mouse=guest.mouse
    const count=()=>guest.evaluate(()=>window.points.length)
    const begin=async()=>{await mouse.move(...pos(.25,.5));await mouse.down()}
    await mouse.click(...pos(.5,.02))
    // A real context menu takes ownership of the mouse in WebKit.
    await video.evaluate(v=>{
        const r=v.getBoundingClientRect()
        v.dispatchEvent(new PointerEvent("pointerdown",{isPrimary:true,button:2,buttons:2,
            pointerType:"mouse",pointerId:99,clientX:r.x+200,clientY:r.y+150}))
    })
    assert.equal(await count(),0)
    await begin()
    await mouse.move(...pos(.6,.65))
    await guest.waitForFunction(()=>window.points.length>=2)
    const latest=await guest.evaluate(()=>window.points.at(-1))
    assert.ok(Math.abs(latest.x-.60)<.01&&Math.abs(latest.y-(.5+75/337.5))<.01)
    await host.waitForFunction(latest=>{
        const [x,y]=(document.querySelector("canvas").dataset.cursor||"").split(",").map(Number)
        return Math.abs(x-latest.x)<.001&&Math.abs(y-latest.y)<.001
    },latest)
    const before=await count()
    await video.evaluate(v=>{
        const r=v.getBoundingClientRect()
        for(const type of ["pointerdown","pointermove","pointerup"])
            v.dispatchEvent(new PointerEvent(type,{pointerId:73,pointerType:"touch",isPrimary:false,
                buttons:1,button:0,clientX:r.x+100,clientY:r.y+210}))
    })
    assert.equal(await count(),before)
    await mouse.move(...pos(.65,.52))
    await guest.waitForFunction(n=>window.points.length>n,before)
    await mouse.up()
    console.log(name,"letterbox, primary drag, secondary touch and remote cursor")
    for(const stop of ["pointercancel","lostpointercapture","blur","revoke"]){
        await begin()
        const n=await count()
        if(stop==="revoke"){await grant(false);await grant(true)}
        else await video.evaluate((v,stop)=>{
            if(stop==="blur"){
                window.dispatchEvent(new Event("blur"))
                v.dispatchEvent(new KeyboardEvent("keydown",{key:"ArrowRight",repeat:true}))
            }else v.dispatchEvent(new PointerEvent(stop,{pointerId:window.mouseId}))
        },stop)
        await mouse.move(...pos(.8,.52))
        await mouse.up()
        assert.equal(await count(),n,stop)
        console.log(name,stop,"clears active gesture")
    }
    await video.press("ArrowUp")
    const keys=await count()
    await video.press("Shift")
    await video.evaluate(v=>v.dispatchEvent(new KeyboardEvent("keydown",{key:"ArrowLeft",ctrlKey:true})))
    assert.equal(await count(),keys)
    await guest.evaluate(()=>window.failNext=true)
    await video.press("ArrowDown")
    await guest.waitForFunction(()=>document.querySelector("#status").textContent==="Encerrada")
    assert.equal(await guest.textContent("#rights"),"Observador")
    assert.match(await guest.textContent("#message"),/canal de controle/)
    await host.waitForFunction(()=>!document.querySelector("#peers button"))
    assert.equal(await host.locator("video").evaluate(v=>v.srcObject.active),true)
    assert.deepEqual(errors,[])
    console.log(name,"control channel failure isolated; no page errors")
}finally{
    await browser?.close()
    server.kill()
    if(home)await rm(home,{recursive:true,force:true})
}
