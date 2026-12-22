'use strict';
// Markup for each view, from the state the Rust commands returned.
const S={controls:null,mods:null,pc:null,rt:null,rel:null,q:'',snap:null,check:null,saves:null,diag:null,builds:null,releases:null,page:'home',tab:0,busy:false};
const screens=['home','settings','controls','mods','saves','benchmarks','updates'];
const labels=['Play','Settings','Controls','Mods','Saves','Diagnostics','Updates & Cache'];
const groups=['Display & HDR','Performance & Scaling','Graphics & RT','Audio & Input','Advanced'];
const fmt={dlss:'DLSS',fsr:'FSR',dittosr:'DittoSR',ditto:'DittoSR',xess:'XeSS',ngx:'NGX',streamline:'Streamline',mvfg:'MVFG','2x':'2×','3x':'3×','4x':'4×','5x':'5×','6x':'6×',k:'K',l:'L',j:'J',e:'E',default:'Default',custom:'Custom size…','series-x':'Series X','series-s':'Series S'};
const esc=v=>String(v??'').replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;');
const pretty=v=>fmt[v]||(/^\d+x\d+$/.test(v)?v.replace('x',' × '):v?v[0].toUpperCase()+v.slice(1):'');
const date=ms=>ms?new Date(ms).toLocaleString('en-GB',{day:'2-digit',month:'short',year:'numeric',hour:'2-digit',minute:'2-digit',hour12:false}).replace(',',' ·'):'—';
const size=b=>b>=1073741824?(b/1073741824).toFixed(2)+' GB':b>=1048576?(b/1048576).toFixed(1)+' MB':Math.ceil(b/1024)+' KB';
function icon(n,cls=''){return `<svg class="i ${cls}" aria-hidden="true" viewBox="0 0 24 24" fill="${n==='play'?'currentColor':'none'}" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="${icons[n]}"/></svg>`}
function btn(act,label,i='',style='',only=false,title='',off=false){return `<button data-do="${esc(act)}" class="${style}" ${title||only?'title="'+esc(title||label)+'"':''} ${only?'aria-label="'+esc(label)+'"':''} ${off?'disabled':''}>${i?icon(i):''}${only?'':esc(label)}</button>`}
const link=(v,label,i='right')=>`<button class="link" data-do="go:${v}">${label}${icon(i)}</button>`;
function select(key,label,values,current,map=pretty,cls='',disabled=false){
 return `<span class="select ${cls}">${cls==='preset'?icon('layers'):''}<select aria-label="${esc(label)}" data-key="${esc(key)}" ${disabled?'disabled':''}>${values.map(v=>`<option value="${esc(v)}" ${v===current?'selected':''}>${esc(map(v))}</option>`).join('')}</select>${icon('down')}</span>`
}
function row(name,sub,action,i='',extra=''){return `<div class="entry">${i?icon(i):''}<div class="grow"><b>${name}</b><div class="sub">${sub}</div></div>${extra}${action}</div>`}
const fieldOf=key=>S.snap.settings.fields.find(f=>f.key===key);

