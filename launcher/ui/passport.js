'use strict';
// Funk Passport (export and import a hardware and benchmark card) and Funk
// Lens (two screenshots, one draggable divider). Both live in Diagnostics.

// ------------------------------------------------------------------ Passport
const num=(v,d=1)=>{const n=parseFloat(v);return Number.isFinite(n)?n.toFixed(d):'—'};
function passportPanel(){
 const off=!S.snap.root||S.busy;
 return `<div class="panel"><div class="group"><div><h2>Funk Passport</h2><p class="sub">A flat poster and a <code>.funk-passport.json</code> with your hardware, settings and benchmark numbers from the bench kit. Import one to see how it differs from your <code>options.ini</code> and <code>settings.ini</code>, then apply it with a backup.</p></div>
 <div class="tools">${btn('ppexport','Export Funk Passport','download','primary',false,'',off)}${btn('ppimport','Import Funk Passport','upload','',false,'',off||S.snap.running)}</div></div></div>`
}
// The poster as a PNG, drawn from its own SVG at twice its size.
async function svgToPng(svg){
 const img=new Image();
 img.src='data:image/svg+xml;charset=utf-8,'+encodeURIComponent(svg);
 await img.decode();
 const c=document.createElement('canvas');c.width=2400;c.height=1600;
 c.getContext('2d').drawImage(img,0,0,2400,1600);
 const blob=await new Promise(r=>c.toBlob(r,'image/png'));
 return Array.from(new Uint8Array(await blob.arrayBuffer()))
}
async function passportExport(){
 S.busy=true;render();
 const r=await call('passport_export');
 S.busy=false;render();
 if(!r.ok||!r.value)return;
 const x=r.value;let png='';
 try{
  const p=await call('passport_save_png',{bytes:await svgToPng(x.svg_text)});
  png=p.ok?p.value:''
 }catch(e){toast('PNG could not be drawn: '+e)}
 const none=!x.card.perf.length;
 modal('Funk Passport saved',`<img class="poster" alt="Funk Passport preview" src="data:image/svg+xml;charset=utf-8,${encodeURIComponent(x.svg_text)}">
 ${none?'<p class="sub">No benchmark results were found, so the numbers show a dash. Run the activity bench kit and export again.</p>':''}
 <div class="stack"><code>${esc(x.json)}</code><code>${esc(x.svg)}</code>${png?`<code>${esc(png)}</code>`:''}</div>`);
 dlg.classList.add('wide')
}
function diffRow(r){
 const mark=r.state==='skipped'?`<span class="muted" title="${esc(r.why)}">Skipped</span>`:r.state==='same'?'<span class="muted">Same</span>':r.risk?'<span class="warn" title="Needs more video memory than this PC has">⚠ Memory</span>':'<span class="ok">Changes</span>';
 return `<tr class="${r.state}"><td>${esc(r.name)}</td><td>${esc(pretty(r.theirs))}</td><td>${esc(pretty(r.yours))}</td><td>${mark}</td></tr>`
}
function passportDiff(d){
 const ch=d.rows.filter(r=>r.state==='differs'),risky=ch.some(r=>r.risk);
 const perf=d.perf.map(p=>`<div class="spread"><span>${esc(pretty(p.profile))}</span><span>${num(p.avg_fps)} FPS · 1% ${num(p.low1_fps)} · p99 ${num(p.p99_ms)} ms</span></div>`).join('');
 const gb=m=>m?Math.ceil(m/1024)+' GB':'unknown';
 modal('Import Funk Passport',`<div class="diffhead"><div><small>Card</small><b>${esc(d.gpu_theirs||'Unknown GPU')}</b><span class="sub">${gb(d.vram_theirs)} · ${esc(pretty(d.console))} · ${esc(pretty(d.preset))}</span></div><div><small>This PC</small><b>${esc(d.gpu_yours||'Unknown GPU')}</b><span class="sub">${gb(d.vram_yours)}</span></div></div>
 ${d.warnings.map(w=>`<div class="notice">${esc(w)}</div>`).join('')}
 ${perf?`<div class="stack">${perf}</div>`:''}
 <div class="table diff"><table><thead><tr><th>Setting</th><th>Card</th><th>Yours</th><th></th></tr></thead><tbody>${d.rows.map(diffRow).join('')||'<tr><td colspan="4" class="muted">This card has no settings this launcher knows.</td></tr>'}</tbody></table></div>
 ${risky?'<label class="check-row"><input type="checkbox" id="skiprisky" checked> Leave out the memory-heavy settings marked ⚠</label>':''}
 <p class="sub">${ch.length} of ${d.rows.length} settings would change. Both INI files are backed up first, and Undo in Settings puts them back.</p>`,
 btn('ppdo','Apply '+ch.length+' settings','','primary',false,'',!ch.length),'Cancel');
 dlg.classList.add('wide');S.pp=true
}
async function passportImport(){
 const r=await call('passport_import');
 if(r.ok&&r.value)passportDiff(r.value)
}
async function passportApply(){
 const skip=!!$('#skiprisky')?.checked;
 S.pp=false;
 const r=await call('passport_apply',{skip_risky:skip});
 if(dlg.open)dlg.close();
 await refresh();
 if(r.ok)toast(`Applied ${r.value} settings · Backup kept · Undo is in Settings`)
}
dlg.addEventListener('close',()=>{dlg.classList.remove('wide');if(S.pp){S.pp=false;call('passport_cancel')}});

