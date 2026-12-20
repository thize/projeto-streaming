// Simulador local. Cada registro representa a identidade de um host fictício.
const storageKey='stream.ux.devices.v2'
const examples=[
 {name:'Atlas',ip:'192.168.1.42',os:'Windows 11'},
 {name:'Estúdio',ip:'192.168.1.16',os:'macOS',rights:['Mouse','Teclado']},
 {name:'Sala',ip:'192.168.1.25',os:'Windows 11'},
 {name:'Orion',ip:'192.168.1.51',os:'Windows 10',offline:true,rights:['Mouse']}
]
let devices=examples, disk=true
try{devices=JSON.parse(localStorage.getItem(storageKey))||examples}catch{disk=false}
function save(){
 try{localStorage.setItem(storageKey,JSON.stringify(devices))}catch{disk=false}
}
let current=devices[0], guest=false, draft=[], rotating='', deadline=0
const titlePC=()=>current.name
const registered=()=>!!current.rights
const rights=()=>guest?['Mouse']:current.rights||[]
const hasPassword=d=>d.password||d.rotate
const codes=new Map()
function choose(d){
 if(d!==current){
  guest=false;clearAccess();current=d;[rotating,deadline]=codes.get(d)||['',0]
  virtual=d.virtual!==false;hidden=new Set(d.hidden||[])
 }
 paired=registered()||guest;paused=!!d.paused
}
function monitor(i){
 const hue=['#79dfc6','#b8a5ff','#ffb281','#89929c'][i%4]
 return `<svg viewBox="0 0 240 136" aria-hidden="true" style="color:${hue}">
 <rect x="48" y="13" width="144" height="93" rx="8" fill="#10171e" stroke="currentColor" stroke-width="3"/>
 <clipPath id="display${i}"><rect x="55" y="20" width="130" height="79" rx="4"/></clipPath>
 <g clip-path="url(#display${i})" fill="currentColor"><rect x="55" y="20" width="130" height="79" opacity=".13"/>
 <circle cx="${i%2?94:149}" cy="50" r="17" opacity=".85"/>
 <path d="M45 90L111 38L181 96V110H45" opacity=".45"/>
 <path d="M50 67L105 90L177 52L200 99H50" opacity=".7"/></g>
 <path d="M120 107V120M95 121H145" stroke="currentColor" stroke-width="5" stroke-linecap="round"/></svg>`
}
function home(){
 const count=devices.filter(d=>!d.offline).length
 return '<em>Rede local</em><div class="bar"><h1>Computadores</h1>'+actions(b('Atualizar','scan'),primary('+ Adicionar por IP','manual'))+'</div><p>'+count+' online · '+devices.filter(d=>d.rights).length+' registrados</p>'+
 (pending?pairBox():'')+'<div class="machines">'+devices.map((d,i)=>{
 const same=d===current, busy=same&&(pending||live)
 const state=d.offline?'Offline':d.paused?'Pausado':busy?status():'Online'
 const label=d.offline?'Ver detalhes':d.paused?'Abrir host':busy?(live?'Retomar':'Ver pedido'):d.rights||same&&guest?'Conectar':'Adicionar'
 return '<article class="'+(d.offline?'offline':'')+'">'+
 b('<div class="bar"><span>● '+state+'</span><small>'+(d.rights?'Registrado':'Novo')+'</small></div>'+monitor(i)+'<strong>'+d.name+'</strong><small>'+d.os+' · '+d.ip+'</small><div class="link">'+label+' →</div>','open'+i,'machine')+
 (hasPassword(d)&&!d.paused&&!d.offline?b('Entrar com senha','login'+i,'plain'):'')+'</article>'
 }).join('')+'</div>'
}
function openPC(d,password=false){
 if(d.offline)return ask(d.name+' está offline','Ligue o computador e confira a rede. O registro continua salvo.',primary('Atualizar','scan'))
 if((pending||live)&&current!==d){note='Finalize o pedido ou a sessão em '+titlePC()+' antes de trocar de PC.';return render()}
 choose(d)
 if(paused||pending)return go(4)
 if(live)return go(2)
 if(password)return ask('Entrar em '+titlePC(),'Acesso de tela e mouse até desconectar. Use a senha configurada no host.<input type="password" aria-label="Senha" autocomplete="off">',primary('Entrar','verify'))
 if(paired)return go(1)
 draft=['Mouse'];pair()
}
function permissions(list){
 return '<div class="rights"><label><input type="checkbox" checked disabled>Tela</label>'+['Mouse',...caps].map((key,i)=>'<label><input type="checkbox" data-right="'+i+'" '+(list.includes(key)?'checked':'')+'>'+key+'</label>').join('')+'</div>'
}
function pairBox(){
 return panel('<em>MacBook → '+titlePC()+'</em><div class="code">'+code+'</div><p>Compare os números nas duas telas. O pedido expira em <span id="timer">'+ttl()+'</span> s. O registro vale até você revogá-lo.</p>',page===4?'<h2>Permitir neste computador</h2>'+permissions(draft)+'<p>Os recursos desmarcados ficam bloqueados.</p>'+actions(primary('Aceitar e registrar','approve'),b('Recusar','deny','danger')):actions(primary('Ver pedido no host','p4'),b('Cancelar','cancel')))
}
function rotate(){
 rotating=String(crypto.getRandomValues(new Uint32Array(1))[0]%900000+100000)
 deadline=Date.now()+300000
 codes.set(current,[rotating,deadline])
}
function access(){
 if(current.rotate&&Date.now()>=deadline)rotate()
 return '<em>'+titlePC()+'</em><h1>Acessos</h1>'+panel(registered()?row('MacBook','Registrado até revogação · alterações imediatas',b('Revogar','revoke','danger'))+permissions(current.rights):row('Nenhum dispositivo registrado','Aprove um pedido em Este PC.',b('Este PC','p4')))+
 '<h2>Entrada sem registro</h2><p>Opcional · tela e mouse por uma sessão. A senha não registra o aparelho.</p>'+panel(
 row('Senha permanente',current.password?'Configurada':'Desativada',actions(b(current.password?'Alterar':'Definir','setPass'),current.password?b('Remover','delPass') :'')),
 row('Senha temporária',current.rotate?'<span class="pin">'+rotating+'</span> · muda a cada 5 minutos e após o uso':'Desativada',actions(current.rotate?b('Renovar','renew'):'',b(current.rotate?'Desativar':'Ativar','togglePass'))))
}
async function derive(value,salt){
 const bytes=new TextEncoder()
 const key=await crypto.subtle.importKey('raw',bytes.encode(value),'PBKDF2',false,['deriveBits'])
 const bits=await crypto.subtle.deriveBits({name:'PBKDF2',salt:bytes.encode(salt),iterations:600000,hash:'SHA-256'},key,256)
 return Array.from(new Uint8Array(bits)).join('-')
}
async function passwordAction(action,value){
 const d=current
 if(action==='savePass'){
  if(value.length<8)return ask('Use pelo menos 8 caracteres','Escolha uma senha fictícia.',primary('Tentar de novo','setPass'))
  const salt=crypto.randomUUID()
  d.password={salt,hash:await derive(value,salt)}
  save();note='Senha de demonstração configurada.';return render()
 }
 const temporary=d.rotate&&deadline>Date.now()&&value===rotating
 const permanent=d.password
 const valid=temporary||permanent&&await derive(value,permanent.salt)===permanent.hash
 if(d!==current||pending||live||paused||d.password!==permanent)return
 if(!valid)return ask('Senha inválida ou expirada','Confira a senha no host.',primary('Tentar novamente','login'+devices.indexOf(d)))
 if(temporary)rotate()
 paired=guest=true;note='Acesso por senha · tela e mouse até desconectar.';go(1)
}
