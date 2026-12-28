const ROOT=document.body.dataset.root;
function searchInit(){const box=document.getElementById('search');if(!box)return;
 const idx=window.SEARCH_INDEX||[];const out=document.getElementById('results');let items=[],active=-1;
 function render(){const q=box.value.trim().toLowerCase();out.innerHTML='';items=[];active=-1;
  if(q.length<2)return;
  const scored=idx.map(e=>{let score=0;const t=e.title.toLowerCase(),p=e.page.toLowerCase(),x=(e.text||'').toLowerCase();
   if(t===q)score+=100;else if(t.startsWith(q))score+=60;else if(t.includes(q))score+=40;
   if(p.includes(q))score+=10;if(x.includes(q))score+=5;
   q.split(/\s+/).forEach(w=>{if(t.includes(w))score+=8;if(x.includes(w))score+=2;});
   return {e,score};}).filter(r=>r.score>0).sort((a,b)=>b.score-a.score).slice(0,8);
  if(!scored.length){out.innerHTML='<div class="empty">No results for that search.</div>';return;}
  scored.forEach(({e})=>{const a=document.createElement('a');a.href=ROOT+e.url;a.setAttribute('role','option');
   a.addEventListener('click',()=>{out.innerHTML='';items=[];active=-1;box.blur();});
   a.innerHTML='';const strong=document.createElement('strong');strong.textContent=e.title;
   const small=document.createElement('small');small.textContent=e.page+' - '+(e.snippet||'');
   a.append(strong,small);out.appendChild(a);items.push(a);});}
 box.addEventListener('input',render);
 box.addEventListener('keydown',e=>{if(e.key==='Escape'){out.innerHTML='';box.blur();}
  if(e.key==='ArrowDown'||e.key==='ArrowUp'){e.preventDefault();if(!items.length)return;
   if(active<0)active=e.key==='ArrowDown'?0:items.length-1;
   else active=(active+(e.key==='ArrowDown'?1:-1)+items.length)%items.length;
   items.forEach((a,i)=>a.classList.toggle('active',i===active));
   items[active].scrollIntoView({block:'nearest'});}
  if(e.key==='Enter'&&active>=0){e.preventDefault();const href=items[active].href;
   out.innerHTML='';items=[];active=-1;box.blur();location.href=href;}});
 document.addEventListener('click',e=>{if(!out.contains(e.target)&&e.target!==box)out.innerHTML='';});}
function copyInit(){document.querySelectorAll('.copy').forEach(b=>b.onclick=async()=>{
 await navigator.clipboard.writeText(b.dataset.copy||'');
 const label=b.dataset.label||'Copy';b.textContent='Copied';
 setTimeout(()=>b.textContent=label,1400);});}
function tabsInit(){document.querySelectorAll('.tabs').forEach(t=>{
 t.querySelectorAll('button').forEach(btn=>btn.onclick=()=>{
  t.querySelectorAll('button').forEach(x=>x.classList.remove('on'));btn.classList.add('on');
  const wrap=t.parentElement;wrap.querySelectorAll('.tabpane').forEach(p=>
   p.classList.toggle('on',p.id===btn.dataset.pane));});});}
function tocInit(){const links=[...document.querySelectorAll('.toc a')];if(!links.length)return;
 const byId=new Map(links.map(a=>[a.getAttribute('href').slice(1),a]));
 const spy=new IntersectionObserver(es=>{es.forEach(e=>{if(e.isIntersecting){
  links.forEach(a=>a.classList.remove('active'));
  const a=byId.get(e.target.id);if(a)a.classList.add('active');}});},
  {rootMargin:'-80px 0px -70% 0px'});
 links.forEach(a=>{const el=document.getElementById(a.getAttribute('href').slice(1));
  if(el)spy.observe(el);});}
function opcodeInit(){const tables=[...document.querySelectorAll('table')];
 const table=tables.find(t=>t.rows.length>200&&t.rows[0].cells[1].textContent.trim()==='Mnemonic');
 if(!table)return;const wrap=table.closest('.tablewrap')||table;wrap.classList.add('opcode-wrap');
 const bar=document.createElement('div');bar.className='opcode-filter';
 const input=document.createElement('input');input.type='search';
 input.placeholder='Filter opcodes: mnemonic, 0x6e, format, IR kind';
 input.setAttribute('aria-label','Filter opcode table');
 const select=document.createElement('select');select.setAttribute('aria-label','Opcode category');
 ['all','standard','modern','fused','internal','unused'].forEach(c=>{
  const o=document.createElement('option');o.value=c;o.textContent=c;select.appendChild(o);});
 const count=document.createElement('span');count.className='opcode-count';
 bar.append(input,select,count);wrap.before(bar);
 const rows=[...table.tBodies[0].rows];
 function apply(){const q=input.value.trim().toLowerCase();const cat=select.value;let shown=0;
  rows.forEach(r=>{const ok=(cat==='all'||r.cells[2].textContent.trim()===cat)&&
   (!q||r.textContent.toLowerCase().includes(q));
   r.style.display=ok?'':'none';if(ok)shown++;});
  count.textContent=shown+' of '+rows.length+' values';}
 input.addEventListener('input',apply);select.addEventListener('change',apply);apply();}
document.addEventListener('DOMContentLoaded',()=>{searchInit();copyInit();tabsInit();tocInit();opcodeInit();
 document.addEventListener('keydown',e=>{if(e.key==='/'&&!/INPUT|TEXTAREA/.test(document.activeElement.tagName)){
  const s=document.getElementById('search');if(s){e.preventDefault();s.focus();}}});});
