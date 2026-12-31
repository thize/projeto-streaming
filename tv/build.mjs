// Packages the TV shell for Tizen (.wgt) and webOS (.ipk). Node only, no dependencies.
//   node tv/build.mjs [--check] [--sign [profile]] [--ares]
import {createHash} from "node:crypto"
import {spawnSync} from "node:child_process"
import {existsSync} from "node:fs"
import {copyFile,mkdir,readFile,readdir,rm,writeFile} from "node:fs/promises"
import {delimiter,join} from "node:path"
import {fileURLToPath} from "node:url"
import {deflateRawSync,gzipSync} from "node:zlib"

const here=fileURLToPath(new URL(".",import.meta.url))
const dist=fileURLToPath(new URL("../dist/local/tv/",import.meta.url))
const args=process.argv.slice(2)
const shell=["index.html","shell.js","shell.css","stream.png"].map(f=>[f,join(here,"shell",f)])
const targets={
    tizen:[...shell,...["config.xml","icon.png"].map(f=>[f,join(here,"tizen",f)])],
    webos:[...shell,...["appinfo.json","icon.png","largeIcon.png"].map(f=>[f,join(here,"webos",f)])],
}

function need(ok,what){if(!ok)throw Error("invalid: "+what)}
async function pngSize(path){
    const b=await readFile(path)
    need(b.subarray(1,4).toString()==="PNG",path+" is not a PNG")
    return b.readUInt32BE(16)+"x"+b.readUInt32BE(20)
}
async function check(){
    for(const [,path] of [...targets.tizen,...targets.webos])need(existsSync(path),path+" is missing")
    const xml=await readFile(join(here,"tizen","config.xml"),"utf8")
    const app=/<tizen:application id="([A-Za-z0-9]{10})\.([A-Za-z0-9]+)" package="([A-Za-z0-9]{10})" required_version="[\d.]+"\/>/.exec(xml)
    need(app&&app[1]===app[3],"config.xml application id and package")
    for(const part of ['<tizen:profile name="tv-samsung"/>','<content src="index.html"/>','<icon src="icon.png"/>',
        "http://tizen.org/privilege/tv.inputdevice","http://tizen.org/privilege/internet",
        '<access origin="*" subdomains="true"/>',"<tizen:allow-navigation>*</tizen:allow-navigation>",'screen-orientation="landscape"'])
        need(xml.includes(part),"config.xml lacks "+part)
    const info=JSON.parse(await readFile(join(here,"webos","appinfo.json"),"utf8"))
    need(/^[a-z0-9][a-z0-9.+-]+$/.test(info.id)&&!/^com\.(lge|webos|palm)\b/.test(info.id),"appinfo.json id")
    need(/^\d+\.\d+\.\d+$/.test(info.version),"appinfo.json version")
    need(info.type==="web"&&info.main==="index.html"&&info.disableBackHistoryAPI===true,"appinfo.json type, main or back handling")
    need(info.resolution==="1920x1080"&&info.title&&info.vendor&&Array.isArray(info.requiredPermissions),"appinfo.json fields")
    need(await pngSize(join(here,"webos",info.icon))==="80x80","webOS icon must be 80x80")
    need(await pngSize(join(here,"webos",info.largeIcon))==="130x130","webOS largeIcon must be 130x130")
    need(await pngSize(join(here,"tizen","icon.png"))==="512x512","Tizen icon must be 512x512")
    return info
}

