// Packaged shell: asks for the server address and hands the screen over to its /tv page.
// Plain ES2017 with no build step; the oldest target is Chromium 68.
"use strict"
const $=id=>document.getElementById(id)
const store="stream-tv-addresses"

// Only an origin: HTTPS, or plain HTTP on this device for development.
function parseAddress(text){
    const m=/^(https?):\/\/(\[[0-9a-f:]+\]|[a-z0-9-]+(?:\.[a-z0-9-]+)*)(?::(\d{1,5}))?\/?$/i.exec(String(text).trim())
    if(!m||(m[3]&&(Number(m[3])<1||Number(m[3])>65535)))return null
    const scheme=m[1].toLowerCase(),host=m[2].toLowerCase()
    if(scheme==="http"&&host!=="127.0.0.1"&&host!=="localhost")return null
    const standard=scheme==="https"?443:80
    return scheme+"://"+host+(m[3]&&Number(m[3])!==standard?":"+Number(m[3]):"")
}
window.parseAddress=parseAddress
function recent(){
    try{
        const list=JSON.parse(localStorage.getItem(store)||"[]")
        return Array.isArray(list)?list.filter(a=>parseAddress(a)===a).slice(0,5):[]
    }catch(e){return[]}
}
function open(text){
    const origin=parseAddress(text)
    if(!origin){
        $("message").textContent="Use um endereço como https://nome:porta, sem nada depois."
        return
    }
    try{localStorage.setItem(store,JSON.stringify([origin].concat(recent().filter(a=>a!==origin)).slice(0,5)))}catch(e){/* storage disabled */}
    location.href=origin+"/tv"
}
function listRecent(){
    const box=$("recent")
    while(box.firstChild)box.removeChild(box.firstChild)
    const list=recent()
    for(const address of list){
        const b=document.createElement("button")
        b.type="button";b.textContent=address;b.onclick=()=>open(address)
        box.appendChild(b)
    }
    if(list.length&&!$("address").value)$("address").value=list[0]
}

const themes=["system","light","dark"],themeNames=["Sistema","Claro","Escuro"]
let theme=0
function applyTheme(){
    if(theme===0)document.documentElement.removeAttribute("data-theme")
    else document.documentElement.setAttribute("data-theme",themes[theme])
    $("theme").textContent="Tema: "+themeNames[theme]
}
try{theme=Math.max(0,themes.indexOf(localStorage.getItem("stream-theme")))}catch(e){/* storage disabled */}

function focusables(){
    const root=$("diag").hidden?document.body:$("diag")
    return Array.from(root.querySelectorAll("button,input,[data-scroll]")).filter(el=>el.getClientRects().length>0)
}
function move(dir){
    const list=focusables(),current=document.activeElement
    if(list.indexOf(current)<0){if(list[0])list[0].focus();return}
    if(current.hasAttribute("data-scroll")&&(dir==="up"||dir==="down")){
        const before=current.scrollTop
        current.scrollTop+=(dir==="up"?-1:1)*current.clientHeight*.6
        if(current.scrollTop!==before)return
    }
    const horizontal=dir==="left"||dir==="right",sign=dir==="left"||dir==="up"?-1:1
    const center=el=>{const r=el.getBoundingClientRect();return[r.left+r.width/2,r.top+r.height/2]}
    const from=center(current)
    let best,bestScore=Infinity
    for(const el of list){
        if(el===current)continue
        const to=center(el)
        const along=(horizontal?to[0]-from[0]:to[1]-from[1])*sign
        if(along<=1)continue
        const score=along+2*Math.abs(horizontal?to[1]-from[1]:to[0]-from[0])
        if(score<bestScore){bestScore=score;best=el}
    }
    if(best)best.focus()
}

