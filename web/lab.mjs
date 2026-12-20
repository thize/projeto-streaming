import {chromium} from "playwright-core"
import {spawn,execFileSync} from "node:child_process"
import {once} from "node:events"
import {createInterface} from "node:readline"
import {strict as assert} from "node:assert"
import {resolve} from "node:path"
assert.match(process.env.STREAM_TURN||"",/^turn:127\.0\.0\.1:\d+\?transport=udp$/)
const clip=resolve("target/rtc-synthetic.mp4")
execFileSync("ffmpeg",["-loglevel","error","-y","-f","lavfi","-i","testsrc2=size=640x360:rate=30","-f","lavfi","-i","sine=frequency=440:sample_rate=48000","-t","25","-pix_fmt","yuv420p","-c:v","libx264","-preset","veryfast","-crf","15","-movflags","+faststart",clip])
const server=spawn(resolve("target",process.env.PROFILE||"distribution",process.platform==="win32"?"stream.exe":"stream"),["web","127.0.0.1:0"],{windowsHide:true,stdio:["ignore","pipe","inherit"]})
let browser
try{
    const [url]=await once(createInterface({input:server.stdout}),"line")
    const origin=new URL(url).origin
    const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith("STREAM_")))
    browser=await chromium.launch({headless:true,channel:"chrome",env,args:["--mute-audio","--autoplay-policy=no-user-gesture-required","--disable-background-timer-throttling","--disable-renderer-backgrounding","--disable-backgrounding-occluded-windows"]})
    const context=await browser.newContext({serviceWorkers:"block"})
    let external=0
    await context.route("**/*",async route=>{
        const target=new URL(route.request().url())
        if(target.origin!==origin){external++;return route.abort()}
        if(target.pathname==="/fixture")return route.fulfill({path:clip,contentType:"video/mp4"})
        return route.continue()
    })
    await context.addInitScript(()=>{
        const Native=RTCPeerConnection
        window.RTCPeerConnection=class extends Native{
            constructor(o){super(o);window.peer=this}
        }
        navigator.mediaDevices.getDisplayMedia=async()=>{
            const video=document.createElement("video")
            video.muted=true;video.loop=true;video.playsInline=true
            video.src=URL.createObjectURL(await (await fetch("/fixture")).blob())
            window.clip=video
            await video.play()
            return video.captureStream()
        }
    })
    const host=await context.newPage()
    await host.goto(url)
    await host.click("#share")
    await host.click("#invite",{timeout:5000})
    await host.waitForFunction(()=>document.querySelector("#url").value.length>0)
    const guest=await context.newPage()
    await guest.goto(await host.inputValue("#url"))
    await guest.waitForFunction(()=>document.querySelector("video").currentTime>.4,null,{timeout:23000}).catch(async e=>{
        for(const page of [host,guest])console.error(await page.evaluate(()=>[peer.connectionState,peer.iceConnectionState,peer.iceGatheringState,(peer.localDescription?.sdp?.match(/typ relay/g)||[]).length,(peer.remoteDescription?.sdp?.match(/typ relay/g)||[]).length]))
        throw e
    })
    await host.evaluate(async()=>{
        const sender=peer.getSenders().find(s=>s.track.kind==="video")
        const params=sender.getParameters()
        params.encodings[0].maxBitrate=2500000
        await sender.setParameters(params)
    })
    const read=()=>guest.evaluate(async()=>{
        const report=await peer.getStats(),summary={}
        report.forEach(s=>{
            if(s.type==="candidate-pair"&&s.nominated&&s.state==="succeeded"){
                summary.relay=report.get(s.localCandidateId)?.candidateType==="relay"&&report.get(s.remoteCandidateId)?.candidateType==="relay"
                summary.rttMs=Math.round(s.currentRoundTripTime*1000)
            }
            if(s.type==="inbound-rtp"&&s.kind==="video")Object.assign(summary,{codec:report.get(s.codecId)?.mimeType,width:s.frameWidth,height:s.frameHeight,decoded:s.framesDecoded,dropped:s.framesDropped,lost:s.packetsLost,jitterBuffer:s.jitterBufferDelay,emitted:s.jitterBufferEmittedCount,videoBytes:s.bytesReceived})
            if(s.type==="inbound-rtp"&&s.kind==="audio")summary.audio=report.get(s.codecId)?.mimeType
        })
        return summary
    })
    const before=await read(),begin=performance.now()
    await new Promise(resolve=>setTimeout(resolve,12000))
    const after=await read()
    for(const k of ["decoded","dropped","lost","jitterBuffer","emitted","videoBytes"])after[k]-=before[k]
    after.elapsed_s=(performance.now()-begin)/1000
    after.externalHttpAttempts=external
    assert.equal(external,0)
    assert.ok(after.relay&&after.decoded>0)
    console.log(JSON.stringify(after))
}catch(e){
    console.error("lab failed",e.name,e.stack?.split("\n").filter(s=>s.includes("lab.mjs")).map(s=>s.split("lab.mjs:").pop()))
    process.exitCode=1
}finally{
    await browser?.close()
    server.kill()
}
