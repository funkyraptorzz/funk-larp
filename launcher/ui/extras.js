'use strict';
// Controls, Mods, PC Setup, runtime downloads, releases, launch progress and crash help.
const norm=t=>String(t||'').toLowerCase().replace(/^v/,'');
const bar=(done,total,label)=>`<div class="bar" role="progressbar" aria-label="${esc(label)}">${total?`<progress max="${total}" value="${Math.min(done||0,total)}"></progress>`:'<progress></progress>'}</div>`;
const mb=b=>b?(b/1048576).toFixed(1)+' MB':'';

// ---------------------------------------------------------------- Controls
const KEYS={Space:'Space',ShiftLeft:'LShift',ShiftRight:'RShift',ControlLeft:'LCtrl',ControlRight:'RCtrl',AltLeft:'LAlt',AltRight:'RAlt',Tab:'Tab',Enter:'Enter',Backspace:'Backspace',CapsLock:'CapsLock',Insert:'Insert',Delete:'Delete',Home:'Home',End:'End',PageUp:'PageUp',PageDown:'PageDown',ArrowUp:'Up',ArrowDown:'Down',ArrowLeft:'Left',ArrowRight:'Right',NumpadMultiply:'NumMultiply',NumpadAdd:'NumAdd',NumpadSubtract:'NumSubtract',NumpadDecimal:'NumDecimal',NumpadDivide:'NumDivide',Minus:'Minus',Equal:'Equals',Comma:'Comma',Period:'Period',Slash:'Slash',Semicolon:'Semicolon',BracketLeft:'LBracket',BracketRight:'RBracket',Backslash:'Backslash',Backquote:'Grave',Quote:'Quote'};
function tokenOf(e){
 const c=e.code;
 if(/^Key[A-Z]$/.test(c))return c[3];
 if(/^Digit\d$/.test(c))return c[5];
 if(/^F([1-9]|1[0-2])$/.test(c))return c;
 if(/^Numpad\d$/.test(c))return 'Num'+c[6];
 return KEYS[c]||''
}
const mouseToken=b=>['Mouse1','Mouse3','Mouse2','Mouse4','Mouse5'][b]||'';
const list=v=>!v||/^(none|unbound)$/i.test(v.trim())?[]:v.split(',').map(x=>x.trim()).filter(Boolean);
const cap={key:null,mode:'replace'};

