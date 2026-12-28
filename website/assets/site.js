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
   a.innerHTML='';const strong=document.createElement('strong');strong.textContent=e.title;
   const small=document.createElement('small');small.textContent=e.page+' - '+(e.snippet||'');
   a.append(strong,small);out.appendChild(a);items.push(a);});}
 box.addEventListener('input',render);
 box.addEventListener('keydown',e=>{if(e.key==='Escape'){out.innerHTML='';box.blur();}
  if(e.key==='ArrowDown'||e.key==='ArrowUp'){e.preventDefault();if(!items.length)return;
   active=(active+(e.key==='ArrowDown'?1:-1)+items.length)%items.length;
   items.forEach((a,i)=>a.classList.toggle('active',i===active));}
  if(e.key==='Enter'&&active>=0){e.preventDefault();location.href=items[active].href;}});
 document.addEventListener('click',e=>{if(!out.contains(e.target)&&e.target!==box)out.innerHTML='';});}
function copyInit(){document.querySelectorAll('.copy').forEach(b=>b.onclick=async()=>{
 await navigator.clipboard.writeText(b.dataset.copy||'');
 b.textContent='Copied';setTimeout(()=>b.textContent='Copy',1400);});}
function tabsInit(){document.querySelectorAll('.tabs').forEach(t=>{
 t.querySelectorAll('button').forEach(btn=>btn.onclick=()=>{
  t.querySelectorAll('button').forEach(x=>x.classList.remove('on'));btn.classList.add('on');
  const wrap=t.parentElement;wrap.querySelectorAll('.tabpane').forEach(p=>
   p.classList.toggle('on',p.id===btn.dataset.pane));});});}
document.addEventListener('DOMContentLoaded',()=>{searchInit();copyInit();tabsInit();
 document.addEventListener('keydown',e=>{if(e.key==='/'&&!/INPUT|TEXTAREA/.test(document.activeElement.tagName)){
  const s=document.getElementById('search');if(s){e.preventDefault();s.focus();}}});});