function lockReason(key){
 const s=S.snap.settings,v=s.values;
 if(!S.snap.root)return'Choose the install folder first.';
 if(S.snap.running)return'Close the game to change this.';
 if(s.unsupported.includes(key))return'This build does not have this option.';
 if(s.engine_unknown.includes(key))return'This build\'s larp.exe does not know this setting.';
 if(['frame_generation','upscaler_mode','frame_generator'].includes(key)&&v.upscaler==='off')return'Requires an upscaler.';
 if(['dlss_preset','ray_reconstruction','rr_raw'].includes(key)&&['off','fsr','dittosr'].includes(v.upscaler))return'Needs DLSS upscaling.';
 if(['hdr_paper_white','renodx_hdr','hdr_peak_brightness','hdr_black_level','hdr_brightness'].includes(key)&&v.hdr==='off')return'Turn HDR on first.';
 if(key==='bg_prewarm_threads'&&v.bg_prewarm==='off')return'Turn background prewarm on first.';
 if(key==='vsync'&&v.fg_backend==='streamline'&&S.check?.dlls.some(d=>d.path.startsWith('streamline')&&d.present))return'Streamline ignores V-Sync. Choose NGX under Performance & Scaling.';
 return''
}
function control(key){
 const f=fieldOf(key),v=S.snap.settings.values[key]??f.default;
 let opts=[...f.values];
 if(key==='frame_generation'&&['fsr','ditto'].includes(S.snap.settings.values.frame_generator))opts=['default','off','2x'];
 if(key==='frame_generation'&&S.snap.settings.values.frame_generator==='xess')opts=['default','off','2x','3x','4x'];
 if(!opts.includes(v))opts.push(v);
 if(key==='resolution')opts.push('custom');
 const map=x=>key==='frame_rate'&&x!=='default'?x+' FPS':x==='default'&&f.file==='settings'?'Default (F10)':pretty(x);
 return select(key,f.name,opts,v,map,'',!!lockReason(key))
}
function toggle(key){
 const f=fieldOf(key),v=(S.snap.settings.values[key]??f.default)==='on';
 return `<label class="switch"><input type="checkbox" role="switch" data-key="${esc(key)}" aria-label="${esc(f.name)}" ${v?'checked':''} ${lockReason(key)?'disabled':''}></label>`
}
const gpuShort=name=>String(name||'').replace('NVIDIA GeForce ','').replace('AMD Radeon ','Radeon ');
const isRtx50=()=>/RTX\s*50\d\d/i.test(S.check?.gpu?.name||'');
function neuralNote(){
 const s=S.snap.settings,gpu=S.check?.gpu?.name;
 if(!S.check)return{ok:false,text:'Checking GPU and nvngx_dlssnr.dll…'};
 const rtx=isRtx50(),dll=s.dlssnr;
 const gpuPart=rtx?`RTX 50-series detected${gpu?' ('+gpuShort(gpu)+')':''}`:`RTX 50-series GPU required${gpu?' — detected '+gpuShort(gpu):''}`;
 const dllPart=dll?'nvngx_dlssnr.dll present in bin\\dlss':'nvngx_dlssnr.dll missing from bin\\dlss';
 return{ok:rtx&&dll,text:`${gpuPart} · ${dllPart}`};
}
function settingRow(f){
 const name=`<span title="${esc(f.note+' · '+f.file+'.ini / '+f.key+' · '+f.when)}">${esc(f.name)}</span>`;
 if(f.key==='neural_rendering'){
  const lock=lockReason(f.key),n=neuralNote();
  const sub=`${esc(lock||f.hint)}<div class="statusnote ${n.ok?'ok':'warn'}">${esc(n.text)}</div>`;
  return row(name,sub,toggle(f.key),'gpu');
 }
 return row(name,esc(lockReason(f.key)||f.hint+(f.key==='frame_warp'?' Needs nvngx_latewarp.dll.':'')),f.free?folderControl(f):control(f.key))
}
function graphicsProfiles(){
 const set=S.snap.settings,off=S.snap.running||!S.snap.root;
 const active=set.profiles.find(p=>p.id===set.profile);
 const summary=active?`<b>${esc(active.label)}</b> · ${esc(active.summary)}`:'<b>Custom</b> · Settings match no one-click profile';
 return `<div class="profiles" role="group" aria-label="One-click graphics profiles">
 <div class="spread"><h2>One-click graphics</h2><span class="sub mono">${set.nvidia?'NVIDIA · DLSS + Reflex':'AMD / Intel · FSR'}</span></div>
 <div class="profilegrid">${set.profiles.map(p=>`<button class="profilebtn ${p.id===set.profile?'active':''}" data-do="profile:${esc(p.id)}" aria-pressed="${p.id===set.profile}" title="${esc(p.summary)}" ${off?'disabled':''}><b>${esc(p.label)}</b><small>${esc(p.tag)}</small></button>`).join('')}</div>
 <p class="sub summary" title="${esc(active?active.summary:'')}">${summary}</p></div>`
}

