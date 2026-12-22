'use strict';
// Actions, keyboard, game events and the ribbon's on/off rule.
const $=s=>document.querySelector(s),view=$('#view'),dlg=$('dialog');
const invoke=(cmd,args)=>window.__TAURI__.core.invoke(cmd,args);
const reduced=matchMedia('(prefers-reduced-motion: reduce)');
const wordmark=$('.word');
// 'pending' until the first render, 'waiting' while the window settles on screen, then 'done'.
let wordIntro='pending';
let paused=false,noticeTimer,seen={page:null,tab:null};

wordmark.addEventListener('animationend',e=>{
 if(e.animationName==='word-sheen')wordmark.classList.remove('word-intro')
});
// The window is created hidden and shown from setup, so the first render can land
// before anything is on screen. Wait until the page is visible and two frames have
// been presented, then a short settle so the eye catches the window first.
function playWordIntro(){
 if(wordIntro!=='pending')return;
 wordIntro='waiting';
 const go=()=>{
  wordIntro='done';
  wordmark.classList.remove('word-pending');
  if(!hero.hidden&&!reduced.matches&&document.visibilityState==='visible')wordmark.classList.add('word-intro')
 };
 if(reduced.matches)return go();
 const settle=()=>requestAnimationFrame(()=>requestAnimationFrame(()=>setTimeout(go,220)));
 if(document.visibilityState==='visible')return settle();
 document.addEventListener('visibilitychange',function shown(){
  if(document.visibilityState!=='visible')return;
  document.removeEventListener('visibilitychange',shown);
  settle()
 })
}

function toast(text){clearTimeout(noticeTimer);$('#toast').textContent=text;$('#toast').hidden=false;noticeTimer=setTimeout(()=>$('#toast').hidden=true,4200)}
// Runs a command and shows its error; `ok` tells a success from a failure.
async function call(cmd,args){
 try{return{ok:true,value:await invoke(cmd,args)}}
 catch(e){toast(String(e));return{ok:false,error:String(e)}}
}
function modal(title,body,actions='',close='Close'){
 dlg.innerHTML=`<div class="spread"><h2 id="modalTitle">${esc(title)}</h2>${btn('close','Close','close','ghost',true)}</div>${body}<div class="tools">${btn('close',close)}${actions}</div>`;
 if(!dlg.open)dlg.showModal()
}

function motion(){
 const running=!!S.snap?.running;
 ribbon(!paused&&!running&&!document.hidden&&document.hasFocus()&&!hero.hidden);
 const label=running?'Motion is paused while the game runs':(paused?'Resume':'Pause')+' background motion (M)';
 $('.motion').innerHTML=btn('pause',label,paused||running?'play':'pause','ghost',true,'',running)
}
function render(){
 if(!S.snap)return;
 const was=hero.hidden,focused=document.activeElement?.dataset?.key,focusAct=document.activeElement?.dataset?.do;
 hero.hidden=S.page!=='home';
 playWordIntro();
 if(hero.hidden)wordmark.classList.remove('word-intro');
 $('nav').innerHTML=screens.map((s,i)=>`<button data-do="go:${s}" aria-label="${labels[i]}" title="${labels[i]} (Alt+${i+1})" ${s===S.page?'aria-current="page"':''}>${icon(s==='home'?'play':s)}${labels[i]}</button>`).join('');
 $('#footlinks').innerHTML=btn('open:root','Open folder','folder','link',false,'Open folder')+btn('classic','Classic .cmd','cmd','link',false,'Classic .cmd mode')+btn('about','About','info','preview',false,'About and shortcuts');
 $('#social').innerHTML=btn('link:discord','Discord','chat','link',false,'discord.gg/dvuUxj8F7')+btn('link:kofi','Ko-fi','heart','link',false,'ko-fi.com/funkyraptorz');
 $('#build').innerHTML=`<button class="link mono" data-do="copybuild" title="Copy build folder name"><span class="buildname">${esc(S.snap.build)}</span>${icon('copy')}</button>`;
 $('#launchinfo').innerHTML=launchInfo()+((S.snap.running||S.snap.preparing)?progressBar():'');
 view.innerHTML=({home,settings,controls,mods:modsView,saves,benchmarks,updates})[S.page]();
 // Indicators draw in only when the page or tab actually changed, not on every re-render.
 const moved=seen.page!==S.page;
 if(moved)$('nav [aria-current]')?.setAttribute('data-new','');
 if(S.page==='settings'){
  const tabs=view.querySelector('.tabs'),active=tabs.querySelector('.active');
  tabs.scrollLeft=active.offsetLeft-tabs.offsetLeft-(tabs.clientWidth-active.offsetWidth)/2;
  if(moved||seen.tab!==S.tab)active.setAttribute('data-new','')
 }
 seen={page:S.page,tab:S.tab};
 if(was&&!hero.hidden)resize();
 if(focused)document.querySelector(`[data-key="${focused}"]`)?.focus({preventScroll:true});
 else if(focusAct&&!dlg.open)document.querySelector(`[data-do="${focusAct}"]`)?.focus({preventScroll:true});
 motion()
}