let lastKey=0,platformVersion="",model=""
function report(){
    const ua=navigator.userAgent,chromium=/Chrom(?:e|ium)\/([\d.]+)/.exec(ua)
    const receiver=window.RTCRtpReceiver
    const list=receiver&&receiver.getCapabilities&&receiver.getCapabilities("video")
    let videoCodecs=null
    if(list){
        const has=name=>list.codecs.some(c=>c.mimeType.toLowerCase()==="video/"+name)
        const h264Profiles=[]
        for(const c of list.codecs){
            const id=/profile-level-id=([0-9a-f]{6})/i.exec(c.sdpFmtpLine||"")
            if(id&&c.mimeType.toLowerCase()==="video/h264"&&h264Profiles.indexOf(id[1])<0)h264Profiles.push(id[1])
        }
        videoCodecs={h264:has("h264"),h264Profiles,h265:has("h265"),vp8:has("vp8"),vp9:has("vp9"),av1:has("av1")||has("av1x")}
    }
    let mse=null
    if(window.MediaSource&&MediaSource.isTypeSupported){
        const can=codec=>MediaSource.isTypeSupported('video/mp4; codecs="'+codec+'"')
        mse={h264_4k60:can("avc1.640034"),hevcMain:can("hvc1.1.6.L153.B0"),hevcMain10:can("hvc1.2.4.L153.B0"),av1:can("av01.0.13M.08")}
    }
    let pads=[]
    try{pads=Array.from(navigator.getGamepads()).filter(Boolean)}catch(e){/* no gamepad support */}
    return{
        app:"stream-tv-shell",
        userAgent:ua,
        chromium:chromium?chromium[1]:null,
        platform:window.tizen||/Tizen/i.test(ua)?"Tizen":window.webOS||/Web0S|webOS/i.test(ua)?"webOS":"outra",
        platformVersion,
        model,
        screen:screen.width+"x"+screen.height,
        devicePixelRatio,
        webrtc:!!window.RTCPeerConnection,
        videoCodecs,
        mse,
        gamepads:pads.map(p=>({index:p.index,id:p.id,mapping:p.mapping,buttons:p.buttons.length,axes:p.axes.length,vibration:!!p.vibrationActuator})),
        lastKey,
    }
}
window.streamTvReport=report
function renderDiag(){
    const r=report(),list=$("diag-list")
    const yes=v=>v?"sim":"não"
    const c=r.videoCodecs,m=r.mse
    const rows=[
        ["Motor",r.chromium?"Chromium "+r.chromium:"não identificado"],
        ["Plataforma",[r.platform,r.platformVersion,r.model].filter(Boolean).join(" ")],
        ["Navegador",r.userAgent],
        ["Tela",r.screen+" · densidade "+r.devicePixelRatio],
        ["WebRTC",yes(r.webrtc)],
        ["Codecs WebRTC",c?"H.264 "+yes(c.h264)+" · HEVC "+yes(c.h265)+" · VP8 "+yes(c.vp8)+" · VP9 "+yes(c.vp9)+" · AV1 "+yes(c.av1):"não informado"],
        ["Decodificação (MSE)",m?"H.264 4K60 "+yes(m.h264_4k60)+" · HEVC "+yes(m.hevcMain)+" · HEVC 10 bits "+yes(m.hevcMain10)+" · AV1 "+yes(m.av1):"não informado"],
        ["Controles",r.gamepads.length?r.gamepads.map(p=>p.id).join("; "):"nenhum"],
        ["Última tecla",r.lastKey],
    ]
    while(list.firstChild)list.removeChild(list.firstChild)
    for(const row of rows){
        const dt=document.createElement("dt"),dd=document.createElement("dd")
        dt.textContent=row[0];dd.textContent=String(row[1])
        list.appendChild(dt);list.appendChild(dd)
    }
    $("diag-json").textContent=JSON.stringify(r)
}
function setDiag(open){
    $("diag").hidden=!open
    if(open){renderDiag();$("diag-body").focus()}
    else $("diag-open").focus()
}
function quit(){
    try{
        if(window.tizen&&tizen.application){tizen.application.getCurrentApplication().exit();return}
        if(window.webOS&&webOS.platformBack){webOS.platformBack();return}
        if(window.webOSSystem&&webOSSystem.platformBack){webOSSystem.platformBack();return}
    }catch(e){/* fall through */}
    window.close()
}
document.addEventListener("keydown",e=>{
    const code=e.keyCode,typing=e.target===$("address")
    lastKey=code
    // In the text field, Backspace and the horizontal arrows belong to the caret.
    if(code===10009||code===461||code===27||(code===8&&!typing)){
        e.preventDefault()
        if(e.repeat)return
        if(!$("diag").hidden)setDiag(false)
        else if(typing)$("open").focus()
        else quit()
        return
    }
    // Done and Cancel on the Samsung on-screen keyboard.
    if(code===65376||code===65385){e.preventDefault();$("open").focus();return}
    if(code===405){e.preventDefault();setDiag($("diag").hidden);return}
    if(code===403){e.preventDefault();quit();return}
    const dir=code===37?"left":code===38?"up":code===39?"right":code===40?"down":undefined
    if(dir){
        if(typing&&(dir==="left"||dir==="right"))return
        e.preventDefault();move(dir)
    }else if(code===13&&!typing){
        e.preventDefault()
        if(!e.repeat&&document.activeElement.click)document.activeElement.click()
    }
    if(!$("diag").hidden)renderDiag()
})
$("form").onsubmit=e=>{e.preventDefault();open($("address").value)}
$("theme").onclick=()=>{
    theme=(theme+1)%themes.length
    applyTheme()
    try{localStorage.setItem("stream-theme",themes[theme])}catch(e){/* storage disabled */}
}
$("diag-open").onclick=()=>setDiag(true)
$("diag-close").onclick=()=>setDiag(false)
$("quit").onclick=quit
try{
    for(const name of ["ColorF0Red","ColorF2Yellow"])tizen.tvinputdevice.registerKey(name)
}catch(e){/* not a Tizen TV */}
try{
    const v=tizen.systeminfo.getCapability("http://tizen.org/feature/platform.version")
    if(typeof v==="string")platformVersion=v
}catch(e){/* not a Tizen TV */}
try{
    webOS.deviceInfo(info=>{platformVersion=info.version||"";model=info.modelName||""})
}catch(e){/* webOSTV.js absent */}
applyTheme()
listRecent()
$("address").focus()