const missingRequired=()=>(S.check?.dlls||[]).filter(d=>d.required&&!d.present);
// Libraries a chosen setting needs and that are not there (upscaler = dlss without nvngx_dlss.dll).
const missingNeeds=()=>(S.check?.needs||[]).filter(n=>!n.present);
// The advice for each video memory tier: title, text, and the preset it offers.
const vramAdvice={
 unsupported:['4 GB or less of video memory','Below what the game needs: it may not start, or may end with 0x887A0005. If you try it: Series S, 1280×720, 30 FPS, textures 2 levels down, streaming budget 2500, no frame generation.',null],
 experimental:['5–6 GB of video memory (experimental)','Series S at 720p or 900p and 30 FPS, frame generation off, a texture level down and a 2500 MB streaming budget.','low_vram_6gb'],
 limited:['7–8 GB of video memory','Series S at 1080p with Quality upscaling, frame generation off and a 2500 MB streaming budget. Try full textures first; drop a level only if it stutters or crashes.','low_vram_8gb']
};
function status(){
 const s=S.snap;
 if(!s.root)return{text:'Choose your FUNK folder',bad:true,fix:['root','Choose folder']};
 if(s.preparing)return{text:'Preparing shaders'};
 if(s.running)return{text:'Game running'};
 if(missingRequired().some(d=>d.path.startsWith('D3D12')))return{text:'Repair required',bad:true,fix:['repair','Repair']};
 if(!s.game_ok)return{text:'Choose your game folder',bad:true,fix:['game','Choose folder']};
 if(s.settings.problems.length||s.error)return{text:'Check options.ini',bad:true,fix:['go:benchmarks','Details']};
 if(!S.check)return{text:'Checking hardware…'};
 if(missingNeeds().length)return{text:missingNeeds()[0].path.split('\\').pop()+' missing',bad:true,fix:['go:benchmarks','Details']};
 if(S.check.recommended_heap_mb||S.check.low_vram||missingRequired().length)return{text:'Review preflight'};
 return{text:'Ready to launch'}
}
function heapText(){
 const c=S.check;if(!c)return'Checking…';
 if(c.gpu&&c.gpu.vendor_id!==0x10de)return'Not used';
 return c.heap.heap_mb?c.heap.heap_mb.toLocaleString('en-GB')+' MiB':'Unknown'
}
function hardware(){
 const c=S.check,wait='Checking…',g=c?.gpu,miss=[...missingRequired(),...missingNeeds()];
 const gib=b=>Math.round(b/1073741824)+' GB';
 return[
  ['gpu','Graphics',c?(g?g.name.replace('NVIDIA GeForce ','').replace('AMD Radeon ','Radeon ')+' · '+gib(g.dedicated_vram_bytes):'Unknown'):wait],
  ['ram','Memory',c?(c.ram_bytes?gib(c.ram_bytes):'Unknown'):wait],
  ['monitor','Display',c?(c.display?`${c.display.width} × ${c.display.height} · ${c.display.refresh_hz} Hz`:'Unknown'):wait],
  [miss.length?'bad':'check','Runtime DLLs',!c?wait:!S.snap.root?'No install':miss.length?miss[0].path.split('\\').pop()+' missing':'Installed'],
  [c?.recommended_heap_mb?'warn':'check','NVIDIA shader heap',heapText()],
  ['check','Shader cache limit',c?(c.heap.cache_limit||'Unknown'):wait]
 ]
}

