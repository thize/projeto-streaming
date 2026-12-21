import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { strict as assert } from 'node:assert';
const root = fileURLToPath(new URL('../', import.meta.url));
const data = JSON.parse(readFileSync(root+'planejamento.json','utf8').replace(/^\uFEFF/,''));
const states = ['pendente','em andamento','bloqueada','concluída'];
const tasks = data.flatMap(m=>m.tasks.map(t=>({...t,phase:m.id})));
const byId = new Map(tasks.map(t=>[t.id,t]));
assert.equal(byId.size,tasks.length,'IDs de tarefa repetidos');
assert.equal(new Set(data.map(m=>m.id)).size,data.length,'Marcos repetidos');
const done=new Set(), path=new Set();
function check(id) {
  if(done.has(id))return;
  const t=byId.get(id);
  assert(t,'Dependência ausente '+id);
  assert(!path.has(id),'Ciclo em '+id);
  assert(/^[A-Z][0-9]{2}$/.test(id) && /^P[012]$/.test(t.priority) && states.includes(t.status),id);
  assert(t.area && t.title && t.accept && Array.isArray(t.deps),id);
  if(t.implemented!==undefined)assert(typeof t.implemented==='boolean','implemented inválido em '+id);
  if(t.status==='bloqueada')assert(t.reason?.trim(),'Falta reason em '+id);
  path.add(id);
  for(const d of t.deps)check(d);
  if(t.status==='concluída'){
    assert(t.evidence?.trim(),'Falta evidence em '+id);
    assert(t.deps.every(k=>byId.get(k).status==='concluída'),'Pré-requisito pendente de '+id);
  }
  path.delete(id);
  done.add(id);
}
for(const t of tasks)check(t.id);
const ready=t=>['pendente','em andamento'].includes(t.status)&&t.deps.every(id=>byId.get(id).status==='concluída');
const isDone=t=>t.status==='concluída';
const isImplemented=t=>isDone(t)||t.implemented===true||(t.implemented!==false&&Boolean(t.implementation&&!/^coleta disponível/i.test(t.implementation.trim())));
const isLocalChecked=t=>isDone(t)||Boolean(t.localCheck&&t.localCheck.trim());
const pct=(count,total)=>total?(100*count/total).toLocaleString('pt-BR',{maximumFractionDigits:1})+'%':'0%';
const summarize=list=>{
  const total=list.length,impl=list.filter(isImplemented).length,local=list.filter(isLocalChecked).length,real=list.filter(isDone).length;
  return {total,impl,local,real,implPct:pct(impl,total),localPct:pct(local,total),realPct:pct(real,total)};
};
const nonTvTasks=tasks.filter(t=>t.area!=='TV');
const nonTvSummary=summarize(nonTvTasks),allSummary=summarize(tasks);
const summaryRow=(label,s)=>`| ${label} | ${s.total} | ${s.impl} / ${s.total} (${s.implPct}) | ${s.local} / ${s.total} (${s.localPct}) | ${s.real} / ${s.total} (${s.realPct}) |`;
const md=['# 08 · Backlog executável','','[Índice](../README.md) · [Painel](../roadmap.html) · [Roadmap](07-roadmap.md)','',
'Gerado a partir de [planejamento.json](../planejamento.json). Para atualizar, edite o JSON e execute `node ferramentas/gerar.mjs`. O campo status aceita pendente, em andamento, bloqueada ou concluída. Use reason para impedimento e evidence para a evidência de entrega. A conclusão exige pré-requisitos concluídos.','',
'| Escopo | Tarefas | Implementação | Validação local | Homologação real |',
'| --- | ---: | ---: | ---: | ---: |',
summaryRow('Meta sem TV',nonTvSummary),
summaryRow('Roadmap completo (com TV)',allSummary),
'','**Podem avançar agora** — '+(tasks.filter(ready).map(t=>t.id).join(', ')||'nenhuma tarefa pendente liberada')+'.',''];
for(const m of data){
  md.push('## '+m.id+' · '+m.title,'',m.goal+' '+m.gate,'');
  for(const t of m.tasks){
    md.push('### '+t.id+' · '+t.title,'','- ['+(t.status==='concluída'?'x':' ')+'] '+t.priority+' · '+t.area+' · '+t.status,
      '- Dependências — '+(t.deps.join(', ')||'nenhuma'),'- Aceite — '+t.accept);
    if(t.implementation)md.push('- Implementação — '+t.implementation);
    if(t.localCheck)md.push('- Validação local — '+t.localCheck);
    if(t.fieldTest)md.push('- Validação externa — '+t.fieldTest);
    if(t.reason)md.push('- Impedimento — '+t.reason);
    if(t.evidence)md.push('- Evidência — '+t.evidence);
    md.push('');
  }
}
const page = readFileSync(root+'ferramentas/painel.html','utf8');
const html=page.replace('/*DATA*/[]',()=>JSON.stringify(data).replaceAll('<','\\u003c'));
assert(html!==page);
writeFileSync(root+'docs/08-backlog.md',md.join('\n'));
writeFileSync(root+'roadmap.html',html);
console.log(data.length+' marcos, '+tasks.length+' tarefas, '+allSummary.real+' concluídas. Sem TV ('+nonTvSummary.total+'): Implementação '+nonTvSummary.implPct+', Validação local '+nonTvSummary.localPct+', Homologação real '+nonTvSummary.realPct+'. Podem avançar — '+tasks.filter(ready).map(t=>t.id).join(', '));