async function refresh(){
 const r=await call('snapshot');
 if(r.ok){
  S.snap=r.value;render();
  if(r.value.migrated?.length)toast(`Reset to default (unsupported value, backup kept): ${r.value.migrated.join(', ')}`)
 }
}
let checking=null;
function recheck(){
 checking??=call('preflight_check').then(r=>{if(r.ok){S.check=r.value;render()}}).finally(()=>checking=null);
 return checking
}
// Data a view needs, fetched each time it is opened.
async function load(page){
 const put=async(key,cmd)=>{const r=await call(cmd);if(r.ok){S[key]=r.value;render()}};
 if(page==='saves'&&S.snap.root)await put('saves','scan_saves');
 if(page==='controls'&&S.snap.root)await put('controls','controls_state');
 if(page==='mods'&&S.snap.root){await put('mods','mods_list');await put('vise','vise_status')}
 if(page==='settings'&&S.snap.root)await put('rt','runtime_status');
 if(page==='benchmarks'||page==='updates')await put('diag','diagnostics_report');
 if(page==='benchmarks'&&S.snap.root)await put('pc','pc_checks');
 if(page==='updates'){
  if(S.snap.root){await put('builds','local_builds');await put('rt','runtime_status')}
  if(!S.rel||S.rel.error)await put('rel','release_check')
 }
}
function go(page){S.page=page;if(dlg.open)dlg.close();render();scrollTo(0,0);load(page)}

// A change to the files, then the state read back from them.
async function change(cmd,args,done){
 const r=await call(cmd,args);
 await refresh();
 if(r.ok&&done)toast(typeof done==='function'?done(r.value):done);
 return r
}
async function chooseFolder(cmd){
 const r=await call(cmd);
 if(r.ok&&r.value){S.check=null;S.saves=S.diag=S.builds=null;await refresh();recheck();load(S.page)}
}
async function play(){
 const s=S.snap;if(!s||s.running||S.busy)return;
 if(!s.root)return chooseFolder('choose_root');
 S.busy=true;render();
 await recheck();
 if(missingRequired().some(d=>d.path.startsWith('D3D12'))){
  S.busy=false;render();
  return modal('D3D12Core.dll missing','<p>Run setup-runtime.cmd before launch.</p>',btn('repair','Repair runtime','','primary'))
 }
 if(!s.game_ok){S.busy=false;render();return chooseFolder('choose_game_dir')}
 const r=await call('launch_game');
 S.busy=false;
 if(r.ok)toast(s.close_on_play?'Launching. The launcher closes once the game is up; open it again for the session summary.':'Launching. The console window shows progress.');
 await refresh()
}
async function runFile(name,message){
 const r=await call('run_command_file',{name});
 if(r.ok){if(dlg.open)dlg.close();toast(message)}
}
async function showIni(file){
 const r=await call('read_ini',{file});if(!r.ok)return;
 modal('Configuration',`<div class="tabs">${['options','settings'].map(n=>btn('ini:'+n,n+'.ini','',n===file?'active':'')).join('')}</div><pre>${esc(r.value||'; This file does not exist yet.')}</pre>`,btn('export:'+file,'Save a copy','download','primary'))
}
async function showLog(){
 const r=await call('diagnostics_report');if(!r.ok)return;
 S.diag=r.value;
 modal('play-funk.log',`<p>Last 200 lines. Profile names are redacted.</p><pre>${esc(r.value.log||'No log yet. It is written when the game is launched.')}</pre>`,btn('open:logs','Open log folder','folder'))
}
// Save operations: one at a time, then a fresh scan.
async function saveAction(cmd,args,done){
 if(dlg.open)dlg.close();
 S.busy=true;render();
 const r=await call(cmd,args);
 S.busy=false;
 await refresh();await load('saves');
 if(r.ok)toast(done(r.value))
}
// A runtime download failed: say why, and offer the verified import of a file the user fetched.
function rtFailed(id,error){
 const late=id==='latewarp';
 modal('Download failed',`<p>${esc(error||'The download did not complete.')}</p><p>Download it from the publisher yourself, then import it here. ${late?'The file must be signed by NVIDIA; its signature is checked before it is placed in bin\\dlss\\.':'It is checked against the same pinned SHA-256 before anything is placed in bin\\.'}</p>`,btn('rt:'+id,'Try again','updates')+btn(late?'rtlate':'rtimport:'+id,'Import file','upload','primary'))
}
async function copyText(text){try{await navigator.clipboard.writeText(text);toast('Copied to clipboard')}catch{modal('Copy text','<pre>'+esc(text)+'</pre>')}}
function about(){
 modal('Funk 2 '+(S.snap?.version||''),`<p>Starts FUNK through its own launch script, edits options.ini and settings.ini, and backs up saves before it changes them.</p>
 <div class="stack"><div class="spread">Play<kbd>Enter</kbd></div><div class="spread">Switch view<kbd>Alt + 1–7</kbd></div><div class="spread">Pause or resume motion<kbd>M</kbd></div><div class="spread">Shortcuts<kbd>?</kbd></div></div>`)
}

