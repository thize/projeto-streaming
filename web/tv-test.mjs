// TV client against a real room on loopback, with the synthetic scene only.
//   node tv-test.mjs chrome|msedge|firefox          full run
//   node tv-test.mjs old <path/to/old/chrome.exe>   old engine as the TV, driven over raw CDP
import {strict as assert} from "node:assert"
import {spawn} from "node:child_process"
import {once} from "node:events"
import {createInterface} from "node:readline"
import {fileURLToPath,pathToFileURL} from "node:url"
import {mkdir,mkdtemp,readFile,rm,writeFile} from "node:fs/promises"
import {tmpdir} from "node:os"
import {join} from "node:path"
import {chromium,firefox} from "playwright-core"

const name=process.argv[2]||"chrome",oldBinary=process.argv[3]
const old=name==="old"
const engine={chrome:chromium,msedge:chromium,firefox,old:chromium}[name]
assert.ok(engine&&(!old||oldBinary),"usage: tv-test.mjs chrome|msedge|firefox|old <binary>")
const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith("STREAM_")))
const exe=fileURLToPath(new URL("../target/"+(process.env.PROFILE||"debug")+"/stream"+(process.platform==="win32"?".exe":""),import.meta.url))
const out=fileURLToPath(new URL("../runs/web/",import.meta.url))
const server=spawn(exe,["web","127.0.0.1:0"],{env,windowsHide:true,stdio:["ignore","pipe","inherit"]})
const result={engine:name,steps:[],errors:[],external:[]}
const pass=text=>{result.steps.push(text);console.log(name,text)}
const sleep=ms=>new Promise(r=>setTimeout(r,ms))
const cleanup=[]
let origin="",label=name
try{
    const [url]=await once(createInterface({input:server.stdout}),"line")
    origin=new URL(url).origin
    await mkdir(out,{recursive:true})
    const browser=await engine.launch({headless:true,...(engine===chromium?{channel:old?"chrome":name,args:["--mute-audio","--autoplay-policy=no-user-gesture-required","--disable-renderer-backgrounding","--disable-background-timer-throttling","--disable-backgrounding-occluded-windows",
        // Old engines and macOS cannot resolve the random .local candidates on loopback.
        ...(old||process.platform==="darwin"?["--disable-features=WebRtcHideLocalIpsWithMdns"]:[])]}:{})})
    cleanup.push(()=>browser.close())
    result.hostVersion=browser.version()
    function watch(context){
        context.on("request",r=>{const u=r.url();if(!u.startsWith(origin)&&!/^(data|blob|about|file):/.test(u))result.external.push(u)})
        context.on("page",p=>{
            p.on("pageerror",e=>result.errors.push("pageerror "+e.message))
            p.on("console",m=>{if(m.type()==="error")result.errors.push(m.text()+" "+(m.location().url||""))})
        })
    }
    const hostContext=await browser.newContext({viewport:{width:1280,height:800}})
    watch(hostContext)
    const host=await hostContext.newPage()
    host.setDefaultTimeout(20000)
    await host.goto(url)
    await host.click("#demo")
    const connectCode=async code=>{await host.fill("#tv-code",code);await host.click("#tv-connect")}
    const hostCursor=()=>host.evaluate(()=>document.querySelector("canvas").dataset.cursor||"")
    const grant=async()=>host.getByText("Dar controle",{exact:true}).click()

    if(old)await oldEngine()
    else await current()

    assert.deepEqual(result.external,[],"external requests")
    assert.deepEqual(result.errors,[],"console errors")
    pass("no external requests, no console errors")
    result.ok=true

    async function current(){
        const post=(path,headers)=>fetch(origin+path,{method:"POST",headers:{"Content-Type":"application/json",...headers},body:"{}"}).then(r=>r.status)
        assert.equal(await post("/tv/start",{Origin:"http://evil.example"}),403)
        assert.equal(await post("/tv/start",{}),403)
        assert.equal(await post("/tv/poll",{Origin:origin}),401)
        assert.equal(await post("/tv/poll",{Origin:"http://evil.example",Authorization:"Bearer x"}),403)
        pass("wrong or missing origin refused")

        const context=await browser.newContext({viewport:{width:1920,height:1080},colorScheme:"dark"})
        watch(context)
        await context.addInitScript(()=>{
            window.rumbles=[]
            window.fakePads=[]
            window.peers=[]
            const Peer=window.RTCPeerConnection
            window.RTCPeerConnection=function(...rest){const pc=new Peer(...rest);window.peers.push(pc);return pc}
            Object.defineProperty(navigator,"getGamepads",{configurable:true,value:()=>window.fakePads})
        })
        const tv=await context.newPage()
        tv.setDefaultTimeout(20000)
        await tv.goto(origin+"/tv")
        assert.equal(await tv.locator("#pairing h1 img").evaluate(img=>img.naturalWidth),96)
        const codeShown=page=>page.waitForFunction(()=>/^[2-9A-HJKMNP-Z]{4}-[2-9A-HJKMNP-Z]{4}$/.test(document.querySelector("#code").textContent)&&document.querySelector("#code").textContent)
        const first=await (await codeShown(tv)).jsonValue()
        assert.match(await tv.textContent("#countdown"),/vale por mais \d+ s/)
        const fontSize=await tv.evaluate(()=>parseFloat(getComputedStyle(document.body).fontSize))
        assert.ok(fontSize>=28,"base font at 1920: "+fontSize)
        pass("code and countdown shown at 1920x1080, base font "+fontSize+"px")

        // A remote sends key codes the desktop keyboard does not have.
        const remote=code=>tv.evaluate(code=>{
            const e=new KeyboardEvent("keydown",{bubbles:true,cancelable:true})
            Object.defineProperty(e,"keyCode",{get:()=>code})
            ;(document.activeElement||document.body).dispatchEvent(e)
        },code)
        const key=k=>tv.keyboard.press(k)
        const focused=()=>tv.evaluate(()=>document.activeElement?.id||"")
        const visible=id=>tv.locator("#"+id).isVisible()
        const report=()=>tv.evaluate(()=>window.streamTvReport())

        assert.equal(await focused(),"pair-diag")
        await tv.screenshot({path:join(out,"tv-"+name+"-code-dark.png")})
        await key("ArrowUp")
        assert.equal(await focused(),"theme")
        await key("Enter")
        assert.equal(await tv.evaluate(()=>document.documentElement.dataset.theme),"light")
        await tv.screenshot({path:join(out,"tv-"+name+"-code-light.png")})
        await key("Enter");await key("Enter")
        assert.equal(await tv.evaluate(()=>document.documentElement.hasAttribute("data-theme")),false)
        await key("ArrowDown")
        assert.equal(await focused(),"pair-diag")
        await key("Enter")
        assert.ok(await visible("diag"))
        const idle=await report()
        assert.equal(idle.session,null)
        assert.ok(idle.videoCodecs&&idle.videoCodecs.vp8&&idle.screen&&idle.userAgent)
        await tv.screenshot({path:join(out,"tv-"+name+"-diag.png")})
        await remote(461)
        assert.equal(await visible("diag"),false)
        await remote(405);assert.ok(await visible("diag"))
        await remote(405);assert.equal(await visible("diag"),false)
        pass("theme, focus and diagnostics by keyboard; 461 closes")

        // A network that comes and goes. The browser logs each failed request, and only those are expected.
        const offline=async(path,work)=>{
            const before=result.errors.length
            await tv.route("**"+path,r=>r.abort())
            await work()
            await tv.unroute("**"+path)
            await sleep(200)
            const logged=result.errors.splice(before)
            assert.ok(logged.length&&logged.every(e=>/ERR_FAILED|NetworkError|CORS/.test(e)),logged.join("|"))
        }
        const shown=await tv.textContent("#code")
        await offline("/tv/poll",()=>tv.waitForFunction(()=>document.querySelector("#pair-message").textContent.includes("Sem contato")))
        await tv.waitForFunction(()=>document.querySelector("#pair-message").textContent==="")
        assert.equal(await tv.textContent("#code"),shown)
        pass("the code stays on screen while the network fails")

        const refusals=result.errors.length
        await connectCode("2222-2222")
        await host.waitForFunction(()=>document.querySelector("#message").textContent.includes("Código errado ou vencido"))
        // The browser logs the deliberate 404; nothing else may show up.
        await sleep(200)
        const logged=result.errors.splice(refusals)
        assert.ok(logged.every(e=>/404/.test(e)),logged.join("|"))
        pass("wrong code explained on the panel")

        const code=(await tv.textContent("#code")).toLowerCase().replace("-"," ")
        await connectCode(code)
        await tv.waitForFunction(()=>{const v=document.querySelector("video");return !document.querySelector("#video").hidden&&v.videoWidth>0&&v.currentTime>.5})
        assert.equal(await tv.evaluate(()=>document.querySelector("video").muted),true)
        pass("paired by typed code and video decoding, muted")

        await key("Enter")
        assert.ok(await visible("bar"))
        assert.equal(await focused(),"sound")
        await tv.waitForFunction(()=>!document.querySelector("video").muted)
        assert.equal(await tv.textContent("#sound"),"Som: ligado")
        await key("Enter")
        assert.equal(await tv.evaluate(()=>document.querySelector("video").muted),true)
        await remote(404)
        assert.equal(await tv.evaluate(()=>document.querySelector("video").muted),false)
        pass("first OK turns the sound on; button and green key toggle it")
        await offline("/api",()=>sleep(5000))
        assert.ok(await visible("video"))
        assert.ok((await report()).session)
        pass("a failed request does not end a session that has picture")
        await tv.waitForFunction(()=>document.querySelector("#bar").hidden,null,{timeout:9000})
        pass("action bar hides by itself")

        await grant()
        await tv.waitForFunction(()=>document.querySelector("#control").textContent==="Controle: ligar ponteiro")
        await key("ArrowRight")
        await key("ArrowRight")
        assert.equal(await focused(),"control")
        await tv.screenshot({path:join(out,"tv-"+name+"-video.png")})
        await key("Enter")
        await host.waitForFunction(()=>document.querySelector("canvas").dataset.cursor)
        const start=await hostCursor()
        await key("ArrowRight");await key("ArrowDown");await key("Enter")
        await host.waitForFunction(start=>{
            const [x,y]=document.querySelector("canvas").dataset.cursor.split(",").map(Number)
            const [a,b]=start.split(",").map(Number)
            return x>a+.02&&y>b+.02
        },start)
        pass("control granted; arrows and OK send point to the owner")
        await remote(10009)
        assert.equal(await tv.textContent("#control"),"Controle: ligar ponteiro")
        assert.equal(await visible("confirm"),false)

        await tv.evaluate(()=>{
            const button=value=>({pressed:value>0,value})
            window.fakePads=[{index:0,id:"Test pad",connected:true,mapping:"standard",
                buttons:Array.from({length:17},(_,i)=>button(i===0?1:0)),axes:[.5,0,0,0],
                vibrationActuator:{playEffect:(type,p)=>{window.rumbles.push([type,p.strongMagnitude]);return Promise.resolve()},reset:()=>Promise.resolve()}}]
        })
        await host.waitForFunction(()=>(document.querySelector("canvas").dataset.gamepad||"").startsWith("0:4096:16384"))
        await host.click("#test-rumble")
        await tv.waitForFunction(()=>window.rumbles.length===1)
        pass("simulated gamepad reaches the owner; rumble reaches the pad")

        const connection=state=>tv.evaluate(state=>{
            const pc=window.peers[window.peers.length-1]
            if(state)Object.defineProperty(pc,"connectionState",{configurable:true,value:state})
            else delete pc.connectionState
            pc.dispatchEvent(new Event("connectionstatechange"))
        },state)
        const stick=x=>tv.evaluate(x=>{window.fakePads[0].axes=[x,0,0,0]},x)
        await connection("disconnected")
        await stick(-.5)
        await connection()
        await host.waitForFunction(()=>(document.querySelector("canvas").dataset.gamepad||"").startsWith("0:4096:-16384"))
        await stick(.5)
        await host.waitForFunction(()=>(document.querySelector("canvas").dataset.gamepad||"").startsWith("0:4096:16384"))
        pass("the gamepad comes back when the connection recovers")

        const hide=hidden=>tv.evaluate(hidden=>{
            Object.defineProperty(document,"hidden",{configurable:true,value:hidden})
            document.dispatchEvent(new Event("visibilitychange"))
        },hidden)
        await hide(true)
        await host.waitForFunction(()=>(document.querySelector("canvas").dataset.gamepad||"").startsWith("0:0:0"))
        assert.deepEqual(await tv.evaluate(()=>{const v=document.querySelector("video");return[v.paused,v.muted]}),[true,true])
        await hide(false)
        assert.ok(await visible("paused"))
        assert.equal(await focused(),"resume")
        await key("Enter")
        await tv.waitForFunction(()=>!document.querySelector("video").paused&&document.querySelector("#paused").hidden)
        await remote(10252)
        assert.ok(await visible("paused"))
        await remote(10252)
        await tv.waitForFunction(()=>!document.querySelector("video").paused)
        pass("hidden tab and play/pause key pause, neutralize and resume")

        await key("Enter")
        assert.ok(await visible("bar"))
        await remote(405)
        assert.equal(await visible("bar"),false)
        await tv.waitForFunction(()=>{const s=window.streamTvReport().session;return s&&s.fps>0&&s.codec&&s.resolution})
        const live=await report()
        assert.ok(live.session.framesDecoded>0&&live.session.rttMs!==undefined)
        assert.equal(live.gamepads[0].id,"Test pad")
        assert.equal(live.lastKey,405)
        assert.ok(JSON.parse(await tv.textContent("#diag-json")).session)
        result.session=live.session
        result.videoCodecs=live.videoCodecs
        result.mse=live.mse
        await tv.screenshot({path:join(out,"tv-"+name+"-diag-session.png")})
        await key("Escape")
        pass("session diagnostics: "+JSON.stringify(live.session))

        const expiring=await context.newPage()
        await expiring.clock.install()
        await expiring.goto(origin+"/tv")
        const before=await (await codeShown(expiring)).jsonValue()
        await expiring.clock.runFor(2000)
        await expiring.clock.fastForward(125000)
        for(let i=0;i<50&&await expiring.textContent("#code")===before;i++){await expiring.clock.runFor(1000);await sleep(100)}
        const after=await (await codeShown(expiring)).jsonValue()
        assert.notEqual(after,before)
        assert.notEqual(after,first)
        await expiring.close()
        pass("expired code renewed by itself")

        await remote(10009)
        assert.ok(await visible("confirm"))
        assert.equal(await focused(),"confirm-no")
        await remote(461)
        assert.equal(await visible("confirm"),false)
        await remote(403)
        await key("ArrowRight")
        assert.equal(await focused(),"confirm-yes")
        await key("Enter")
        await host.waitForFunction(()=>!document.querySelector("#peers button"))
        await codeShown(tv)
        assert.equal(await tv.evaluate(()=>document.querySelector("video").srcObject),null)
        pass("10009/461/red drive the exit prompt; leaving removes the guest on the owner")

        // Owner panel: codec preference and theme switch.
        for(const theme of ["light","dark"]){
            await host.selectOption("#theme",theme)
            assert.equal(await host.evaluate(()=>document.documentElement.dataset.theme),theme)
            await host.screenshot({path:join(out,"tv-"+name+"-owner-"+theme+".png"),fullPage:true})
        }
        await host.selectOption("#theme","system")
        result.ownerSendsHevc=await host.evaluate(()=>!document.querySelector("#codec-hevc").disabled)
        if(result.ownerSendsHevc){
            await host.selectOption("#codec","hevc")
            await connectCode(await tv.textContent("#code"))
            await tv.waitForFunction(()=>{const s=window.streamTvReport().session;return s&&s.codec&&s.framesDecoded>10})
            result.hevcChoiceCodec=(await report()).session.codec
            assert.ok(["H265","H264"].includes(result.hevcChoiceCodec))
            pass("HEVC preference chosen on the panel, negotiated "+result.hevcChoiceCodec)
            await remote(403);await key("ArrowRight");await key("Enter")
            await host.waitForFunction(()=>!document.querySelector("#peers button"))
            await host.selectOption("#codec","h264")
        }else pass("this engine cannot send H.265; option disabled")

        const back=await context.newPage()
        await back.goto(pathToFileURL(fileURLToPath(new URL("../tv/shell/index.html",import.meta.url))).href)
        await back.evaluate(origin=>{location.href=origin+"/tv"},origin)
        await codeShown(back)
        await back.keyboard.press("Escape")
        await back.waitForURL(/shell\/index\.html$/)
        pass("Back on the code screen returns to the previous page")
        await back.addInitScript(()=>{delete window.RTCPeerConnection})
        await back.evaluate(origin=>{location.href=origin+"/tv"},origin)
        await back.waitForFunction(()=>document.querySelector("#error-text")?.textContent.includes("WebRTC"))
        await back.keyboard.press("Escape")
        await back.waitForURL(/shell\/index\.html$/)
        pass("Back leaves the page on a TV without WebRTC")
        await back.close()
        await shell(browser)
    }

    async function shell(browser){
        const context=await browser.newContext({viewport:{width:1920,height:1080},colorScheme:"dark"})
        watch(context)
        const page=await context.newPage()
        page.setDefaultTimeout(10000)
        const file=pathToFileURL(fileURLToPath(new URL("../tv/shell/index.html",import.meta.url))).href
        await page.goto(file)
        assert.equal(await page.locator("h1 img").evaluate(img=>img.naturalWidth),96)
        const focused=()=>page.evaluate(()=>document.activeElement?.id||"")
        assert.equal(await focused(),"address")
        for(const bad of ["","stream.example","http://stream.example","https://stream.example/path","https://user@stream.example","https://stream.example:99999","ftp://x","https://a b"]){
            await page.fill("#address",bad)
            await page.click("#open")
            assert.equal(page.url(),file,bad)
            assert.notEqual(await page.textContent("#message"),"",bad)
        }
        const normalized=await page.evaluate(()=>["https://Stream.Example","https://stream.example:8443/","https://[fd00::1]:443","http://localhost:8080"].map(window.parseAddress))
        assert.deepEqual(normalized,["https://stream.example","https://stream.example:8443","https://[fd00::1]","http://localhost:8080"])
        await page.fill("#address",origin)
        await page.press("#address","ArrowDown")
        assert.equal(await focused(),"open")
        await page.keyboard.press("Enter")
        await page.waitForURL(origin+"/tv")
        await page.goto(file)
        assert.deepEqual(await page.locator("#recent button").allTextContents(),[origin])
        await page.evaluate(()=>localStorage.setItem("stream-tv-addresses",JSON.stringify(["https://a.example","bad","https://b.example","https://c.example","https://d.example","https://e.example","https://f.example"])))
        await page.reload()
        assert.equal(await page.locator("#recent button").count(),5)
        await page.click("#theme")
        assert.equal(await page.evaluate(()=>document.documentElement.dataset.theme),"light")
        await page.click("#diag-open")
        const local=await page.evaluate(()=>window.streamTvReport())
        assert.ok(local.userAgent&&local.screen&&"videoCodecs" in local)
        await page.keyboard.press("Escape")
        assert.equal(await page.locator("#diag").isVisible(),false)
        await page.screenshot({path:join(out,"tv-"+name+"-shell.png")})
        pass("shell over file://: validation, five recent addresses, navigation, theme, diagnostics")
        await context.close()
    }

    async function oldEngine(){
        const profile=await mkdtemp(join(tmpdir(),"stream-old-"))
        const child=spawn(oldBinary,["--headless","--disable-gpu","--mute-audio","--no-first-run","--autoplay-policy=no-user-gesture-required","--remote-debugging-port=0","--user-data-dir="+profile,"--window-size=1920,1080","about:blank"],{stdio:"ignore",windowsHide:true})
        cleanup.push(async()=>{child.kill();await sleep(1500);await rm(profile,{recursive:true,force:true}).catch(()=>{})})
        let port
        for(let i=0;i<100&&!port;i++){
            await sleep(200)
            port=await readFile(join(profile,"DevToolsActivePort"),"utf8").then(t=>t.split("\n")[0],()=>undefined)
        }
        assert.ok(port,"old engine did not open its debugging port")
        const list=await (await fetch("http://127.0.0.1:"+port+"/json/list")).json()
        const socket=new WebSocket(list.find(t=>t.type==="page").webSocketDebuggerUrl)
        await new Promise((resolve,reject)=>{socket.onopen=resolve;socket.onerror=reject})
        let next=0
        const waiting=new Map()
        socket.onmessage=e=>{
            const m=JSON.parse(e.data)
            if(m.id){waiting.get(m.id)?.(m);waiting.delete(m.id);return}
            if(m.method==="Runtime.exceptionThrown")result.errors.push("exception "+JSON.stringify(m.params.exceptionDetails.exception?.description||m.params.exceptionDetails.text))
            if(m.method==="Runtime.consoleAPICalled"&&m.params.type==="error")result.errors.push("console "+m.params.args.map(a=>a.value||a.description).join(" "))
            if(m.method==="Log.entryAdded"&&m.params.entry.level==="error")result.errors.push("log "+m.params.entry.text+" "+(m.params.entry.url||""))
            if(m.method==="Network.requestWillBeSent"){const u=m.params.request.url;if(!u.startsWith(origin)&&!/^(data|blob|about|file):/.test(u))result.external.push(u)}
        }
        const cdp=(method,params={})=>new Promise((resolve,reject)=>{
            const id=++next
            const timer=setTimeout(()=>reject(Error(method+" timed out")),15000)
            waiting.set(id,m=>{clearTimeout(timer);m.error?reject(Error(method+": "+m.error.message)):resolve(m.result)})
            socket.send(JSON.stringify({id,method,params}))
        })
        const evaluate=async expression=>{
            const r=await cdp("Runtime.evaluate",{expression,returnByValue:true,awaitPromise:true})
            if(r.exceptionDetails)throw Error(expression+" -> "+r.exceptionDetails.exception?.description)
            return r.result.value
        }
        const until=async(what,expression)=>{
            for(let i=0;i<150;i++){
                const value=await evaluate(expression)
                if(value)return value
                await sleep(200)
            }
            const state=await evaluate("JSON.stringify({view:['pairing','wait','video','error'].filter(i=>!document.getElementById(i).hidden),error:document.getElementById('error-text').textContent,message:document.getElementById('pair-message').textContent,report:window.streamTvReport&&window.streamTvReport().session})")
            throw Error(what+" not reached: "+state)
        }
        const press=async code=>{
            await cdp("Input.dispatchKeyEvent",{type:"rawKeyDown",windowsVirtualKeyCode:code,nativeVirtualKeyCode:code})
            await cdp("Input.dispatchKeyEvent",{type:"keyUp",windowsVirtualKeyCode:code,nativeVirtualKeyCode:code})
        }
        const version=await cdp("Browser.getVersion")
        result.tvVersion=version.product
        label=name+"-"+version.product.split("/")[1].split(".")[0]
        console.log(name,"TV engine",version.product)
        for(const domain of ["Runtime","Log","Network","Page"])await cdp(domain+".enable")
        const shot=async file=>writeFile(join(out,"tv-"+label+"-"+file+".png"),Buffer.from((await cdp("Page.captureScreenshot")).data,"base64"))
        // The packaged shell first, then the hand-over to /tv exactly as the TV app does it.
        await cdp("Page.navigate",{url:pathToFileURL(fileURLToPath(new URL("../tv/shell/index.html",import.meta.url))).href})
        await until("packaged shell","!!window.streamTvReport&&!!window.parseAddress")
        assert.equal(await evaluate("window.parseAddress('http://stream.example')"),null)
        assert.equal(await evaluate("window.streamTvReport().app"),"stream-tv-shell")
        await shot("shell")
        pass("packaged shell runs")
        await evaluate("document.getElementById('address').value="+JSON.stringify(origin)+";document.getElementById('open').click()")
        await sleep(500)
        const code=await until("pairing code","(()=>{const c=document.getElementById('code');return c&&/^[2-9A-Z]{4}-[2-9A-Z]{4}$/.test(c.textContent)&&c.textContent})()")
        assert.deepEqual(result.errors,[],"errors while loading /tv")
        pass("/tv loads without errors and shows a code")
        await shot("code")
        result.capabilities=await evaluate("window.streamTvReport()")
        await connectCode(code)
        await until("decoded video","(()=>{const v=document.getElementById('screen'),s=window.streamTvReport().session;return !document.getElementById('video').hidden&&v.videoWidth>0&&s&&s.framesDecoded>10})()")
        result.session=await evaluate("window.streamTvReport().session")
        pass("paired and decoding "+JSON.stringify(result.session))
        await press(13)
        await until("sound","!document.getElementById('screen').muted&&!document.getElementById('bar').hidden")
        await shot("video")
        await grant()
        await until("control","window.streamTvReport().session.control")
        // The bar is already open with the focus on Som, unless it has timed out.
        if(await evaluate("document.getElementById('bar').hidden"))await press(39)
        await press(39)
        assert.equal(await evaluate("document.activeElement.id"),"control")
        await press(13)
        await host.waitForFunction(()=>document.querySelector("canvas").dataset.cursor)
        const start=await hostCursor()
        await press(39)
        await host.waitForFunction(start=>document.querySelector("canvas").dataset.cursor!==start,start)
        pass("remote keys turn the sound on and move the owner's pointer")
        await press(8);await press(8)
        await until("exit prompt","!document.getElementById('confirm').hidden")
        await press(39);await press(13)
        await host.waitForFunction(()=>!document.querySelector("#peers button"))
        pass("leaving removes the guest on the owner")
        socket.close()
    }
}catch(e){
    result.failure=String(e.message||e)
    console.error(label,"FAILED",result.failure,result.errors)
    process.exitCode=1
}finally{
    for(const step of cleanup.reverse())await step().catch(()=>{})
    server.kill()
    await mkdir(out,{recursive:true})
    await writeFile(join(out,"tv-"+label+".json"),JSON.stringify(result,null,2)+"\n")
}