function controls(){
 if(!S.snap.root)return needRoot('Controls');
 const c=S.controls;
 if(!c)return `<section class="page"><h1>Controls</h1><p class="sub">Reading controls.ini…</p></section>`;
 const off=S.snap.running,sections=[...new Set(c.binds.map(b=>b.section))];
 const clash=new Set(c.conflicts);
 return `<section class="page"><div class="spread"><h1>Controls</h1><div class="tools">${btn('ctlpreset:classic','Classic layout','','',false,'',off)}${btn('ctlpreset:modern','Modern layout','','',false,'',off)}${btn('open:controls','Open file','folder','',false,'',!c.exists)}</div></div>
 <p class="sub">Profile <b>${esc(c.profile)}</b> · <code>${esc(c.path)}</code>${c.exists?'':' · not created yet; the first change writes it'}</p>
 ${off?'<div class="notice">Close the game to change controls.</div>':''}
 ${c.conflicts.length?`<div class="notice">Used by more than one action: ${c.conflicts.map(esc).join(', ')}</div>`:''}
 ${sections.map(s=>`<div class="panel"><div class="group"><h2>${esc(s)}</h2></div>${c.binds.filter(b=>b.section===s).map(b=>{
  const keys=list(b.value);
  return row(esc(b.label),esc(b.about),`<span class="keys">${keys.map(k=>`<kbd class="${clash.has(k)?'clash':''}">${esc(k)}</kbd>`).join('')||'<span class="muted">Unbound</span>'}</span>`+btn('bind:'+b.key,'Rebind','','',false,'Replace with a new key',off)+btn('bindadd:'+b.key,'Add','','link',false,'Add another key',off||keys.length>=4)+btn('bindclear:'+b.key,'Clear','','link',false,'',off||!keys.length)+btn('bindreset:'+b.key,'Default','','link',false,'Classic or modern default',off))
 }).join('')}</div>`).join('')}
 <div class="panel"><div class="group"><h2>Options</h2></div>${c.options.map(o=>row(esc(o.label),esc(o.about),o.min==null&&o.max==null?select('ctl:'+o.key,o.label,['0','1'],o.value==='1'||o.value==='true'?'1':'0',v=>v==='1'?'On':'Off','',off):`<input class="num" data-ctl="${esc(o.key)}" type="number" step="any" min="${o.min}" max="${o.max}" value="${esc(o.value)}" aria-label="${esc(o.label)}" ${off?'disabled':''}>`)).join('')}</div></section>`
}
function capture(key,mode){
 const b=S.controls.binds.find(x=>x.key===key);
 cap.key=key;cap.mode=mode;
 modal((mode==='add'?'Add a key to ':'Rebind ')+b.label,`<div class="capture" tabindex="0" id="capture"><b>Press a key or click a mouse button</b><span class="sub">Esc cancels · now: ${esc(b.value||'none')}</span></div>`,'','Cancel');
 $('#capture').focus()
}
async function bindWrite(key,value){
 const r=await call('controls_apply',{changes:[[key,value]],profile:null});
 if(r.ok){S.controls=r.value;render()}
}
function takeBinding(token){
 if(!cap.key||!token)return false;
 const b=S.controls.binds.find(x=>x.key===cap.key),keys=cap.mode==='add'?list(b.value):[];
 if(!keys.includes(token))keys.push(token);
 const key=cap.key;cap.key=null;dlg.close();
 bindWrite(key,keys.slice(0,4).join(', '));
 return true
}
const _dlg=document.querySelector('dialog');
if(_dlg){
 _dlg.addEventListener('close',()=>{cap.key=null});
 _dlg.addEventListener('mousedown',e=>{
  if(!cap.key||e.target.closest('button'))return;
  if(takeBinding(mouseToken(e.button)))e.preventDefault()
 });
 _dlg.addEventListener('contextmenu',e=>{if(cap.key)e.preventDefault()});
}