document.addEventListener('click',async e=>{
 const target=e.target.closest('[data-do]');if(!target)return;
 const at=target.dataset.do.indexOf(':');
 const act=at<0?target.dataset.do:target.dataset.do.slice(0,at),arg=at<0?'':target.dataset.do.slice(at+1);
 switch(act){
 case 'go':go(arg);break;
 case 'close':dlg.close();break;
 case 'pause':paused=!paused;motion();call('set_motion_paused',{paused});break;
 case 'about':about();break;
 case 'dismisssession':S.snap.last_session=null;render();call('dismiss_session');break;
 case 'play':play();break;
 case 'root':chooseFolder('choose_root');break;
 case 'game':chooseFolder('choose_game_dir');break;
 case 'copybuild':copyText(S.snap.build);break;
 case 'tab':S.tab=Number(arg);render();break;
 case 'undo':change('undo_settings',{},'Last change undone');break;
 case 'import':{const r=await change('import_ini',{});if(r.ok&&r.value)toast(r.value);break}
 case 'ini':showIni(arg);break;
 case 'export':{const r=await call('export_ini',{file:arg});if(r.ok&&r.value)toast('Saved '+r.value);break}
 case 'defaults':modal('Reset settings?','<p>Return every setting shown in the five groups to its default. Comments and other keys stay, and both files are backed up.</p>',btn('setdefaults','Reset settings','','primary'),'Cancel');break;
 case 'setdefaults':dlg.close();change('reset_settings',{},'Settings reset');break;
 case 'mode':{const [key,value]=arg.split(':');if((S.snap.settings.values[key]??fieldOf(key)?.default)!==value)change('set_setting',{key,value});break}
 case 'preset':change('apply_preset',{id:arg},'Preset applied');break;
 case 'profile':change('apply_graphics_profile',{id:arg},v=>v&&v.length?`Profile applied · skipped on this build: ${v.join(', ')}`:'Profile applied');break;
 case 'shortcut':{
  S.busy=true;render();
  const r=await call('create_quick_play_shortcut');
  S.busy=false;render();
  if(r.ok)modal('Quick Play shortcut ready',`<p>A desktop shortcut was created:</p><pre>${esc(r.value)}</pre><p>It starts FUNK directly with your current settings.</p>`);
  break}
 case 'open':call('open_folder',{which:arg});break;
 case 'backup':saveAction('backup_saves',{},id=>'Verified backup '+id);break;
 case 'askimport':modal('Copy '+arg+' saves into Funk?',`<p>The current Funk save set is backed up and verified first. Then the whole set, including settings.ini, is replaced by a copy from ${esc(arg)}.</p><p>The ${esc(arg)} folder is not changed.</p>`,btn('doimport:'+arg,'Back up & copy','copy','primary'),'Cancel');break;
 case 'doimport':saveAction('import_saves',{fork:arg},b=>b?'Copied into Funk · Previous set kept in backup '+b:'Copied into Funk');break;
 case 'askrestore':modal('Restore backup?',`<p>The current Funk save set is backed up first, then replaced by ${esc(arg)}. The backup you restore stays.</p>`,btn('dorestore:'+arg,'Back up & restore','copy','primary'),'Cancel');break;
 case 'dorestore':saveAction('restore_saves',{id:arg},b=>b?'Restored · Previous set kept in backup '+b:'Restored');break;
 case 'repair':runFile('setup-runtime.cmd','Setup is running in its own window.');break;
 case 'fixheap':runFile('fix-nvidia-crash.cmd','Follow the fix window, then choose Check again.');break;
 case 'bind':capture(arg,'replace');break;
 case 'bindadd':capture(arg,'add');break;
 case 'bindclear':bindWrite(arg,'none');break;
 case 'bindreset':{const b=S.controls.binds.find(x=>x.key===arg);bindWrite(arg,S.controls.profile==='classic'?b.classic:b.modern);break}
 case 'ctlpreset':{const r=await call('controls_preset',{id:arg});if(r.ok){S.controls=r.value;render();toast(arg[0].toUpperCase()+arg.slice(1)+' layout applied · Backup kept')}break}
 case 'modfolder':call('open_mods_folder');break;
 case 'viseask':viseAsk();break;
 case 'visedo':viseRun('vise_install','VISE installed');break;
 case 'viseunask':modal('Uninstall VISE?','<p>Removes the VISE files this launcher placed that are still unchanged. Your vise.ini, plugin settings, scripts, mods and any file you changed stay. A previous xinput1_4.dll kept as .pre-vise.bak is put back.</p>',btn('viseundo','Uninstall','close','primary'),'Cancel');break;
 case 'viseundo':viseRun('vise_uninstall','VISE removed');break;
 case 'modinstall':{const r=await call('mod_install');if(r.ok&&r.value){S.mods=r.value;render();toast('Mod added, turned off · Turn it on when you trust it')}break}
 case 'modtoggle':{const x=S.mods.mods[Number(arg)],r=await call('mod_toggle',{path:x.path,enabled:!x.enabled});if(r.ok){S.mods=r.value;render()}break}
 case 'modask':{const x=S.mods.mods[Number(arg)];modal('Remove '+x.name+'?','<p>The file moves to a <code>.removed</code> folder beside it. Nothing is deleted.</p>',btn('modremove:'+arg,'Remove','close','primary'),'Cancel');break}
 case 'modremove':{const x=S.mods.mods[Number(arg)];dlg.close();const r=await call('mod_remove',{path:x.path});if(r.ok){S.mods=r.value;render();toast('Removed '+x.name)}break}
 case 'pcrefresh':S.pc=null;render();load('benchmarks');break;
 case 'pcask':askFix(arg);break;
 case 'pcfix':{dlg.close();S.busy=true;render();const r=await call('pc_fix',{id:arg});S.busy=false;if(r.ok)toast(r.value||'Done');S.check=null;await refresh();recheck();S.pc=null;load('benchmarks');break}
 case 'rt':case 'rtall':{if(dlg.open)dlg.close();S.rbusy=true;S.rprog={message:'Starting',bytes:0};render();const r=await call('runtime_install',{id:act==='rt'?arg:null});S.rbusy=false;S.rprog=null;if(r.ok){S.rt=r.value;toast('Runtime libraries verified')}else if(act==='rt')rtFailed(arg,r.error);S.check=null;await refresh();recheck();break}
 case 'rtimport':{if(dlg.open)dlg.close();S.rbusy=true;render();const r=await call('runtime_import',{id:arg});S.rbusy=false;if(r.ok&&r.value){S.rt=r.value;toast('Imported · SHA-256 verified')}S.check=null;await refresh();recheck();break}
 case 'copyprint':copyText(S.diag?.fingerprint||'');break;
 case 'rtlate':{const r=await call('runtime_import_latewarp');if(r.ok&&r.value){modal('nvngx_latewarp.dll imported',`<p>NVIDIA-signed file placed in bin\\dlss\\. SHA-256:</p><pre>${esc(r.value)}</pre>`);load('updates')}break}
 case 'relcheck':S.rel=null;render();load('updates');break;
 case 'relnotes':{const r=S.rel.list[Number(arg)];modal(r.name||r.tag,`<pre>${esc(r.notes||'No notes.')}</pre>`,btn('release:'+arg,'Open page','arrow'));break}
 case 'relask':{const [i,a]=arg.split(':');relAsk(Number(i),a);break}
 case 'reldo':{const [i,a]=arg.split(':');dlg.close();S.relbusy=true;S.relprog={message:'Starting',bytes:0};render();const r=await call('release_install',{tag:S.rel.list[Number(i)].tag,action:a});S.relbusy=false;S.relprog=null;if(r.ok){S.rel=r.value;toast('Done · Your saves and settings were not touched')}S.check=null;await refresh();recheck();break}
 case 'rollask':modal('Roll back?','<p>Puts back the files the last change replaced and removes the ones it added. Your saves and settings are not touched.</p>',btn('rolldo','Roll back','clock','primary'),'Cancel');break;
 case 'rolldo':{dlg.close();S.relbusy=true;render();const r=await call('release_rollback');S.relbusy=false;if(r.ok){S.rel=r.value;toast('Rolled back')}await refresh();recheck();break}
 case 'pickfolder':{const r=await call('choose_setting_folder',{key:arg});if(r.ok&&r.value)refresh();break}
 case 'setdefault':change('set_setting',{key:arg,value:'default'});break;
 case 'recheck':S.check=null;render();recheck();break;
 case 'log':showLog();break;
 case 'support':{S.busy=true;render();const r=await call('export_support_zip');S.busy=false;render();if(r.ok)modal('Support ZIP created',`<p>Review it before sharing. File names and other details may remain.</p><pre>${esc(r.value)}</pre>`);break}
 case 'pickcmd':{const r=await call('choose_bench_command');if(r.ok&&r.value){S.cmd=null;load('benchmarks')}break}
 case 'pickkit':{const r=await call('choose_bench_kit');if(r.ok&&r.value){S.cmd=null;load('benchmarks')}break}
 case 'runbench':{const r=await call('run_benchmark',{path:S.cmd});if(r.ok)toast('Benchmark started in its own window.');break}
 case 'releases':S.releases=null;render();load('updates');break;
 case 'release':call('open_release',{url:(S.rel?.list||[])[Number(arg)]?.html_url});break;
 case 'use':{const r=await call('use_build',{path:S.builds[Number(arg)].path});if(r.ok){S.check=null;await refresh();recheck();load('updates');toast('Build switched · Saves stay where they are')}break}
 case 'classic':modal('Classic .cmd mode','<p>Run one of the install folder’s command files in its own console.</p>'+S.snap.commands.map((n,i)=>row('<code>'+esc(n)+'</code>','',btn('cmdfile:'+i,'Run','','link',false,'',S.snap.running))).join('')+(S.snap.commands.length?'':'<p>No .cmd files in the install folder.</p>'),btn('open:root','Open folder','folder'));break;
 case 'cmdfile':runFile(S.snap.commands[Number(arg)],'Started '+S.snap.commands[Number(arg)]);break;
 default:await passportAction(act,arg);break;
 case 'size':{
  const v=$('#size').value.trim().toLowerCase().replace('×','x').replace(/\s/g,'');
  const r=await call('set_setting',{key:'resolution',value:v});
  if(r.ok){dlg.close();refresh()}else $('#invalid').textContent='Use a size from 1280x720 to 7680x4320, such as 3440x1440.';
  break}
 }
});
document.addEventListener('input',e=>{
 if(!('find' in e.target.dataset))return;
 S.q=e.target.value;const at=e.target.selectionStart;render();
 const f=document.querySelector('[data-find]');f?.focus();f?.setSelectionRange(at,at)
});
document.addEventListener('change',e=>{
 if(e.target.dataset.pref==='close_on_play'){
  const on=e.target.checked;
  return void change('set_close_on_play',{on},on?'The launcher closes once the game has started':'The launcher stays open while you play')
 }
 if(e.target.dataset.ctl){
  const o=S.controls.options.find(x=>x.key===e.target.dataset.ctl),v=Number(e.target.value);
  if(!Number.isFinite(v)||v<o.min||v>o.max){toast(`${o.label}: use ${o.min} to ${o.max}`);e.target.value=o.value;return}
  return void bindWrite(o.key,String(v))
 }
 const key=e.target.dataset.key,value=e.target.value;if(!key)return;
 if(e.target.type==='checkbox')return void change('set_setting',{key,value:e.target.checked?'on':'off'});
 if(key==='resolution'&&value==='custom'){
  render();modal('Custom resolution',`<p>Enter width × height from 1280×720 to 7680×4320.</p><label>Output size<input id="size" value="${esc(S.snap.settings.values.resolution)}" maxlength="11"></label><p class="bad" role="alert" id="invalid"></p>`,btn('size','Apply','','primary'),'Cancel');$('#size').select();return
 }
 if(key.startsWith('lens'))return void lensChange(key,value);
 if(key==='cmd'){S.cmd=value;return}
 if(key.startsWith('ctl:'))return void bindWrite(key.slice(4),value);
 if(key==='console')change('set_console',{console:value},`${pretty(value)} saved to menu_style.ini · F10 shows the same choice`);
 else if(key==='preset')value==='custom'?go('settings'):change('apply_preset',{id:value},'Preset applied');
 else change('set_setting',{key,value})
});
document.addEventListener('keydown',e=>{
 if(cap.key&&dlg.open){
  if(e.key==='Escape')return;
  e.preventDefault();e.stopPropagation();
  if(!e.repeat)takeBinding(tokenOf(e));
  return
 }
 if(e.repeat)return;
 if(dlg.open){if(e.key==='Enter'&&e.target.id==='size'){e.preventDefault();dlg.querySelector('[data-do="size"]').click()}return}
 if(e.target.matches?.('input,select,textarea'))return;
 if(e.altKey&&/^[1-7]$/.test(e.key)){e.preventDefault();go(screens[+e.key-1]);return}
 if(e.ctrlKey||e.altKey||e.metaKey)return;
 if(e.key==='?')about();
 if(e.key==='Enter'&&S.page==='home'&&!e.target.closest?.('button')){e.preventDefault();play()}
 if(e.key.toLowerCase()==='m'&&!hero.hidden)$('[data-do="pause"]')?.click()
});