// The two Play-page switches: each option's label, its line in the live note, and its tooltip.
// No counts or times: the catalog size and the first-launch time depend on the build, the GPU and what was played.
const modes=[
 {key:'shader_wait',label:'Play mode',opts:[
  ['full','Strict','Strict (recommended): never skips a draw, waits for a late pipeline','Waits for every pipeline before drawing with it, so nothing is skipped or pops in. Run Prepare Shaders once first, so Strict rarely has to wait. shader_wait = full'],
  ['skip','Relaxed','Relaxed: skips draws whose pipeline is not compiled yet (objects can be missing for a moment)','Never blocks a frame on a late pipeline: a draw whose pipeline is still compiling is skipped until it is ready. shader_wait = skip']]},
 {key:'warm_mode',label:'Shader warm-up',opts:[
  ['all','Full (All Catalog)','Full warm-up (recommended): every pipeline in the recorded catalog before play','Compiles the whole recorded pipeline catalog up front, so driving has the fewest late compiles. Much longer first start. warm_mode = all'],
  ['selective','Fast (Essential)','Fast warm-up: the pipelines startup draws are known to need','Compiles at startup only the pipelines recorded draws are known to need. Shortest start; more late compiles unless you run Prepare Shaders first. warm_mode = selective']]}
];
// Strict + Full is the recommended default to avoid in-game compile stutters.
const recommendedModes=()=>S.snap.settings.values.shader_wait!=='skip'&&S.snap.settings.values.warm_mode!=='selective';
const modeValue=m=>{const f=fieldOf(m.key);return S.snap.settings.values[m.key]??f?.default??m.opts[0][0]};
function modeSwitch(m){
 if(!fieldOf(m.key))return'';
 const v=modeValue(m),lock=lockReason(m.key);
 return `<span class="seg" role="radiogroup" aria-label="${esc(m.label)}">${m.opts.map(([value,label,,tip])=>`<button role="radio" aria-checked="${value===v}" data-do="mode:${esc(m.key)}:${esc(value)}" title="${esc(lock||m.label+' · '+tip)}" ${lock?'disabled':''}>${esc(label)}</button>`).join('')}</span>`
}
function modeNote(){
 const parts=modes.filter(m=>fieldOf(m.key)).map(m=>{const v=modeValue(m);return(m.opts.find(o=>o[0]===v)||[])[2]}).filter(Boolean);
 if(parts.length&&recommendedModes())parts.push('Run Prepare Shaders once after installing or updating a build or driver');
 return parts.length?`<p class="modenote" aria-live="polite">${esc(parts.join(' · '))}</p>`:''
}
function launchInfo(){
 const s=S.snap,st=status(),set=s.settings;
 const names=Object.fromEntries(set.presets.map(p=>[p.id,p.label]));
 const presets=[...set.presets.map(p=>p.id),'custom'];
 return `<div class="row status"><span class="dot ${st.bad?'error':''}"></span>${esc(st.text)}${st.fix?btn(st.fix[0],st.fix[1],'','link fix'):''}<span class="divider"></span>${select('console','Console profile',['series-x','series-s'],set.console,pretty,'console',s.running)}</div>
 <div class="row actions"><button class="primary play" data-do="play" title="Play (Enter)" ${s.running||s.preparing||S.busy?'disabled':''}>${icon('play')}${s.preparing?'PREPARING':s.running?'PLAYING':'PLAY'}</button>${s.preparing?`<button class="prepare" data-do="stopprepare" title="Stop background shader preparation (compiled pipelines so far are kept)">${icon('close')}Stop Prepare</button>`:`<button class="prepare" data-do="prepare" title="${esc(s.preload?`Compiles the GPU pipelines for this GPU and driver silently in the background (launch-funk.ps1 -Preload -Headless${set.console==='series-s'?' -SeriesS':''}), then exits, so Play does not stall on them. One time after a new build or driver.`:'This build\'s launch script has no Prepare Shaders mode (-Preload). Use Translate shaders (CPU only) under Updates & Cache, or update the build.')}" ${s.running||S.busy||!s.root||!s.game_ok||!s.preload?'disabled':''}>${icon('layers')}Prepare Shaders</button>`}${select('preset','Active preset',presets,set.preset,x=>names[x]||'Custom','preset',s.running||s.preparing||!s.root)}${modes.map(modeSwitch).join('')}</div>
 ${modeNote()}`
}
// The last finished session's summary (close-on-play, after Victory Bogdy Launcher 2.1.0).
const lasted=s=>s>=3600?`${Math.floor(s/3600)} h ${Math.floor(s%3600/60)} min`:s>=60?`${Math.floor(s/60)} min ${s%60} s`:`${s} s`;
const fpsOf=v=>v==null?'—':v.toFixed(v<10?1:0);
// Total playtime kept in playtime.json: total, session count and last played.
function playtimeCard(){
 const p=S.snap.playtime;if(!p||!p.total_seconds)return'';
 const stat=(label,value,cls='')=>`<div class="stat ${cls}"><span>${esc(label)}</span><b>${value}</b></div>`;
 return `<section class="session" aria-label="Your playtime"><div class="spread"><h2>Your playtime</h2></div>
 <div class="stats">${stat('Total played',lasted(p.total_seconds))}${stat('Sessions',p.session_count)}${stat('Last played',p.last_played_unix?date(p.last_played_unix*1000):'—')}</div></section>`
}
function sessionCard(){
 const x=S.snap.last_session;if(!x)return'';
 const stat=(label,value,cls='')=>`<div class="stat ${cls}"><span>${esc(label)}</span><b>${value}</b></div>`;
 const vram=x.peak_vram_gb!=null?`${x.peak_vram_gb.toFixed(1)}<small> / ${x.vram_budget_gb.toFixed(1)} GB</small>`:'—';
 const freezes=x.freezes?`${x.freezes}<small> · up to ${x.longest_freeze_s} s</small>`:'None';
 const waits=x.pipeline_waits?`${x.pipeline_waits}<small> · ${(x.pipeline_wait_ms/1000).toFixed(1)} s, max ${x.longest_wait_ms} ms</small>`:'None';
 return `<section class="session" aria-label="Last session summary"><div class="spread"><h2>Last session${x.build?` <small>· ${esc(x.build)}</small>`:''}</h2><span class="row">${x.started?`<time>${date(x.started)}</time>`:''}${btn('dismisssession','Dismiss','close','ghost',true)}</span></div>
 <div class="stats">${stat('Played',esc(lasted(x.duration_s)))}${stat('Average',fpsOf(x.avg_fps)+'<small> fps</small>','hi')}${stat('10% low',fpsOf(x.low10_fps)+'<small> fps</small>')}${stat('Minimum',fpsOf(x.min_fps)+'<small> fps</small>')}${stat('Peak VRAM',vram)}${stat('Freezes',freezes,x.freezes?'warn':'ok')}${stat('Pipeline waits',waits,x.longest_wait_ms>=250?'warn':'')}</div></section>`
}
function home(){
 const s=S.snap,save=s.last_save;
 return `${sessionCard()}${playtimeCard()}<div class="home"><section>
 <div class="spread"><h2>Quick settings</h2>${link('settings','All settings','arrow')}</div>
 <div class="quick">${['resolution','frame_rate','hdr','upscaler','upscaler_mode','frame_generation'].map(k=>`<label title="${esc(lockReason(k))}">${esc(fieldOf(k).name)}${control(k)}</label>`).join('')}</div>
 </section><section class="system"><div class="spread"><h2>System check</h2>${link('benchmarks','Diagnostics','arrow')}</div>
 ${hardware().map(([i,name,value])=>`<div class="hardware">${icon(i,i)}<span>${name}</span><b>${esc(value)}</b></div>`).join('')}</section></div>
 <div class="profileband">${graphicsProfiles()}</div>
 <div class="row save">${icon('saves')}<b>${save?'Latest save':'No FUNK saves yet'}</b><time>${save?date(save.modified):''}</time>${link('saves','Manage saves','right')}</div>`
}
function settings(){
 const set=S.snap.settings,off=S.snap.running||!S.snap.root;
 return `<section class="page"><div class="spread"><h1>Settings</h1><div class="tools">${set.can_undo?btn('undo','Undo','','',false,'',off):''}${btn('shortcut','Quick Play shortcut','enter','',false,'Create a Funk 2 Quick Play shortcut on the desktop',!S.snap.root)}${btn('reload','Reload INI','updates','',false,'',!S.snap.root)}${btn('resettab','Reset tab','','',false,'',off)}${btn('import','Load INI','upload','',false,'',off)}${btn('ini:options','View & export','download','',false,'',!S.snap.root)}${btn('defaults','Reset','','',false,'',off)}</div></div>
 <div class="tabs">${groups.map((g,i)=>btn('tab:'+i,g,'',i===S.tab?'active':'')).join('')}</div>
 ${graphicsProfiles()}
 ${runtimeCallouts()}
 ${S.tab===4?advancedRows():`<div class="settings">${set.fields.filter(f=>f.group===S.tab).map(settingRow).join('')}</div>`}
 <p class="sub">${off?(S.snap.running?'The game is running. Close it to make changes.':'Choose the install folder to edit settings.'):'Written to options.ini and settings.ini, with a backup of each · Changes apply on next launch.'}</p></section>`
}
function saves(){
 const d=S.saves,busy=S.snap.running||S.busy;
 if(!S.snap.root)return needRoot('Saves');
 if(!d)return `<section class="page"><h1>Saves</h1><p class="sub">Scanning…</p></section>`;
 const info=s=>s?`${s.files} ${s.files===1?'file':'files'} · ${size(s.bytes)}`:'No saves yet';
 return `<section class="page"><div class="spread"><h1>Saves</h1><div class="tools">${btn('open:saves','Open save folder','folder','',false,'',!d.funk.summary)}${btn('backup','Back up Funk','saves','primary',false,'',busy||!d.funk.summary)}</div></div>
 ${S.snap.running?'<div class="notice">Close the game to back up, import or restore.</div>':''}
 <div class="panel"><div class="group"><h2>Funk <small> · ${info(d.funk.summary)}</small></h2><code class="muted">${esc(d.funk.path)}</code></div>
 ${d.entries.map(e=>row(esc(e.name),info(e),'','saves',`<time>${date(e.modified)}</time>`)).join('')||'<div class="entry muted">No save slots yet. They appear after the game saves.</div>'}</div>
 <div class="panel"><div class="group"><h2>Other forks</h2></div>
 ${d.sources.map(s=>row(s.id,`<code>${esc(s.path)}</code>`,btn('askimport:'+s.id,'Copy into Funk','copy','',false,'',busy),'folder',`<time>${date(s.summary.modified)}</time>`)).join('')||'<div class="entry muted">No larp or vodka saves found in %APPDATA%.</div>'}</div>
 <div class="panel"><div class="group"><h2>Backups</h2>${btn('open:backups','Open folder','folder','link',false,'',!d.backups.length)}</div>
 ${d.backups.map(b=>row(esc(b.id),`${info(b.summary)} · <time>${date(b.summary.modified)}</time>`,btn('askrestore:'+b.id,'Restore','','',false,'',busy),'clock')).join('')||'<div class="entry muted">No backups yet.</div>'}</div></section>`
}
const needRoot=title=>`<section class="page"><div class="spread"><h1>${title}</h1></div><p class="sub">Choose your FUNK install folder to continue.</p><div class="tools">${btn('root','Choose folder','folder','primary')}</div></section>`;