// ---------------------------------------------------------------------- Lens
// 100% fits the picture to the view; 200% and 400% magnify it with hard pixels.
const L=S.lens={a:null,b:null,z:1,px:0,py:0,split:.5,diff:false,runA:'',runB:'',stat:'',canvas:null};
const runLabel=r=>`${r.run} · ${r.scene}`;
function runOf(i){return i===''?null:(S.diag?.bench?.runs||[])[Number(i)]}
function badge(side,r){
 return r?`<span class="badge">${side} ${num(r.avg_fps)} FPS · 1% Low ${num(r.low1_fps)}</span>`:''
}
function delta(a,b){
 if(!a||!b)return '';
 const f=(x,y)=>{const d=parseFloat(y)-parseFloat(x);return Number.isFinite(d)?(d>0?'+':'')+d.toFixed(1):'—'};
 return `<span class="badge hot">Δ ${f(a.avg_fps,b.avg_fps)} FPS · 1% Low ${f(a.low1_fps,b.low1_fps)}</span>`
}
function lensStyle(){return `transform:translate(${L.px}px,${L.py}px) scale(${L.z})`}
function lensView(){
 const runs=S.diag?.bench?.runs||[],ra=runOf(L.runA),rb=runOf(L.runB);
 const opts=sel=>`<option value="">No run</option>`+runs.map((r,i)=>`<option value="${i}" ${String(i)===sel?'selected':''}>${esc(runLabel(r))}</option>`).join('');
 const px=L.z>=2?'pixelated':'auto';
 const side=(k,l)=>L[k]?`<img src="${L[k].url}" alt="${esc(L[k].name)}" style="image-rendering:${px}" draggable="false">`:`<div class="empty">${l}</div>`;
 setTimeout(lensDiffDraw,0);
 return `<div class="panel"><div class="group"><div><h2>Funk Lens</h2><p class="sub">Compare two screenshots: Before and After, build against build, or preset against preset. Drag the divider, drag the picture to pan.</p></div>
 <div class="tools">${btn('lenspick:a','Left picture','upload')}${btn('lenspick:b','Right picture','upload')}${btn('lensswap','Swap','updates','link',false,'',!L.a||!L.b)}</div></div>
 <div class="lensbar"><div class="seg" role="group" aria-label="Zoom">${[1,2,4].map(z=>btn('lenszoom:'+z,z*100+'%','',L.z===z?'on':'',false,'',!L.a&&!L.b)).join('')}</div>
 <button data-do="lensdiff" class="${L.diff?'on':''}" ${L.a&&L.b?'':'disabled'} aria-pressed="${L.diff}">Highlight changed pixels</button><span class="sub" id="lensstat">${esc(L.stat)}</span></div>
 <div class="lens ${L.a&&L.b?'':'idle'}" id="lensStage" tabindex="0" aria-label="Screenshot comparison">
  <div class="lyr"><div class="inner" id="lensInnerB" style="${lensStyle()}">${side('b','Choose the right picture')}</div></div>
  <div class="lyr" id="lensClip" style="clip-path:inset(0 ${(1-L.split)*100}% 0 0)"><div class="inner" id="lensInnerA" style="${lensStyle()}">${side('a','Choose the left picture')}</div></div>
  <div class="lyr nopt"><div class="inner" id="lensInnerD" style="${lensStyle()}"><canvas id="lensDiff" hidden></canvas></div></div>
  ${L.a&&L.b?`<div class="split" id="lensSplit" style="left:${L.split*100}%" role="slider" aria-label="Divider" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${Math.round(L.split*100)}" tabindex="0"><i></i></div>`:''}
 </div>
 <div class="lensnames"><span class="mono">${esc(L.a?.name||'—')}</span><span class="mono">${esc(L.b?.name||'—')}</span></div>
 <div class="lensruns"><label>Link left to run<select data-key="lensrunA" aria-label="Left run">${opts(L.runA)}</select></label><label>Link right to run<select data-key="lensrunB" aria-label="Right run">${opts(L.runB)}</select></label></div>
 <div class="badges">${badge('Left',ra)}${badge('Right',rb)}${delta(ra,rb)}</div></div>`
}
function lensChange(key,value){
 if(key==='lensrunA')L.runA=value;else L.runB=value;
 render()
}
function lensClamp(){
 const s=$('#lensStage');if(!s)return;
 L.px=Math.min(0,Math.max(s.clientWidth*(1-L.z),L.px));
 L.py=Math.min(0,Math.max(s.clientHeight*(1-L.z),L.py))
}
function lensApply(){
 lensClamp();
 for(const id of ['A','B','D'])$('#lensInner'+id)&&($('#lensInner'+id).style.transform=`translate(${L.px}px,${L.py}px) scale(${L.z})`);
 const smooth=L.z>=2?'pixelated':'auto';
 document.querySelectorAll('#lensStage img,#lensDiff').forEach(e=>e.style.imageRendering=smooth)
}
function lensSplitTo(f){
 L.split=Math.min(1,Math.max(0,f));
 const c=$('#lensClip'),h=$('#lensSplit');
 if(c)c.style.clipPath=`inset(0 ${(1-L.split)*100}% 0 0)`;
 if(h){h.style.left=L.split*100+'%';h.setAttribute('aria-valuenow',Math.round(L.split*100))}
}
function lensZoom(z){
 const s=$('#lensStage');
 if(s){const cx=s.clientWidth/2,cy=s.clientHeight/2,k=z/L.z;L.px=cx-(cx-L.px)*k;L.py=cy-(cy-L.py)*k}
 L.z=z;lensApply();
 document.querySelectorAll('[data-do^="lenszoom:"]').forEach(b=>b.classList.toggle('on',b.dataset.do==='lenszoom:'+z))
}
// Pixels that differ by more than a few levels on any channel, drawn flat teal.
async function lensDiffDraw(){
 const cv=$('#lensDiff');if(!cv)return;
 if(!L.diff||!L.a||!L.b){cv.hidden=true;return}
 if(!L.canvas){
  const load=u=>new Promise((ok,no)=>{const i=new Image();i.onload=()=>ok(i);i.onerror=no;i.src=u});
  const [A,B]=await Promise.all([load(L.a.url),load(L.b.url)]).catch(()=>[]);
  if(!A||!B){L.stat='A picture could not be decoded.';$('#lensstat')&&($('#lensstat').textContent=L.stat);return}
  const k=Math.min(1,3840/A.naturalWidth),w=Math.round(A.naturalWidth*k),h=Math.round(A.naturalHeight*k);
  const mk=img=>{const c=document.createElement('canvas');c.width=w;c.height=h;const x=c.getContext('2d',{willReadFrequently:true});x.drawImage(img,0,0,w,h);return x.getImageData(0,0,w,h)};
  const da=mk(A),db=mk(B),out=new ImageData(w,h);let n=0;
  for(let i=0;i<da.data.length;i+=4){
   const d=Math.max(Math.abs(da.data[i]-db.data[i]),Math.abs(da.data[i+1]-db.data[i+1]),Math.abs(da.data[i+2]-db.data[i+2]));
   if(d>12){out.data[i]=20;out.data[i+1]=194;out.data[i+2]=163;out.data[i+3]=255;n++}
  }
  const o=document.createElement('canvas');o.width=w;o.height=h;o.getContext('2d').putImageData(out,0,0);
  L.canvas=o;
  L.stat=`${(n*100/(w*h)).toFixed(2)}% of pixels changed`+(A.naturalWidth!==B.naturalWidth||A.naturalHeight!==B.naturalHeight?' · sizes differ, right picture was scaled':'')
 }
 cv.width=L.canvas.width;cv.height=L.canvas.height;
 cv.getContext('2d').drawImage(L.canvas,0,0);
 cv.hidden=false;
 const st=$('#lensstat');if(st)st.textContent=L.stat
}
async function lensPick(side){
 const r=await call('lens_pick');
 if(r.ok&&r.value){L[side]=r.value;L.canvas=null;L.stat='';L.px=L.py=0;render()}
}

// One handler for every action this file owns; false when the action is not ours.
async function passportAction(act,arg){
 switch(act){
 case 'ppexport':await passportExport();break;
 case 'ppimport':await passportImport();break;
 case 'ppdo':await passportApply();break;
 case 'btab':S.btab=arg;render();break;
 case 'lenspick':await lensPick(arg);break;
 case 'lensswap':[L.a,L.b]=[L.b,L.a];[L.runA,L.runB]=[L.runB,L.runA];L.canvas=null;render();break;
 case 'lenszoom':lensZoom(Number(arg));break;
 case 'lensdiff':L.diff=!L.diff;L.stat=L.diff?L.stat:'';render();break;
 case 'prepare':{if(dlg.open)dlg.close();const r=await call('prepare_shaders');if(r.ok){toast('Preparing shaders in the background. You can track progress right here.');refresh()}break}
 case 'stopprepare':{const r=await call('cancel_prepare_shaders');if(r.ok){toast('Stopping Prepare Shaders…');refresh()}break}
 case 'translate':{const r=await call('translate_shaders');if(r.ok)toast('Shader translation (CPU only) started in its own window.');break}
 case 'link':call('open_link',{which:arg});break;
 case 'pickfile':{const r=await call('choose_setting_file',{key:arg});if(r.ok&&r.value)refresh();break}
 case 'resettab':modal('Reset this tab?',`<p>Return every setting on ${esc(groups[S.tab])} to its default. Folders for saves and cache stay. Both files are backed up, and Undo restores them.</p>`,btn('resettabdo','Reset tab','','primary'),'Cancel');break;
 case 'resettabdo':dlg.close();change('reset_tab',{tab:S.tab},'Tab reset');break;
 case 'reload':await refresh();toast('Reloaded options.ini and settings.ini');break;
 default:return false
 }
 return true
}

// Divider and pan: pointer events on the stage, drawn without re-rendering.
let drag=null;
document.addEventListener('pointerdown',e=>{
 const stage=e.target.closest?.('#lensStage');if(!stage||!L.a)return;
 const onSplit=!!e.target.closest('#lensSplit');
 drag={split:onSplit,x:e.clientX,y:e.clientY,px:L.px,py:L.py};
 stage.setPointerCapture?.(e.pointerId);e.preventDefault()
});
document.addEventListener('pointermove',e=>{
 if(!drag)return;
 const s=$('#lensStage');if(!s)return;
 if(drag.split){lensSplitTo((e.clientX-s.getBoundingClientRect().left)/s.clientWidth)}
 else if(L.z>1){L.px=drag.px+e.clientX-drag.x;L.py=drag.py+e.clientY-drag.y;lensApply()}
});
const endDrag=()=>{drag=null};
document.addEventListener('pointerup',endDrag);document.addEventListener('pointercancel',endDrag);
document.addEventListener('keydown',e=>{
 if(e.target.id!=='lensSplit')return;
 if(e.key==='ArrowLeft'||e.key==='ArrowRight'){e.preventDefault();lensSplitTo(L.split+(e.key==='ArrowLeft'?-.02:.02))}
});
