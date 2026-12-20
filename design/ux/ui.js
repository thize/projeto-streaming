const root=document.querySelector('#app'), modal=document.querySelector('dialog')
const client=['Computadores','Biblioteca','Sessão','Preferências'], host=['Este PC','Aplicativos','Acessos','Sistema']
const caps=['Teclado','Controle','Microfone','Webcam','Enviar texto','Receber texto']
const apps=['Desktop','Horizonte','Órbita'], colors=['#56dfc4','#ffab71','#bc95ff']
const settings={
 'Vídeo':{'Perfil':['Equilibrado','Competitivo','Fluido','Qualidade'],'Resolução':['1080p','1440p','2160p'],'Frequência':['60 Hz','120 Hz','144 Hz'],'Codec':['Automático','H.264','HEVC','AV1'],'Teto de bitrate':['30 Mbps','15 Mbps','60 Mbps','100 Mbps']},
 'Telas':{'Destino':['Principal','Monitor 2','Virtual temporário'],'Escala':['Ajustar','1:1','Preencher'],'Privacidade':['Tela local ativa','Apagar após validar o virtual']},
 'Entrada':{'Mouse':['Absoluto','Relativo'],'Atalhos':['Locais','Enviar ao PC'],'Controle':['Xbox','DualSense'],'Toque':['Touchpad','Direto','Botões na tela']},
 'Áudio e câmera':{'Saída':['Fones','Alto-falantes','Sem áudio'],'Som no PC':['Silenciar','Manter'],'Microfone':['Interno','USB'],'Webcam':['Frontal','USB'],'Qualidade':['720p · 30 fps','480p · 30 fps']},
 'Texto':{'Área de transferência':['Manual','Bloqueada']}
}
const prefs=Object.fromEntries(Object.values(settings).flatMap(o=>Object.entries(o).map(([k,v])=>[k,v[0]])))
let page=0, group='Vídeo', paired=false, pending=0, paused=false, live=false, target=0, enabled=new Set(), note='', problem='', virtual=true, hidden=new Set(), muted=false
const errors={
 'PC indisponível':['Confira se o launcher está aberto na mesma rede. Se a busca falhar, informe o IPv4.','Buscar novamente'],
 'Código expirado':['O pedido venceu. Compare a nova sequência nas duas telas.','Novo pedido'],
 'Captura bloqueada':['No Windows, permita a captura da tela pelo Stream e volte para testar.','Reverificar captura'],
 'Encoder ocupado':['Feche outra gravação ou use H.264 a 1080p e 60 Hz.','Usar H.264'],
 'Monitor indisponível':['A configuração anterior foi preservada. Use a tela física sem privacidade.','Usar principal'],
 'Rede interrompida':['Comandos liberados e sensores desligados. O jogo continua no PC.','Retomar sessão'],
 'Permissão negada':['A câmera continua desligada. Libere-a nos ajustes locais ou continue sem vídeo da câmera.','Continuar sem câmera']
}
const b=(label,action,cls='')=>`<button class="${cls}" data-act="${action}">${label}</button>`
const primary=(l,a)=>b(l,a,'primary'), actions=(...a)=>'<div class="actions">'+a.join('')+'</div>'
const row=(title,sub,ctl='')=>`<div class="row"><div><b>${title}</b><small>${sub}</small></div>${ctl}</div>`
const panel=(...s)=>'<section>'+s.join('')+'</section>'
const select=(k,values,value)=>`<select aria-label="${k}" data-key="${k}">${values.map(v=>`<option ${v===value?'selected':''}>${v}</option>`).join('')}</select>`
function art(i){
 const c=colors[i]
 return `<svg aria-hidden="true" viewBox="0 0 400 215"><defs><linearGradient id="sky${i}" x2="0" y2="1"><stop stop-color="#162137"/><stop offset="1" stop-color="${c}"/></linearGradient></defs><rect width="400" height="215" fill="url(#sky${i})"/><circle cx="${i===1?110:270}" cy="94" r="54" fill="${c}"/><path fill="#263c53" d="M0 154L90 96 124 126 200 62 316 153 370 110 400 130V215H0"/><path fill="#17253b" d="M0 90L154 177 274 126 310 150 400 87V215H0"/><path fill="#101a2b" d="M0 160L204 199 400 142V215H0"/><path d="M0 212Q190 160 215 180T400 160" stroke="${c}" stroke-width="3" fill="none"/></svg>`
}
const status=()=>paused?'Acesso pausado':pending?'Aguardando aprovação':live?'Em sessão':paired?'Autorizado':'Disponível'
const go=n=>{page=n;render();window.scrollTo(0,0)}
const ttl=()=>Math.max(0,Math.ceil((pending-Date.now())/1000))
let code=''
function library(){
 if(!paired||paused)return '<h1>Biblioteca</h1>'+panel(row(titlePC(),'Conecte-se para ver os aplicativos.',primary('Computadores','p0')))
 return '<em>'+titlePC()+' · '+status()+'</em><h1>Biblioteca</h1><p>Escolha o que abrir no PC.</p><div class="grid">'+apps.map((a,i)=>hidden.has(i)?'':b(art(i)+a+'<small>'+(live&&target===i?'Retomar':'Abrir')+'</small>','run'+i,'tile')).join('')+'</div>'+row(prefs.Perfil,prefs.Resolução+' · '+prefs.Frequência+' · '+prefs.Destino,b('Configurar','p3'))
}
function session(){
 if(!live)return '<h1>Sem sessão ativa</h1>'+primary('Escolher PC','p0')
 return '<div class="bar"><em>● '+titlePC()+' · '+(prefs.Destino)+'</em>'+b('Desconectar','stop','danger')+'</div><div class="stage">'+art(target)+'<strong>'+apps[target]+'</strong></div>'+
 actions(b(muted?'Ativar som':'Silenciar','mute'),b('Estatísticas','stats'),b('Ajustes','p3'),b('Trocar app','p1'))+
 ('<h2>Controles da sessão</h2><p>'+(rights().includes('Mouse')?'Mouse ativo':'Mouse bloqueado')+' · Esc desconecta e mantém o aplicativo aberto.</p>'+caps.map((k,i)=>row(k,['Atalhos '+prefs.Atalhos.toLowerCase(),prefs.Controle,prefs.Microfone+' → entrada virtual no PC',prefs.Webcam+' → câmera virtual no PC','Cliente → '+titlePC()+' · só texto',''+titlePC()+' → cliente · só texto'][i],!rights().includes(k)?'<small>Bloqueado pelo host</small>':enabled.has(k)?b('● Desligar','cap'+i,'active'):b(i>3?'Transferir':'Ativar','cap'+i))).join(''))
}
function config(){
 return '<h1>Preferências</h1><p>'+titlePC()+' · Alterações simuladas nesta janela.</p>'+actions(...Object.keys(settings).map((k,i)=>b(k,'tab'+i,k===group?'active':'')))+
 panel(...Object.entries(settings[group]).map(([k,v])=>row(k,'',select(k,v,prefs[k]))),
 '<p>'+({'Vídeo':'O perfil ajusta a prioridade entre resposta e qualidade.','Telas':'O virtual acompanha a resolução do cliente e é removido ao sair. A tela local só apaga depois do primeiro quadro válido.','Entrada':'Ao perder foco, solte teclas, botões e captura do cursor.','Áudio e câmera':'Escolher uma fonte não inicia o envio. Ative na sessão.','Texto':'Cada envio exige revisão. Sem sincronização em segundo plano.'})[group]+'</p>')+
 primary(live?'Voltar à sessão':paired?'Abrir biblioteca':'Computadores',live?'p2':paired?'p1':'p0')
}
function pc(){
 return '<em>'+titlePC()+' · '+current.os+'</em><h1>Este PC</h1>'+
 (!live&&!pending?row('Simular host','Escolha qual PC configurar.',select('Host',devices.filter(d=>!d.offline).map(d=>d.name),current.name)):'')+
 (pending?pairBox():'')+
 panel(row(status(),current.ip+' · Rede local',b(paused?'Reativar':'Pausar acesso','pause',paused?'primary':'danger')),
 live?row('MacBook · '+apps[target],['Tela',...(rights().includes('Mouse')?['Mouse']:[]),...enabled].join(' · '),b('Interromper','stop')):'',
 row('Entrada por senha',hasPassword(current)?'Habilitada':'Desativada',b('Configurar','p6')))+
 actions(b('Gerenciar acessos','p6'),primary('Ver cliente','p0'))
}
function system(){
 return '<h1>Sistema</h1>'+panel(row('Captura de tela','Windows · permitida'),row('Vídeo','H.264 · NVENC'),row('Som','Estéreo · 48 kHz'),row('Monitor virtual',virtual?'Disponível · temporário':'Desativado',b(virtual?'Desativar':'Habilitar','virtual')),row('Dispositivos virtuais','Microfone e câmera · disponíveis'))+primary('Testar transmissão','test')
}
function render(){
 const h=page>=4, list=h?host:client
 root.innerHTML=`<header><div class="logo"><i></i>Stream</div><div class="tabs">${b('Cliente',live?'p2':'p0',h?'plain':'active')}${b('Host','p4',h?'active':'plain')}</div>${b('Simular falha','lab')}</header><main><nav>${list.map((l,i)=>b(l,'p'+(i+(h?4:0)),page%4===i?'here':'')).join('')}</nav>
 ${live?'<div class="bar"><em>● Em sessão · '+apps[target]+' · '+(['Microfone','Webcam'].filter(k=>enabled.has(k)).join(' + ')||'Sensores desligados')+'</em>'+(page===2&&!problem?'':b('Encerrar sessão','stop'))+'</div>':''}
 <div role="status">${note?'<div class="notice">'+note+'</div>':''}</div>
 ${problem?panel('<h1>'+problem+'</h1><p>'+errors[problem][0]+'</p>',actions(primary(errors[problem][1],'fix'),b(live?'Desconectar':'Voltar','back'))):[home,library,session,config,pc,()=>'<h1>Aplicativos</h1><p>Escolha o que aparece na biblioteca.</p>'+apps.map((a,i)=>row(a,i?'Jogo':'Área de trabalho',i?b(hidden.has(i)?'Mostrar':'Ocultar','hide'+i):'Sempre visível')).join(''),access,system][page]()}
 <footer>${disk?"Protótipo · Registros salvos neste navegador":"Armazenamento indisponível · Registros só nesta janela"} · Nenhum dispositivo real conectado ${b('Reiniciar','reset','plain')}</footer></main>`
}
function ask(title,body,buttons){
 modal.innerHTML='<h2 id="titulo">'+title+'</h2><p>'+body+'</p>'+actions(buttons,b('Cancelar','close','plain'))
 modal.showModal()
}
function clearAccess(){enabled.clear();}
function stop(){guest=false;paired=registered();live=false;pending=0;clearAccess();muted=false}
function pair(){pending=Date.now()+60000;code=String(Math.floor(Math.random()*900000+100000)).replace(/(...)/,'$1 ');go(0)}
function fail(key){
 if(key==='Rede interrompida')clearAccess()
 if(key==='Permissão negada'){enabled.delete('Webcam')}
 if(key==='Código expirado')pending=0
 problem=key;render()
}
function run(i){
 if(!paired||paused)return go(0)
 if(prefs.Destino==='Virtual temporário'&&!virtual)return fail('Monitor indisponível')
 target=i;live=true;go(2)
}
function activate(k){
 if(caps.indexOf(k)>3)return ask(k,'Prévia fictícia · “Reunião às 15h”<br>Substituir o texto no destino?',primary('Confirmar transferência','transfer'))
 enabled.add(k);go(2)
}
function cap(k){
 if(enabled.delete(k))return render()
 if(caps.indexOf(k)>3&&prefs['Área de transferência']==='Bloqueada'){note='Envio e recebimento bloqueados em Preferências → Texto.';return render()}
 if(['Microfone','Webcam'].includes(k))return ask('Usar '+k+'?',prefs[k]+' → '+titlePC()+'. Aplicativos do PC poderão acessar esta fonte enquanto estiver ativa.',primary('Permitir no cliente','local'+caps.indexOf(k)))
 send(k)
}
function send(k){
 if(rights().includes(k))return activate(k)
}
document.onchange=e=>{
 if(e.target.dataset.right!==undefined){
 const key=['Mouse',...caps][Number(e.target.dataset.right)]
 const list=page===4?draft:current.rights
 if(e.target.checked)list.push(key)
 else{list.splice(list.indexOf(key),1);enabled.delete(key)}
 if(page===6)save()
 return
 }
 const k=e.target.dataset.key
 if(!k)return
 const value=e.target.value
 if(k==='Host'){choose(devices.find(d=>d.name===value));return render()}
 if(k==='Destino'&&value==='Virtual temporário'&&!virtual)return fail('Monitor indisponível')
 if(k==='Privacidade'&&prefs.Destino!=='Virtual temporário'){note='Selecione o monitor virtual primeiro.';return render()}
 prefs[k]=value
 if(k==='Destino'&&value!=='Virtual temporário')prefs.Privacidade='Tela local ativa'
 if(['Microfone','Webcam'].includes(k))enabled.delete(k)
 note='Preferência salva nesta simulação.';render()
 document.querySelector('[data-key="'+k+'"]').focus()
}
document.onclick=e=>{
 const a=e.target.closest('button')?.dataset.act
 if(!a)return
 const value=modal.querySelector('input')?.value.trim()
 modal.close()
 if(a==='close')return
 note=''
 const i=Number(a.slice(-1)), k=caps[i]
 if(/^p\d$/.test(a)){if(problem){problem='';note='Simulação de falha encerrada.'}return go(i)}
 if(a.startsWith('open')||a.startsWith('login'))return openPC(devices[Number(a.match(/\d+$/)[0])],a.startsWith('login'))
 if(a.startsWith('run'))return run(i)
 if(a.startsWith('tab')){group=Object.keys(settings)[i];return render()}
 if(a.startsWith('hide')){if(!hidden.delete(i))hidden.add(i);current.hidden=[...hidden];save();return render()}
 if(a.startsWith('cap'))return cap(k)
 if(a.startsWith('local'))return send(k)
 if(a.startsWith('err'))return fail(Object.keys(errors)[i])
 switch(a){
 case 'reset':return ask('Limpar registros locais?','Remove os computadores adicionados e restaura a demonstração.',b('Limpar','wipe','danger'))
 case 'wipe':if(disk)localStorage.removeItem(storageKey);return location.reload()
 case 'setPass':return ask('Senha permanente','Use uma senha fictícia de pelo menos 8 caracteres.<input type="password" aria-label="Nova senha" autocomplete="new-password">',primary('Salvar','savePass'))
 case 'verify':case 'savePass':return passwordAction(a,value)
 case 'delPass':delete current.password;save();break
 case 'togglePass':current.rotate=!current.rotate;save();rotate();break
 case 'renew':rotate();break
 case 'manual':return ask('Adicionar computador','O host receberá um pedido para registrar este aparelho. Digite o IPv4 sem porta.<input type="text" aria-label="IPv4" placeholder="192.168.1.42">',primary('Adicionar','add'))
 case 'add':
 if(!/^(\d{1,3}\.){3}\d{1,3}$/.test(value)||value.split('.').some(x=>+x>255))return ask('IPv4 inválido','Use quatro números de 0 a 255.',primary('Corrigir','manual'))
 {
 const address=value.split('.').map(Number).join('.')
 let d=devices.find(x=>x.ip===address)
 if(!d){
 if(live||pending){note='Finalize o pedido ou sessão antes de adicionar.';break}
 d={name:'PC '+address.split('.').slice(-2).join('-'),ip:address,os:'Windows 11'}
 devices.push(d);save()
 }
 return openPC(d)
 }
 case 'scan':note='Busca concluída · '+devices.filter(d=>!d.offline).length+' online.';break
 case 'approve':if(!ttl())return fail('Código expirado')
 pending=0;paired=true;current.rights=[...draft];save();note=titlePC()+' registrou o MacBook.';return go(1)
 case 'deny':case 'cancel':pending=0;note=a==='deny'?'O host recusou o acesso.':'Pedido cancelado.';return go(0)
 case 'transfer':note='Texto transferido na simulação.';break
 case 'pause':if(!paused&&(live||pending))return ask('Pausar acesso?','A sessão e os pedidos serão interrompidos.',primary('Confirmar','confirmPause'))
 case 'confirmPause':paused=!paused;stop();current.paused=paused;save();problem='';break
 case 'stop':stop();problem='';note='Sessão encerrada. Tela restaurada e aplicativos preservados.';return go(page>=4?4:0)
 case 'revoke':return ask('Revogar MacBook?','O acesso salvo será removido e a sessão será encerrada.',b('Revogar acesso','forget','danger'))
 case 'forget':stop();paired=false;delete current.rights;save();note='MacBook removido.';break
 case 'virtual':if(live&&prefs.Destino==='Virtual temporário'){note='Troque para a tela principal antes de desativar.';break}
 virtual=!virtual;current.virtual=virtual;save();break
 case 'test':note='Teste sintético concluído · 1080p60 · som estéreo.';break
 case 'mute':muted=!muted;break
 case 'stats':return ask('Métricas simuladas',prefs.Resolução+' · '+prefs.Frequência+'<br>Rede 4 ms · Decodificação 3 ms · Perda 0,1%',primary('Fechar','close'))
 case 'lab':return ask('Simular falha','Escolha um cenário de teste.',Object.keys(errors).map((l,j)=>b(l,'err'+j)).join(''))
 case 'back':if(live)stop();pending=0;problem='';return go(0)
 case 'fix':{
 const old=problem;problem='';if(pending)return go(0)
 if(old==='Código expirado'&&!live&&!paused&&!paired)return openPC(current)
 if(old==='Encoder ocupado')Object.assign(prefs,{Codec:'H.264',Resolução:'1080p',Frequência:'60 Hz'})
 if(old==='Monitor indisponível')Object.assign(prefs,{Destino:'Principal',Privacidade:'Tela local ativa'})
 note='Recuperação simulada concluída.'
 return go(live?2:paired&&!paused?1:0)}
 }
 render()
}
document.onkeydown=e=>{if(e.key==="Enter"&&e.target.matches("dialog input")){modal.querySelector("button").click();return}if(e.key==='Escape'&&!modal.open&&live&&page===2){stop();problem='';go(0)}}
setInterval(()=>{
 if(pending&&!ttl()){modal.close();fail('Código expirado')}
 const el=document.querySelector('#timer');if(el)el.textContent=ttl()
 if(current.rotate&&deadline&&deadline<=Date.now()){rotate();if(page===6)render()}
},500)
choose(current)
render()