function advice(){
 const c=S.check,out=[];
 for(const p of S.snap.settings.problems)out.push(row('options.ini would stop the launch',esc(p),btn('ini:options','View'),'bad'));
 if(S.snap.error)out.push(row('Configuration problem',esc(S.snap.error),'','bad'));
 if(!c)return out.join('');
 const miss=missingRequired();
 if(miss.length)out.push(row(esc(miss.map(d=>d.path).join(', '))+' missing','Run setup-runtime.cmd before playing.',btn('repair','Repair','','',false,'',S.snap.running),'bad'));
 else if(S.snap.root)out.push(row('Required runtimes available','D3D12Core.dll and SDL3.dll are present.','','ok'));
 const busy=S.snap.running||S.snap.installing||S.rbusy;
 for(const n of missingNeeds()){
  const fix=n.runtime?btn('rt:'+n.runtime,'Install','download','primary',false,'',busy)+btn(n.runtime==='latewarp'?'rtlate':'rtimport:'+n.runtime,'Import file','upload','link',false,'Import a copy you downloaded yourself; it is verified first',busy):'';
  out.push(row(`${esc(n.feature)} is on, but ${esc(n.path.split('\\').pop())} is missing`,`${esc(n.key)} = ${esc(n.value)} needs bin\\${esc(n.path)}. ${n.runtime?'Install it, or import a copy you downloaded: it is checked before it is placed.':'Place NVIDIA\'s signed file there by hand, or turn the setting off.'}`,fix,'bad'))
 }
 if(S.snap.root&&!missingNeeds().length&&(c.needs||[]).length)out.push(row('Chosen features have their runtimes',(c.needs||[]).map(n=>esc(n.path.split('\\').pop())).join(', ')+' present.','','ok'));
 if(c.recommended_heap_mb)out.push(row('NVIDIA shader heap below 1,024 MiB',`Raise it to ${c.recommended_heap_mb.toLocaleString('en-GB')} MiB. The fix asks for administrator rights.`,btn('fixheap','Fix','','',false,'',S.snap.running),'warn'));
 const v=c.vram_tier&&vramAdvice[c.vram_tier];
 if(v)out.push(row(v[0],v[1],v[2]?btn('preset:'+v[2],'Apply '+(S.snap.settings.presets.find(p=>p.id===v[2])?.label||'preset'),'','',false,'',S.snap.running||!S.snap.root):'',c.vram_tier==='unsupported'?'bad':'warn'));
 return out.join('')
}
function benchmarks(){
 const d=S.diag,c=S.check,b=d?.bench;
 const cmds=b?[...b.commands]:[];if(d?.bench_cmd&&!cmds.includes(d.bench_cmd))cmds.unshift(d.bench_cmd);
 const file=p=>p.split(/[\\/]/).pop().replace(/\.cmd$/i,'');
 const chosen=cmds.includes(S.cmd)?S.cmd:d?.bench_cmd||cmds[0]||'';
 S.cmd=chosen;
 const lens=S.btab==='lens';
 const tabs=`<div class="tabs">${btn('btab:bench','Benchmarks','',lens?'':'active')}${btn('btab:lens','Lens','',lens?'active':'')}</div>`;
 if(lens)return `<section class="page"><div class="spread"><h1>Diagnostics & benchmarks</h1></div>${tabs}${lensView()}</section>`;
 return `<section class="page"><div class="spread"><h1>Diagnostics & benchmarks</h1>${btn('support','Export Support ZIP','download','',false,'',!S.snap.root||S.busy)}</div>${tabs}
 <div class="panel"><div class="group"><div><h2>Benchmark runs</h2><p class="sub">${b?.kit?esc(b.kit):'No activity-bench-kit results found.'}</p></div>
 <div class="tools">${cmds.length?select('cmd','Benchmark command',cmds,chosen,file,'benchcmd')+btn('runbench','Run benchmark','play','primary',false,'',S.snap.running):''}${btn('pickcmd','Choose .cmd','cmd')}${btn('pickkit','Kit folder','folder')}</div></div>
 ${b?.runs.length?`<div class="table runs"><table><thead><tr><th>Run</th><th>Scene</th><th>Avg FPS</th><th>1% Low</th><th>Prep ms</th></tr></thead><tbody>${b.runs.map(r=>`<tr><td>${esc(r.run)}</td><td>${esc(r.scene)}${r.crashed?' <span class="error">crashed</span>':''}</td><td>${esc(r.avg_fps)}</td><td>${esc(r.low1_fps)}</td><td>${esc(r.prep_ms)}</td></tr>`).join('')}</tbody></table></div>`:`<div class="entry muted">${d?'No runs to show.':'Loading…'}</div>`}</div>
 ${passportPanel()}
 ${pcSetup()}
 <div class="grid"><section class="panel"><div class="group"><h2>Hardware preflight</h2>${btn('recheck','Check again','updates','link')}</div>
 <div class="entry">${icon('gpu')}<div><b>${esc(c?.gpu?.name||(c?'Unknown GPU':'Checking…'))}</b><div class="sub">${c?.gpu?'Driver '+esc(c.gpu.driver||'unknown'):''}</div></div></div>
 ${(c?.dlls||[]).map(d=>row(esc(d.path),esc(d.feature)+(d.required?' · required':' · optional'),`<span class="${d.present?'ok':d.required?'error':'muted'}">${d.present?'Present':'Missing'}</span>`,d.present?'ok':d.required?'bad':'warn')).join('')}</section>
 <section class="panel"><div class="group"><h2>Report</h2>${btn('log','View log','cmd','link')}</div>
 ${advice()}
 ${d?.fingerprint?`<div class="entry">${icon('info')}<div class="grow"><b>Support fingerprint</b><div class="sub">Paste this first in a report: it answers what support asks first.</div><pre>${esc(d.fingerprint)}</pre></div>${btn('copyprint','Copy','copy','link')}</div>`:''}
 ${row('Support ZIP','Logs and settings with profile names redacted. No saves. Review it before sharing.','','box')}</section></div></section>`
}
function updates(){
 const d=S.diag?.cache,builds=S.builds,rel=S.releases,busy=S.snap.running;
 return `<section class="page"><div class="spread"><h1>Updates & Cache</h1><div class="tools">${btn('open:root','Open folder','folder','',false,'',!S.snap.root)}${btn('classic','Classic .cmd mode','cmd','',false,'',!S.snap.root)}</div></div>
 <div class="cols"><div><section class="panel" style="margin-top:0"><div class="group"><h2>Installed builds</h2>${btn('root','Choose folder','folder','link',false,'',busy)}</div>
 ${(builds||[]).map(b=>row(esc(b.name),`<code>${esc(b.path)}</code>${b.portable_saves?' · <span class="warn">has its own saves in data\\</span>':''}`,b.current?'<span class="row ok">'+icon('ok')+'Current</span>':btn('use:'+builds.indexOf(b),'Use this build','','',false,'',busy),'box',`<time>${date(b.modified)}</time>`)).join('')||'<div class="entry muted">No install folder chosen.</div>'}
 <p class="sub">Switching only changes which folder the launcher starts. A different build can recompile shaders.</p></section>
 ${releasesPanel()}
 ${runtimes()}</div>
 <div><section class="panel" style="margin-top:0"><div class="group"><h2>Cache</h2><small>${d?(d.total_bytes?'On disk':'Empty'):''}</small></div>
 ${d?row('Translated shaders',d.shader_bytes?'Kept between launches':'Compiled on next launch',`<code>${size(d.shader_bytes)}</code>`,'layers')+row('Pipelines','Per adapter and driver',`<code>${size(d.pipeline_bytes)}</code>`,'gpu')+row('Warm manifest',d.warm_manifest?'Present · startup pipelines are prepared':'Not yet recorded','','clock')+row('Total','',`<code>${size(d.total_bytes)}</code>`,'box'):'<div class="entry muted">Measuring…</div>'}
 <div class="entry"><code class="muted grow">${esc(S.snap.cache_dir||'')}</code>${btn('open:cache','Open cache folder','folder','ghost',true,'',!S.snap.root)}</div>
 ${row('Translate shaders (CPU only)','Runs larp.exe translate over the game folder: translates the title\'s shaders on the CPU, offline. It does not compile GPU pipelines; Prepare Shaders on the Play page does.',btn('translate','Translate','layers','',false,'',busy||S.busy||!S.snap.root||!S.snap.game_ok),'layers')}</section>
 <div class="block"><p class="sub">Builds share the FUNK save folder unless a build keeps portable saves.</p></div></div></div></section>`
}