const crcTable=Array.from({length:256},(_,n)=>{
    for(let k=0;k<8;k++)n=n&1?0xedb88320^(n>>>1):n>>>1
    return n>>>0
})
function crc32(data){
    let c=0xffffffff
    for(const b of data)c=crcTable[(c^b)&255]^(c>>>8)
    return (c^0xffffffff)>>>0
}
// Fixed 1980-01-01 timestamps keep the archive identical between runs.
function zip(files){
    const body=[],index=[]
    let offset=0
    for(const [name,data] of files){
        const packed=deflateRawSync(data,{level:9}),label=Buffer.from(name)
        const common=Buffer.alloc(26)
        common.writeUInt16LE(20,0);common.writeUInt16LE(8,4);common.writeUInt16LE(0x21,8)
        common.writeUInt32LE(crc32(data),10);common.writeUInt32LE(packed.length,14)
        common.writeUInt32LE(data.length,18);common.writeUInt16LE(label.length,22)
        const local=Buffer.concat([Buffer.from("PK\x03\x04"),common,label,packed])
        const central=Buffer.alloc(46)
        central.write("PK\x01\x02");central.writeUInt16LE(20,4)
        common.copy(central,6);central.writeUInt32LE(offset,42)
        body.push(local);index.push(central,label)
        offset+=local.length
    }
    const directory=Buffer.concat(index),end=Buffer.alloc(22)
    end.write("PK\x05\x06");end.writeUInt16LE(files.length,8);end.writeUInt16LE(files.length,10)
    end.writeUInt32LE(directory.length,12);end.writeUInt32LE(offset,16)
    return Buffer.concat([...body,directory,end])
}
function tarGz(files){
    const blocks=[],folders=new Set()
    function entry(name,data,type,mode){
        const h=Buffer.alloc(512)
        need(Buffer.byteLength(name)<100,"path too long for tar: "+name)
        h.write(name,0)
        const octal=(value,at,length)=>h.write(value.toString(8).padStart(length-1,"0"),at)
        octal(mode,100,8);octal(0,108,8);octal(0,116,8);octal(data.length,124,12);octal(0,136,12)
        h.fill(" ",148,156);h.write(type,156);h.write("ustar\0"+"00",257)
        h.write("root",265);h.write("root",297)
        octal(h.reduce((a,b)=>a+b,0),148,7)
        blocks.push(h,data,Buffer.alloc((512-data.length%512)%512))
    }
    for(const [name,data] of files){
        const parts=name.split("/")
        for(let i=1;i<parts.length;i++){
            const folder=parts.slice(0,i).join("/")+"/"
            if(!folders.has(folder)){folders.add(folder);entry(folder,Buffer.alloc(0),"5",0o755)}
        }
        entry(name,data,"0",0o644)
    }
    const out=gzipSync(Buffer.concat([...blocks,Buffer.alloc(1024)]),{level:9})
    out[9]=255 // gzip stores the build OS here
    return out
}
function ar(members){
    const parts=[Buffer.from("!<arch>\n")]
    for(const [name,data] of members){
        const header=name.padEnd(16)+"0".padEnd(12)+"0".padEnd(6)+"0".padEnd(6)+"100644".padEnd(8)+String(data.length).padEnd(10)+"`\n"
        parts.push(Buffer.from(header),data)
        if(data.length%2)parts.push(Buffer.from("\n"))
    }
    return Buffer.concat(parts)
}
function ipk(info,files){
    const app="usr/palm/applications/"+info.id+"/"
    const packageInfo=Buffer.from(JSON.stringify({id:info.id,version:info.version,app:info.id,vendor:info.vendor},null,2)+"\n")
    const data=[...files.map(([name,bytes])=>[app+name,bytes]),["usr/palm/packages/"+info.id+"/packageinfo.json",packageInfo]]
    const size=data.reduce((n,[,bytes])=>n+bytes.length,0)
    const control=Buffer.from([
        "Package: "+info.id,"Version: "+info.version,"Section: misc","Priority: optional","Architecture: all",
        "Installed-Size: "+size,"Maintainer: N/A <nobody@example.com>","Description: "+info.title,
        "webOS-Package-Format-Version: 2","webOS-Packager-Version: x.y.x","",
    ].join("\n"))
    return ar([["debian-binary",Buffer.from("2.0\n")],["control.tar.gz",tarGz([["control",control]])],["data.tar.gz",tarGz(data)]])
}
function onPath(command){
    const names=process.platform==="win32"?[command+".bat",command+".cmd",command+".exe"]:[command]
    for(const folder of (process.env.PATH||"").split(delimiter))
        for(const name of names)if(folder&&existsSync(join(folder,name)))return join(folder,name)
}
function run(tool,params){
    const windows=process.platform==="win32"
    const quote=s=>windows?'"'+s+'"':s
    const r=spawnSync(quote(tool),params.map(quote),{stdio:"inherit",shell:windows})
    need(r.status===0,tool+" failed")
}
async function printHash(path){
    console.log(createHash("sha256").update(await readFile(path)).digest("hex")+"  "+path)
}

const info=await check()
if(args.includes("--check")){console.log("manifests ok");process.exit(0)}
await rm(dist,{recursive:true,force:true})
const built={}
for(const [target,list] of Object.entries(targets)){
    await mkdir(join(dist,target),{recursive:true})
    for(const [name,path] of list)await copyFile(path,join(dist,target,name))
    built[target]=await Promise.all(list.map(async([name])=>[name,await readFile(join(dist,target,name))]))
    built[target].sort(([a],[b])=>a<b?-1:1)
}
const wgt=join(dist,"Stream-tizen-unsigned.wgt"),ipkPath=join(dist,info.id+"_"+info.version+"_all.ipk")
await writeFile(wgt,zip(built.tizen))
await writeFile(ipkPath,ipk(info,built.webos))
await printHash(wgt)
await printHash(ipkPath)
const sign=args.indexOf("--sign")
if(sign>=0){
    const tizen=onPath("tizen")
    need(tizen,"--sign needs the Tizen CLI (tizen) on PATH")
    const profile=args[sign+1]&&!args[sign+1].startsWith("--")?["-s",args[sign+1]]:[]
    const signed=join(dist,"signed")
    await mkdir(signed,{recursive:true})
    run(tizen,["package","-t","wgt",...profile,"-o",signed,"--",join(dist,"tizen")])
    for(const name of await readdir(signed))await printHash(join(signed,name))
}
if(args.includes("--ares")){
    const ares=onPath("ares-package")
    need(ares,"--ares needs ares-package on PATH")
    const folder=join(dist,"ares")
    await mkdir(folder,{recursive:true})
    run(ares,[join(dist,"webos"),"-o",folder])
    for(const name of await readdir(folder))await printHash(join(folder,name))
}