new ResizeObserver(resize).observe(hero);
window.addEventListener('blur',()=>ribbon(false));
// Files may have changed while the window was away (F10, a text editor, a fix).
let lastFocus=0;
window.addEventListener('focus',async()=>{
 motion();
 if(!S.snap||dlg.open||Date.now()-lastFocus<1500)return;
 lastFocus=Date.now();
 const r=await call('snapshot');
 if(r.ok&&JSON.stringify(r.value)!==JSON.stringify(S.snap)){S.snap=r.value;render()}
});
document.addEventListener('visibilitychange',motion);
reduced.addEventListener('change',e=>{
 if(e.matches){wordmark.classList.remove('word-intro');paused=true;motion()}
});

(async()=>{
 await window.__TAURI__.event.listen('game-state',async({payload})=>{
  if(S.snap){S.snap.running=payload.running;render()}
  await refresh();
  if(payload.exit_code!=null&&S.snap?.last_exit)crashModal(S.snap.last_exit);
  if(!payload.running&&S.page!=='home')load(S.page)
 });
 const on=(n,f)=>window.__TAURI__.event.listen(n,({payload})=>f(payload));
 await on('launch-progress',p=>{if(S.snap?.running||S.snap?.preparing){S.snap.progress=p;$('#launchinfo').innerHTML=launchInfo()+progressBar()}});
 await on('runtime-progress',p=>{S.rprog=p;if(S.page==='updates')render()});
 await on('release-progress',p=>{S.relprog=p;if(S.page==='updates')render()});
 await on('vise-progress',p=>{S.viseprog=p;if(S.page==='mods')render()});
 await window.__TAURI__.event.listen('session-summary',()=>refresh());
 await window.__TAURI__.event.listen('checks-changed',async()=>{await refresh();recheck()});
 await on('prepare-state',p=>{
  const title={done:'Shaders prepared',failed:'Prepare Shaders failed',incomplete:'Prepare Shaders incomplete',stopped:'Prepare Shaders stopped'}[p.outcome]||'Prepare Shaders';
  if(p.outcome==='done')toast(p.message);
  else modal(title,`<p>${esc(p.message)}</p>${p.exit_code!=null?`<p class="sub">Exit code <code>${esc(p.exit_code)}</code></p>`:''}`,(p.outcome==='incomplete'?btn('prepare','Run again','layers','primary'):'')+btn('open:logs','Open log folder','folder'))
 });
 await refresh();
 if(!S.snap){
  wordIntro='done';
  wordmark.classList.remove('word-pending');
  return
 }
 paused=S.snap.motion_paused||reduced.matches;
 motion();
 recheck();
 const q=await call('take_quick_play');
 if(q.ok&&q.value)await play()
})();
