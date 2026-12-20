const $=s=>document.querySelector(s),modal=$('dialog')
const paths={
 home:'M3 10L12 3L21 10V21H15V14H9V21H3Z',
 screen:'M2 4H22V17H2ZM12 17V21M7 21H17',
 lock:'M5 10H19V21H5ZM8 10V7A4 4 0 0 1 16 7V10M12 15V17',
 net:'M2 9Q12 0 22 9M5 13Q12 6 19 13M8 17Q12 13 16 17M12 20V21',
 play:'M6 3L21 12L6 21Z',pause:'M8 5V19M16 5V19',plus:'M12 4V20M4 12H20',
 signal:'M4 20V17M9 20V13M14 20V9M19 20V4',
 logo:'M3 7L12 2L21 7L12 12ZM3 12L12 17L21 12M3 17L12 22L21 17',
 arrow:'M4 12H20M13 5L20 12L13 19'
}
const icon=k=>k?'<svg viewBox="0 0 24 24"><path d="'+paths[k]+'"/></svg>':''
const button=(a,t,k='',cls='')=>'<button data-a="'+a+'" class="'+cls+'">'+icon(k)+t+'</button>'
const names=['Serra','Fluxo','Neon','Órbita','Papel','Radar','Coral','Grid','Tinta','Pulso','Porto','Prisma','Campo','Comparar'],roles=['Windows','Mac','Em dupla']
let [v,r]=(location.hash.slice(1)||document.documentElement.dataset.start||'13-2').split('-').map(Number)
if(!names[v])v=0
if(!roles[r])r=0
let state='ready',trusted=false,ip='192.168.1.42',macIP=ip,role=0
const backgrounds=document.createElement('style')
backgrounds.textContent=wallpapers.map((src,i)=>'.theme'+i+'{--art:url('+src+')}').join('')
document.head.append(backgrounds)
function panel(i,m){
 const paused=state==='paused',live=state==='live',pair=state==='pair'
 const status=paused?'Pausado':live?'Em sessão':pair?'Pareando':'Online'
 const nav=button('home',m?'Computadores':'Este PC','home','current')+button(m?'add':'net',m?'Adicionar PC':'Trocar rede',m?'plus':'net')+button('access','Acessos','lock')
 const info=live?'MacBook Air · Tela e mouse':paused?'Conexões bloqueadas':m?'Windows 11 · '+macIP:'Windows 11 · '+ip
 const action=pair?button('pair',m?'Ver código':'Ver solicitação','lock','primary'):live?button('end',m?'Desconectar':'Encerrar sessão','pause','primary'):paused?button(m?'blocked':'resume',m?'Indisponível':'Reativar acesso','play','primary'):m?button('connect','Conectar','play','primary'):button('pause','Pausar acesso','pause','primary')
 const label=i===5?'LAN / 01':i===7?'P1 · '+(m?'CLIENTE':'HOST'):i===9?'Canal 01':m?'Computador na rede':'Este computador'
 const player='<div class="player"><div class="hud">'+icon('signal')+' 4 ms　·　1080p　·　60 fps '+button('end','Desconectar','pause')+'</div><div class="taskbar">⊞　　 ⌕　　 ▣　　 ◉　　　　 20:42</div></div>'
 const details='<div class="details"><div class="tag"><i class="'+(paused?'off':'')+'"></i>'+status+'</div><h1>Atlas PC</h1><p>'+info+'</p>'+action+'</div>'
 const stats='<div class="stats">'+[[live?'Latência':'Rede',live?'4 ms':'Ethernet','signal'],[m?'Decodificação':'Codificação',m?'H.264 · Mac':'H.264 · NVENC','screen'],['Permissão',trusted?'Tela e mouse':'Sem acesso','lock']].map(([a,b,k])=>'<div>'+icon(k)+'<div><small>'+a+'</small>'+b+'</div></div>').join('')+'</div>'
 const device='<div class="device">'+icon(m?'screen':'lock')+'<div><strong>'+(m?trusted?'MacBook Air autorizado':'Primeira conexão':trusted?'MacBook Air':'Aguardando conexão')+'</strong><small>'+(trusted?'Permissão salva para este Mac':m?'Confira o código no Windows':'Conecte pelo Mac na mesma rede')+'</small></div>'+button('access','Detalhes','arrow')+'</div>'
 return '<section data-role="'+m+'" data-v="'+i+'"><div class="app theme'+i+'"><div class="bar">'+(m?'<span class="lights">● <em>●</em> <u>●</u></span>':'')+'Stream · '+(m?'Cliente macOS':'Host Windows')+(m?'':'<span>─　 □　 ×</span>')+'</div><div class="body">'+(live&&m?player:'<aside><b>'+icon('logo')+'Stream</b>'+nav+'</aside><article><div class="intro"><h2>'+(i===2?m?'Seus computadores':'Central do host':label)+'</h2><small>'+icon('net')+' Rede local</small></div><div class="hero"><div class="art"></div>'+details+'</div>'+stats+device+'</article>')+'</div></div></section>'
}
function render(){
 const tabs=(list,id,n)=>list.map((t,j)=>button(id+j,t,'',n===j?'active':'')).join('')
 $('#versions').innerHTML=button('v13','Comparar','',''+(v===13?'active':''))+button('v'+(v===13?12:(v+12)%13),'‹')+'<select aria-label="Versão">'+names.map((name,i)=>'<option value="'+i+'" '+(i===v?'selected':'')+'>'+(i===13?'Todas as versões':String(i+1).padStart(2,'0')+' · '+name)+'</option>').join('')+'</select>'+button('v'+(v===13?3:(v+1)%13),'›')
 $('select').onchange=e=>{v=+e.target.value;render();window.scrollTo(0,0)}
 $('#platform').innerHTML=tabs(roles,'r',r)
 location.hash=v+'-'+r
 const arr=v===13?[3,4,5,6,7,8,9,10,11,12,0,1,2]:[v],sides=r===2?[0,1]:[r]
 $('main').className=v===13&&r!==2?'trio':arr.length*sides.length>1?'multi':''
 $('main').innerHTML=arr.map(i=>sides.map(m=>'<div class="frame">'+(v===13?button('v'+i,names[i]+' · '+roles[m]+' ↗'):'')+panel(i,m)+'</div>').join('')).join('')
 $('#hint').textContent=state==='pair'?'Confira o código e autorize no Windows':state==='live'?'Esc encerra a sessão':state==='paused'?'Reative o acesso no Windows':'Para testar, escolha Mac ou Em dupla e clique em Conectar'
}
function show(title,body,buttons=''){
 modal.innerHTML='<h2>'+title+'</h2>'+body+'<div class="actions">'+button('close','Fechar')+buttons+'</div>'
 if(!modal.open)modal.showModal()
}
function pairing(){
 show('Confirme os seis dígitos','<p>Atlas PC ↔ MacBook Air</p><code>384 217</code><p>Compare o código nas duas telas. A autorização permite ver a tela inteira e controlar o mouse.</p>',button('cancel','Recusar')+button('allow',role?'Ir ao Windows':'Autorizar tela e mouse','','blue'))
}
document.onclick=e=>{
 const a=e.target.closest('button')?.dataset.a
 if(!a)return
 const el=e.target.closest('section')
 if(el)role=+el.dataset.role
 modal.close()
 if(/^v\d+$/.test(a)){v=+a.slice(1);window.scrollTo(0,0)}
 if(/^r\d$/.test(a))r=+a[1]
 switch(a){
 case 'reset':trusted=false;ip=macIP='192.168.1.42';state='ready';break
 case 'pause':state='paused';break
 case 'resume':case 'cancel':case 'end':state='ready';break
 case 'blocked':show('Acesso pausado','<p>Reative o acesso no Windows para conectar.</p>');break
 case 'connect':
 if(macIP!==ip){show('PC não encontrado','<p>Use o endereço exibido no host Windows.</p>',button('add','Editar IP'));break}
 state=trusted?'live':'pair';if(!trusted)pairing();break
 case 'pair':pairing();break
 case 'allow':if(role){role=0;if(r===1)r=0;pairing()}else{trusted=true;state='live'}break
 case 'access':show('Gerenciar acessos',trusted?'<p>MacBook Air · Tela e mouse</p><p>O Mac pode se reconectar sem um novo código.</p>':'<p>Nenhum dispositivo autorizado.</p>',trusted?button('revoke','Revogar'):'');break
 case 'revoke':show('Revogar acesso?','<p>O Mac precisará de uma nova autorização.</p>',button('confirm','Confirmar','','blue'));break
 case 'confirm':trusted=false;if(state==='live')state='ready';break
 case 'net':show('Trocar rede','<p>Endereço local do Atlas PC</p>',button('lan','Ethernet · 192.168.1.42')+button('wifi','Wi-Fi · 192.168.0.18'));break
 case 'lan':case 'wifi':ip=macIP=a==='lan'?'192.168.1.42':'192.168.0.18';if(state!=='paused')state='ready';break
 case 'add':show('Adicionar PC','<p>IPv4 do computador Windows</p><input aria-label="IPv4" value="'+macIP+'">',button('save','Selecionar','','blue'));break
 case 'save':let value=$('input').value.trim();if(!/^\d{1,3}(\.\d{1,3}){3}$/.test(value)||value.split('.').some(x=>+x>255)){modal.showModal();$('input').setCustomValidity('Confira o IPv4');$('input').reportValidity();return}macIP=value;if(state!=='paused')state='ready';break
 case 'home':v=+el.dataset.v;r=role;break
 }
 render()
}
window.onkeydown=e=>{if(!modal.open&&e.key==='Escape'&&state==='live'){state='ready';render()}}
window.onhashchange=()=>{let [i,j]=(location.hash.slice(1)||document.documentElement.dataset.start||'13-2').split('-').map(Number);if(names[i]&&roles[j]){v=i;r=j;render()}}
render()
