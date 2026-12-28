const ROOT=document.body.dataset.root;
function searchInit(){const box=document.getElementById('search');if(!box)return;
 const idx=window.SEARCH_INDEX||[];const out=document.getElementById('results');
 box.addEventListener('input',()=>{const q=box.value.trim().toLowerCase();out.innerHTML='';
  if(q.length<2)return;let n=0;
  for(const e of idx){if((e.title+' '+e.text).toLowerCase().includes(q)&&n<8){
   const a=document.createElement('a');a.href=ROOT+e.url;
   a.innerHTML=e.title+'<small>'+e.page+'</small>';out.appendChild(a);n++;}}});}
function copyInit(){document.querySelectorAll('.copy').forEach(b=>b.onclick=async()=>{
 const code=b.closest('.codeblock').querySelector('code').innerText
  .replace(/^\$ /gm,'');
 await navigator.clipboard.writeText(code);
 b.textContent='Copied';setTimeout(()=>b.textContent='Copy',1400);});}
function tabsInit(){document.querySelectorAll('.tabs').forEach(t=>{
 t.querySelectorAll('button').forEach(btn=>btn.onclick=()=>{
  t.querySelectorAll('button').forEach(x=>x.classList.remove('on'));btn.classList.add('on');
  const wrap=t.parentElement;wrap.querySelectorAll('.tabpane').forEach(p=>
   p.classList.toggle('on',p.id===btn.dataset.pane));});});}
document.addEventListener('DOMContentLoaded',()=>{searchInit();copyInit();tabsInit();
 document.addEventListener('keydown',e=>{if(e.key==='/'&&document.activeElement.tagName!=='INPUT'){
  const s=document.getElementById('search');if(s){e.preventDefault();s.focus();}}});});