// -------------------------------------------------------------------- Mods
function modsView(){
 if(!S.snap.root)return needRoot('Mods');
 const m=S.mods,off=S.snap.running;
 if(!m)return `<section class="page"><h1>Mods</h1><p class="sub">Scanning mod folders…</p></section>`;
 return `<section class="page"><div class="spread"><h1>Mods</h1><div class="tools">${btn('modfolder','Open mods folder','folder','',false,'',false)}${btn('modinstall','Install a mod','download','primary',false,'',off||S.busy)}</div></div>
 <p class="sub">The game loads every enabled .dll or .asi from these folders, in the order shown. Where two files share a name, only the first one loads. Turning a mod off adds <code>.disabled</code> to its name; removing one moves it to a <code>.removed</code> folder beside it, and nothing is deleted.</p>
 ${off?'<div class="notice">Close the game to change mods.</div>':''}
 ${visePanel()}
 <div class="panel"><div class="group"><h2>Installed mods</h2><small>${m.mods.filter(x=>x.enabled&&!x.shadowed).length} loading · ${m.mods.length} found</small></div>
 ${m.mods.map((x,i)=>row(esc(x.name),`${x.kind.toUpperCase()} · ${size(x.size)} · <code>${esc(x.folder)}</code>${x.shadowed?' · <span class="warn">not loaded: an earlier copy has the same name</span>':''}${x.duplicate?' · <span class="warn">a disabled copy sits beside it</span>':''}`,btn('modtoggle:'+i,x.enabled?'Turn off':'Turn on','','',false,'',off)+btn('modask:'+i,'Remove','close','link',false,'',off),x.enabled&&!x.shadowed?'ok':'box',x.order?`<span class="order" title="Load order">#${x.order}</span>`:'')).join('')||'<div class="entry muted">No mods installed. Mods are code that runs inside the game: install only files you trust.</div>'}</div>
 <div class="panel"><div class="group"><h2>Folders searched</h2></div>${m.folders.map(f=>row(`<code>${esc(f.path)}</code>`,f.primary?'New mods go here':'',f.exists?'<span class="ok">Found</span>':'<span class="muted">Not created</span>','folder')).join('')}</div></section>`
}

// -------------------------------------------------------------------- VISE
function visePanel(){
 const v=S.vise,p=S.viseprog,busy=S.snap.running||S.snap.installing||S.visebusy;
 if(!v)return `<div class="panel"><div class="group"><h2>VISE</h2></div><div class="entry muted">Checking…</div></div>`;
 const state=v.installed?`Installed: <b>${esc(v.installed)}</b>${v.enabled?'':' · switched off (xinput1_4.dll.off)'}${v.managed?'':' · installed by VISE\'s own installer'}`:'Not installed';
 return `<div class="panel"><div class="group"><div><h2>VISE</h2><p class="sub">Script and plugin loader (MIT, letilav0/VISE). ${state}. Downloads the newest stable release, checks it against its SHA256SUMS.txt and every file inside, and places it in <code>bin\\</code> beside larp.exe. Your <code>vise.ini</code>, plugin settings, scripts and mods are kept.</p></div>
 <div class="tools">${btn('viseask',v.installed?'Update VISE':'Install VISE','download','primary',false,'',busy)}${v.managed?btn('viseunask','Uninstall','close','link',false,'',busy):''}</div></div>
 ${v.foreign_proxy?'<div class="notice">bin\\xinput1_4.dll is not VISE\'s: another hook uses it. Installing keeps it as xinput1_4.dll.pre-vise.bak (and uninstalling puts it back), so that hook stops loading while VISE is installed.</div>':''}
 ${p?`<div class="entry"><div class="grow"><b>${esc(p.message)}</b>${bar(p.bytes,p.total,p.message)}</div><span class="sub">${p.total?mb(p.bytes)+' / '+mb(p.total):mb(p.bytes)}</span></div>`:''}</div>`
}
function viseAsk(){
 const v=S.vise||{};
 modal((v.installed?'Update':'Install')+' VISE?',`<p>The launcher downloads the newest stable VISE release from GitHub, verifies its SHA-256 and every file inside, and places it in <code>bin\\</code>. <code>vise.ini</code>, plugin settings, scripts and mods you changed are kept. Close the game first.</p>${v.foreign_proxy?'<p class="bad">bin\\xinput1_4.dll belongs to another hook. It is kept as xinput1_4.dll.pre-vise.bak and stops loading while VISE is installed.</p>':''}`,btn('visedo',v.installed?'Update':'Install','download','primary'),'Cancel')
}
async function viseRun(cmd,done){
 if(dlg.open)dlg.close();
 S.visebusy=true;S.viseprog={message:'Starting',bytes:0};render();
 const r=await call(cmd);
 S.visebusy=false;S.viseprog=null;
 const s=await call('vise_status');if(s.ok)S.vise=s.value;
 render();
 if(r.ok)modal(done,`<p>VISE ${esc(r.value.version)} · ${cmd==='vise_uninstall'?`${r.value.removed} file${r.value.removed===1?'':'s'} removed`:`${r.value.placed} file${r.value.placed===1?'':'s'} placed${r.value.removed?` · ${r.value.removed} old files removed`:''}`}.</p>${r.value.kept.length?`<p>Kept as yours: <code>${r.value.kept.map(esc).join('</code>, <code>')}</code></p>`:''}${r.value.proxy_backup?`<p>The other xinput1_4.dll ${cmd==='vise_uninstall'?'is back in place':'is kept as <code>'+esc(r.value.proxy_backup)+'</code>'}.</p>`:''}${r.value.disabled?'<p>VISE stays switched off (xinput1_4.dll.off).</p>':''}`)
}

// ---------------------------------------------------------------- PC Setup
const statusIcon={ok:'ok',warn:'warn',bad:'bad',info:'info'};
function pcSetup(){
 const p=S.pc;
 return `<div class="panel"><div class="group"><h2>PC Setup</h2>${btn('pcrefresh','Check again','updates','link',false,'',S.busy)}</div>
 ${!p?'<div class="entry muted">Checking…</div>':p.map(c=>row(esc(c.title),esc(c.detail),c.fix?btn('pcask:'+c.id,c.fix,'','',false,'',S.snap.running||S.busy):'',statusIcon[c.status]||'info')).join('')}</div>`
}
function askFix(id){
 const c=S.pc.find(x=>x.id===id);if(!c)return;
 const extra=id==='defender'?'<p class="bad">Windows Defender will stop scanning these folders. Anything placed there, including a mod, is not checked for malware. Only continue if you trust everything you put in them.</p>':'';
 modal(c.fix+'?',`<p>${esc(c.detail)}</p>${c.admin?'<p>Windows will ask for administrator permission once.</p>':''}${c.reboot?'<p>This takes effect after Windows restarts.</p>':''}${extra}`,btn('pcfix:'+id,c.fix,'','primary'),'Cancel')
}

// ---------------------------------------------------------------- Runtimes
function runtimeCallouts(){
 const set=S.snap.settings,r=S.rt;
 if(!r||!S.snap.root)return'';
 const byId=Object.fromEntries(r.map(x=>[x.id,x]));
 const busy=S.snap.running||S.snap.installing||S.rbusy;
 const out=[];
 const add=(id,title,detail)=>{
  const x=byId[id];
  if(!x||x.state!=='missing')return;
  out.push(`<div class="callout">${icon('download')}<div class="grow"><b>${esc(title)}</b><div class="sub">${esc(detail)}</div></div>${btn('rt:'+id,'Install Missing Runtime','download','primary',false,'',busy)}</div>`)
 };
 if(set.xess)add('xess','XeSS runtime missing','This build ships XeSS. Install Intel XeSS to enable XeSS upscaling.');
 if(set.nvidia)add('dlss-rr','DLSS Ray Reconstruction missing','Install NVIDIA DLSS Ray Reconstruction for sharper ray-traced lighting (nvngx_dlssd.dll).');
 if(set.nvidia)add('dlss-int8','DLSS INT8 accelerator missing','Optional. Speeds up DLSS on RTX 20 and 30 series cards.');
 if(set.values.frame_warp==='on')add('latewarp','Reflex 2 Frame Warp runtime missing','Frame Warp is on. Install NVIDIA Reflex 2 Frame Warp 310.7 (nvngx_latewarp.dll) so it can run.');
 return out.length?`<div class="callouts" aria-label="Missing runtimes">${out.join('')}</div>`:''
}
function runtimes(){
 const r=S.rt,p=S.rprog,busy=S.snap.running||S.snap.installing||S.rbusy;
 const word={verified:'Verified',installed:'Present, different',missing:'Missing'};
 return `<section class="panel"><div class="group"><div><h2>Runtime libraries</h2><p class="sub">Downloaded from the vendor, checked against a fixed SHA-256 and only then placed in <code>bin\\</code>.</p></div>${btn('rtall','Download missing','download','',false,'',busy||!S.snap.root||!r)}</div>
 ${p?`<div class="entry"><div class="grow"><b>${esc(p.message)}</b>${bar(p.bytes,p.total,p.message)}</div><span class="sub">${p.total?mb(p.bytes)+' / '+mb(p.total):mb(p.bytes)}</span></div>`:''}
 ${!r?'<div class="entry muted">Checking…</div>':r.map(x=>row(esc(x.title),esc(x.detail)+(x.mismatched.length?` · differs: ${esc(x.mismatched.join(', '))}`:'')+(x.missing.length&&x.state!=='missing'?` · missing: ${esc(x.missing.join(', '))}`:''),`<span class="${x.state==='verified'?'ok':x.state==='missing'&&x.required?'error':'muted'}">${word[x.state]}</span>`+btn('rt:'+x.id,x.state==='verified'?'Reinstall':'Download','download','',false,'',busy||!S.snap.root)+(x.id==='latewarp'?btn('rtlate','Import file','upload','link',false,'',busy||!S.snap.root):''),x.state==='verified'?'ok':x.required&&x.state==='missing'?'bad':'box')).join('')}
 <p class="sub">nvngx_latewarp.dll (Reflex 2 Frame Warp) can also be imported from your own copy: it must be NVIDIA-signed, and its SHA-256 is shown afterwards. d3d12SDKLayers.dll is installed by setup-runtime.cmd.</p></section>`
}

// ---------------------------------------------------------------- Releases
function releasesPanel(){
 const R=S.rel,p=S.relprog,busy=S.snap.running||S.snap.installing||S.relbusy||!S.snap.root;
 if(!R)return `<section class="panel"><div class="group"><h2>Funk releases</h2></div><div class="entry muted">Checking GitHub…</div></section>`;
 const cur=norm(R.installed);
 return `<section class="panel"><div class="group"><div><h2>Funk releases</h2><p class="sub">Installed: <b>${esc(R.installed||'unknown')}</b>${R.update?` · <span class="ok">${esc(R.update)} is available</span>`:''}. Saves and your settings are never touched.</p></div>${btn('relcheck','Check again','updates','link',false,'',S.relbusy)}</div>
 ${R.error?`<div class="entry muted">${esc(R.error)}</div>`:''}
 ${p?`<div class="entry"><div class="grow"><b>${esc(p.message)}</b>${bar(p.bytes,p.total,p.message)}</div><span class="sub">${p.total?mb(p.bytes)+' / '+mb(p.total):mb(p.bytes)}</span></div>`:''}
 ${R.list.slice(0,8).map((r,i)=>{
  const same=norm(r.tag)===cur,newer=R.update===r.tag;
  return row(esc(r.name||r.tag),`<code>${esc(r.tag)}</code>${r.prerelease?' · pre-release':''} · ${size(r.asset_size)}`,btn('relnotes:'+i,'Notes','arrow','link')+btn('relask:'+i+':'+(same?'repair':newer?'update':'install'),same?'Repair':newer?'Update':'Install','',newer?'primary':'',false,'',busy),'box',`<time>${r.published_at?date(Date.parse(r.published_at)):''}</time>`)
 }).join('')||(R.error?'':'<div class="entry muted">No releases published.</div>')}
 <div class="group"><h2>History</h2>${R.rollback?btn('rollask','Roll back the last change','clock','',false,'',busy):''}</div>
 ${R.history.entries.slice().reverse().slice(0,8).map(h=>row(esc(h.action+(h.rolled_back?' (rolled back)':'')),`${esc(h.from||'—')} → ${esc(h.to||'—')} · ${h.files} files`,'','clock',`<time>${esc(h.at)}</time>`)).join('')||'<div class="entry muted">No changes made by the launcher yet.</div>'}</section>`
}
function relAsk(i,action){
 const r=S.rel.list[i];
 modal(({install:'Install ',update:'Update to ',repair:'Repair '})[action]+r.tag+'?',`<p>The launcher downloads the release, checks it against its published SHA-256 and then replaces only the program files: <code>bin\\</code>, scripts and docs. Replaced files are backed up first and can be rolled back.</p><p>Your saves, <code>options.ini</code>, <code>controls.ini</code>, mods, cache and runtime libraries are not changed.</p>`,btn('reldo:'+i+':'+action,({install:'Install',update:'Update',repair:'Repair'})[action],'','primary'),'Cancel')
}

// ------------------------------------------------------- Launch & crash help
function progressBar(){
 const p=S.snap?.progress;if(!p)return'';
 const ratio=p.total?` · ${Math.min(100,Math.round(((p.done||0)/p.total)*100))}% (${(p.done||0).toLocaleString('en-GB')} / ${p.total.toLocaleString('en-GB')})`:'',fps=p.fps?` · ${Math.round(p.fps)} fps`:'';
 return `<div class="progress" aria-live="polite"><span class="sub">${esc(p.message)}${ratio}${fps}</span>${p.stage==='playing'?'':bar(p.done,p.total,p.message)}</div>`
}
function crashModal(d){
 const act={setup:['go:benchmarks','Open PC Setup','gpu'],runtimes:['go:updates','Runtime libraries','download'],preset:['preset:low_vram_8gb','Apply 8 GB Limited','layers'],support:['support','Export Support ZIP','download'],log:['log','View log','cmd']};
 const amd=d.amd?`<div class="notice">AMD compiler guard · ${esc(d.amd.faults)} fault${d.amd.faults===1?'':'s'}${d.amd.driver?' · driver '+esc(d.amd.driver):''}${d.amd.pipeline?`<br><code>pipeline=${esc(d.amd.pipeline)}</code>`:''}${d.amd.shaders?` <code>shaders=${esc(d.amd.shaders)}</code>`:''}</div>`:'';
 modal(d.title,`<p class="sub">Exit code <code>${esc(d.hex)}</code></p>${amd}${d.advice.map(a=>`<p>${esc(a)}</p>`).join('')}${d.log_hints.length?`<p class="sub">From the log</p><pre>${esc(d.log_hints.join('\n'))}</pre>`:''}`,d.actions.map(a=>act[a]?btn(act[a][0],act[a][1],act[a][2]):'').join(''));
 call('dismiss_exit')
}

// ------------------------------------------------------- Advanced settings
const folderKeys=['data_dir','cache_dir'];
function advancedRows(){
 const set=S.snap.settings,q=(S.q||'').toLowerCase();
 const hit=f=>!q||(f.name+' '+f.key+' '+f.hint+' '+f.note).toLowerCase().includes(q);
 const one=f=>{
  const lock=lockReason(f.key)||(set.engine_unknown.includes(f.key)?'This build\'s larp.exe does not know this setting. Update to a build that has it.':'');
  const sub=lock||f.hint+(f.key==='frame_warp'?' Needs nvngx_latewarp.dll under Runtime libraries.':'');
  return row(`<span title="${esc(f.note+' · '+f.file+'.ini / '+f.key+' · '+f.when)}">${esc(f.name)}</span>`,esc(sub),f.free?folderControl(f):control(f.key))
 };
 const part=(g,title,note,open)=>{
  const fs=set.fields.filter(f=>f.group===g&&hit(f));
  if(!fs.length)return'';
  return `<details class="fold" ${open||q?'open':''}><summary><b>${title}</b> <small>${fs.length}</small></summary><p class="sub">${note}</p><div class="settings">${fs.map(one).join('')}</div></details>`
 };
 return `<div class="tools"><input class="find" data-find type="search" placeholder="Search advanced settings" aria-label="Search advanced settings" value="${esc(S.q||'')}"></div>
 ${row('Close launcher when playing','Closes the launcher once the game has started, so its window uses no RAM or CPU while you play. Open it again afterwards for the last session’s FPS summary.',`<label class="switch"><input type="checkbox" role="switch" data-pref="close_on_play" aria-label="Close launcher when playing" ${S.snap.close_on_play?'checked':''}></label>`,'play')}
 ${row('Quick Play desktop shortcut','Put a “Funk 2 Quick Play” shortcut on the desktop that starts FUNK with your current settings.',btn('shortcut','Create shortcut','enter','',false,'',S.snap.running||!S.snap.root),'enter')}
 ${vodka(set.fields.filter(f=>vodkaKeys.includes(f.key)&&hit(f)),one)}
 <div class="settings">${set.fields.filter(f=>f.group===4&&!vodkaKeys.includes(f.key)&&hit(f)).map(one).join('')}</div>
 ${part(5,'Engine settings (the F10 menu)','The same options the in-game F10 menu offers, written to settings.ini. Default leaves the choice to the game.',false)}
 ${part(6,'Untested engine settings','Options the engine lists as untested or not read by the title. They may do nothing or misbehave.',false)}`
}
const vodkaKeys=['ultimate_edition','vice_city_pack','mfg_dll','shader_replace_dir','dlss_int8','dlss_sharpener','shader_prep','lazy_pipelines'];
const vodka=(fs,one)=>fs.length?`<div class="settings vodka"><h3>Editions, DLSS and shader preparation</h3>${fs.map(one).join('')}</div>`:'';
function folderControl(f){
 const v=S.snap.settings.values[f.key]??f.default,off=S.snap.running||!S.snap.root||S.snap.settings.unsupported.includes(f.key);
 return `<span class="folder"><code title="${esc(v)}">${esc(v)}</code>${btn((f.key==='mfg_dll'?'pickfile:':'pickfolder:')+f.key,'Browse','folder','',false,'',off)}${btn('setdefault:'+f.key,'Default','','link',false,'',off||v==='default')}</span>`
}
