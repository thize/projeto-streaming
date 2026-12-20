const $=s=>document.querySelector(s)
const names=['Compacto','Lista de dispositivos','Diagnóstico','Primeiro acesso','Barra de controle','Permissões','Sessão','Rede local','Painel lateral','Conexão direta','Comparar']
const roles=['Windows','Mac','Em dupla']
const button=(a,t,c='')=>`<button data-a="${a}" class="${c}">${t}</button>`
const modal=$('dialog')
const route=()=> (location.hash.slice(1)||document.documentElement.dataset.start||'0-2').split('-').map(Number)
let [v,r]=route()
let state,ip,target,trusted
function reset(){state='ready';ip=target='192.168.1.42';trusted=false}
reset()
const icons={
 pc:'M2 4H22V17H2ZM12 17V21M7 21H17',
 lock:'M5 10H19V21H5ZM8 10V7A4 4 0 0 1 16 7V10M12 15V17',
 net:'M2 9Q12 0 22 9M5 13Q12 6 19 13M8 17Q12 13 16 17M12 20V21',
 pulse:'M1 12H6L10 4L14 20L18 12H23'
}
const icon=k=>`<svg viewBox="0 0 24 24"><path d="${icons[k]}"/></svg>`
function panel(i,m){
 const live=state==='live',pair=state==='pair',paused=state==='paused',missing=m&&target!==ip
 const status=missing?'Não encontrado':paused?'Pausado':live?'Em sessão':pair?'Aguardando autorização':m?'Disponível':'Aceitando conexões'
 const net=ip.endsWith('.42')?'Ethernet':'Wi-Fi'
 const title=m?'Conectar ao Windows':'Acesso a este PC'
 const action=pair?(m?button('cancel','Cancelar'):button('cancel','Recusar')+button('allow','Autorizar tela e mouse','primary')):live?button('end',m?'Desconectar':'Encerrar sessão','danger'):m?button('connect','Conectar','primary'):paused?button('resume','Reativar acesso','primary'):button('pause','Pausar acesso')
 const help=missing?'Confira o IP exibido no Windows.':paused?'Reative o acesso no Windows para conectar.':live?m?'Tela e mouse ativos. Esc encerra a sessão.':'O MacBook Air pode ver a tela e controlar o mouse.':trusted?m?'Este Mac já tem permissão para conectar.':'O MacBook Air pode se reconectar.':m?'Na primeira conexão, confirme o código no Windows.':'Abra o Stream no Mac e selecione Atlas PC.'
 const rows=(entries)=>entries.map(([label,value])=>`<div class="row"><span>${label}</span><b>${value}</b></div>`).join('')
 const host=`<div class="host">${icon('pc')}<div><strong>${missing?'IP manual':'Atlas PC'}</strong><small>${m?'Windows 11':'Este PC · Windows 11'}</small></div><span class="status ${paused||missing?'off':''}">${status}</span></div>`
 const address=`<div class="address"><label>${m?'Endereço do PC':'IPv4 local'}<input aria-label="IPv4" value="${m?target:ip}" ${m?'':'readonly'}></label>${m?button('discover','Buscar na rede'):button('copy','Copiar IP')+button('net','Trocar rede','link')}</div>`
 const access=`<div class="access">${icon('lock')}<div><b>${trusted?'MacBook Air':pair?'MacBook Air solicita acesso':'Tela e mouse'}</b><small>${trusted?'Acesso autorizado':pair?'Compare os códigos':'Autorização necessária'}</small></div>${button('access',m?'Permissões':'Gerenciar','link')}</div>`
 const metrics=`<div class="metrics"><h3>${icon('pulse')}${live?'Transmissão':'Estado da conexão'}</h3>${rows([[m?'Destino':'Interface',m?target:net],['Vídeo',m?'H.264':'H.264 · NVENC'],[live?'Latência':'Sessões',live?'4 ms':'0 ativas'],...(live?[['Imagem','1080p · 60 fps']]:[])])}</div>`
 const network=`<div class="network"><h3>${icon('net')}Rede local</h3>${rows([['Descoberta','UDP 4344'],['Transmissão','UDP 4343'],['Interface',net]])}</div>`
 const steps=`<div class="steps"><h3>Primeira conexão</h3>${['Selecionar Atlas PC no Mac','Comparar os seis dígitos','Autorizar no Windows'].map((x,j)=>'<p><em>'+((trusted||pair&&j===0)?'✓':j+1)+'</em>'+x+'</p>').join('')}</div>`
 const prompt=pair?`<div class="code"><b>384 217</b><p>${m?'Aguarde a autorização no Windows.':'Autorize somente se o Mac mostrar o mesmo código.'}</p></div>`:`<p>${help}</p>`
 const controls=`<div class="controls">${prompt}<div>${action}</div></div>`
 const extra=[metrics,network,steps][i===7?1:i===3?2:0]
 const permissions=`<div class="rights"><h3>Escopo do acesso</h3>${rows([['Tela inteira','Incluída'],['Mouse','Incluído'],['Teclado e microfone','Excluídos']])}</div>`
 return `<section class="theme${i} ${m?'mac':'win'}" data-v="${i}" data-m="${m}"><div class="bar">${m?'<span>● ● ●</span>':''}Stream · ${m?'Cliente macOS':'Host Windows'}${m?'':'<span>─　 □　 ×</span>'}</div><article><h2>${live?'Sessão remota':pair?'Confirmar acesso':title}</h2>${host}${live||pair?'':address}${access}${live?metrics:[0,1,4,9].includes(i)?'':i===5?permissions:extra}${controls}</article></section>`
}
function render(){
 if(!names[v])v=0
 if(!roles[r])r=2
 location.hash=v+'-'+r
 $('#versions').innerHTML=button('v10','Comparar',v===10?'active':'')+button('v'+(v===10?9:(v+9)%10),'‹')+'<select aria-label="Versão">'+names.map((name,i)=>`<option value="${i}" ${i===v?'selected':''}>${i===10?'Todas as versões':(i+1)+' · '+name}</option>`).join('')+'</select>'+button('v'+(v===10?0:(v+1)%10),'›')
 $('select').onchange=e=>{v=+e.target.value;render();scrollTo(0,0)}
 $('#platform').innerHTML=roles.map((t,j)=>button('r'+j,t,r===j?'active':'')).join('')
 const list=v===10?Array.from({length:10},(_,i)=>i):[v]
 $('main').className=(r===2||v===10?'multi ':'')+state
 $('main').innerHTML=list.map(i=>(r===2?[0,1]:[r]).map(m=>`<div class="frame">${v===10?button('v'+i,(i+1)+' · '+names[i]+' ↗'):''}${panel(i,m)}</div>`).join('')).join('')
 $('#hint').textContent=state==='pair'?'Compare os códigos e autorize no Windows.':state==='live'?'Esc encerra a sessão.':'Em dupla, clique em Conectar no Mac para testar.'
}
function show(t,p,b=''){
 modal.innerHTML='<h2>'+t+'</h2><p>'+p+'</p><div>'+button('close','Fechar')+b+'</div>'
 modal.showModal()
}
document.onclick=async e=>{
 const a=e.target.closest('button')?.dataset.a
 if(!a)return
 const section=e.target.closest('section')
 modal.close()
 if(/^v\d+$/.test(a)){v=+a.slice(1);scrollTo(0,0)}
 if(/^r\d$/.test(a))r=+a[1]
 switch(a){
 case 'copy':
 try{await navigator.clipboard.writeText(ip);e.target.textContent='Copiado';setTimeout(()=>e.target.textContent='Copiar IP',1500)}
 catch{section.querySelector('input').select();e.target.textContent='Ctrl/Cmd + C'}
 return
 case 'reset':reset();break
 case 'pause':state='paused';break
 case 'resume':case 'cancel':case 'end':state='ready';break
 case 'connect':{
 if(state==='paused'){show('Acesso pausado','Reative o acesso no Windows.');return}
 const input=section.querySelector('input'),value=input.value.trim()
 if(!/^\d{1,3}(\.\d{1,3}){3}$/.test(value)||value.split('.').some(x=>+x>255)){input.setCustomValidity('Confira o IPv4');input.reportValidity();return}
 target=value
 if(target===ip){state=trusted?'live':'pair';if(r===1&&!trusted)r=2}
 break}
 case 'discover':target=ip;break
 case 'allow':trusted=true;state='live';break
 case 'access':show('Permissões',trusted?'MacBook Air · Tela inteira e mouse.':'Nenhum dispositivo autorizado.',trusted?button('revoke','Revogar','danger'):'');break
 case 'revoke':show('Revogar acesso?','O Mac precisará de uma nova autorização.',button('confirm','Confirmar','primary'));break
 case 'confirm':trusted=false;state='ready';break
 case 'net':show('Trocar rede','Escolha a interface do Atlas PC.',button('lan','Ethernet · 192.168.1.42')+button('wifi','Wi-Fi · 192.168.0.18'));break
 case 'lan':case 'wifi':ip=target=a==='lan'?'192.168.1.42':'192.168.0.18';break
 }
 render()
}
document.oninput=e=>{if(e.target.matches('input'))e.target.setCustomValidity('')}
document.onkeydown=e=>{
 if(modal.open)return
 if(e.key==='Escape'&&state==='live'){state='ready';render()}
 if(e.key==='Enter'&&e.target.matches('.mac input'))e.target.closest('section').querySelector('[data-a=connect]').click()
}
window.onhashchange=()=>{[v,r]=route();render()}
render()
