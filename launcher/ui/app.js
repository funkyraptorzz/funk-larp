'use strict';
// Actions, keyboard, game events and the ribbon's on/off rule.
const $=s=>document.querySelector(s),view=$('#view'),dlg=$('dialog');
const invoke=(cmd,args)=>window.__TAURI__.core.invoke(cmd,args);
const reduced=matchMedia('(prefers-reduced-motion: reduce)');
let paused=false,noticeTimer;

function toast(text){clearTimeout(noticeTimer);$('#toast').textContent=text;$('#toast').hidden=false;noticeTimer=setTimeout(()=>$('#toast').hidden=true,4200)}
// Runs a command and shows its error; `ok` tells a success from a failure.
async function call(cmd,args){
 try{return{ok:true,value:await invoke(cmd,args)}}
 catch(e){toast(String(e));return{ok:false}}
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
 $('nav').innerHTML=screens.map((s,i)=>`<button data-do="go:${s}" aria-label="${labels[i]}" title="${labels[i]} (Alt+${i+1})" ${s===S.page?'aria-current="page"':''}>${icon(s==='home'?'play':s)}${labels[i]}</button>`).join('');
 $('#footlinks').innerHTML=btn('open:root','Open folder','folder','link',false,'Open folder')+btn('classic','Classic .cmd','cmd','link',false,'Classic .cmd mode')+btn('about','About','info','preview',false,'About and shortcuts');
 $('#build').innerHTML=`<button class="link mono" data-do="copybuild" title="Copy build folder name"><span class="buildname">${esc(S.snap.build)}</span>${icon('copy')}</button>`;
 $('#launchinfo').innerHTML=launchInfo();
 view.innerHTML=({home,settings,saves,benchmarks,updates})[S.page]();
 if(S.page==='settings'){
  const tabs=view.querySelector('.tabs'),active=tabs.querySelector('.active');
  tabs.scrollLeft=active.offsetLeft-tabs.offsetLeft-(tabs.clientWidth-active.offsetWidth)/2
 }
 if(was&&!hero.hidden)resize();
 if(focused)document.querySelector(`[data-key="${focused}"]`)?.focus({preventScroll:true});
 else if(focusAct&&!dlg.open)document.querySelector(`[data-do="${focusAct}"]`)?.focus({preventScroll:true});
 motion()
}

async function refresh(){
 const r=await call('snapshot');
 if(r.ok){S.snap=r.value;render()}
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
 if(page==='benchmarks'||page==='updates')await put('diag','diagnostics_report');
 if(page==='updates'){
  if(S.snap.root)await put('builds','local_builds');
  if(!S.releases||S.releases.error)await put('releases','check_updates')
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
 if(r.ok)toast('Launching. The console window shows progress.');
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
async function copyText(text){try{await navigator.clipboard.writeText(text);toast('Copied to clipboard')}catch{modal('Copy text','<pre>'+esc(text)+'</pre>')}}
function about(){
 modal('Funk Launcher '+(S.snap?.version||''),`<p>Starts FUNK through its own launch script, edits options.ini and settings.ini, and backs up saves before it changes them.</p>
 <div class="stack"><div class="spread">Play<kbd>Enter</kbd></div><div class="spread">Switch view<kbd>Alt + 1–5</kbd></div><div class="spread">Pause or resume motion<kbd>M</kbd></div><div class="spread">Shortcuts<kbd>?</kbd></div></div>`)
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
 case 'preset':change('apply_preset',{id:arg},'Preset applied');break;
 case 'open':call('open_folder',{which:arg});break;
 case 'backup':saveAction('backup_saves',{},id=>'Verified backup '+id);break;
 case 'askimport':modal('Copy '+arg+' saves into Funk?',`<p>The current Funk save set is backed up and verified first. Then the whole set, including settings.ini, is replaced by a copy from ${esc(arg)}.</p><p>The ${esc(arg)} folder is not changed.</p>`,btn('doimport:'+arg,'Back up & copy','copy','primary'),'Cancel');break;
 case 'doimport':saveAction('import_saves',{fork:arg},b=>b?'Copied into Funk · Previous set kept in backup '+b:'Copied into Funk');break;
 case 'askrestore':modal('Restore backup?',`<p>The current Funk save set is backed up first, then replaced by ${esc(arg)}. The backup you restore stays.</p>`,btn('dorestore:'+arg,'Back up & restore','copy','primary'),'Cancel');break;
 case 'dorestore':saveAction('restore_saves',{id:arg},b=>b?'Restored · Previous set kept in backup '+b:'Restored');break;
 case 'repair':runFile('setup-runtime.cmd','Setup is running in its own window.');break;
 case 'fixheap':runFile('fix-nvidia-crash.cmd','Follow the fix window, then choose Check again.');break;
 case 'recheck':S.check=null;render();recheck();break;
 case 'log':showLog();break;
 case 'support':{S.busy=true;render();const r=await call('export_support_zip');S.busy=false;render();if(r.ok)modal('Support ZIP created',`<p>Review it before sharing. File names and other details may remain.</p><pre>${esc(r.value)}</pre>`);break}
 case 'pickcmd':{const r=await call('choose_bench_command');if(r.ok&&r.value){S.cmd=null;load('benchmarks')}break}
 case 'pickkit':{const r=await call('choose_bench_kit');if(r.ok&&r.value){S.cmd=null;load('benchmarks')}break}
 case 'runbench':{const r=await call('run_benchmark',{path:S.cmd});if(r.ok)toast('Benchmark started in its own window.');break}
 case 'releases':S.releases=null;render();load('updates');break;
 case 'release':call('open_release',{url:S.releases.releases[Number(arg)].html_url});break;
 case 'use':{const r=await call('use_build',{path:S.builds[Number(arg)].path});if(r.ok){S.check=null;await refresh();recheck();load('updates');toast('Build switched · Saves stay where they are')}break}
 case 'classic':modal('Classic .cmd mode','<p>Run one of the install folder’s command files in its own console.</p>'+S.snap.commands.map((n,i)=>row('<code>'+esc(n)+'</code>','',btn('cmdfile:'+i,'Run','','link',false,'',S.snap.running))).join('')+(S.snap.commands.length?'':'<p>No .cmd files in the install folder.</p>'),btn('open:root','Open folder','folder'));break;
 case 'cmdfile':runFile(S.snap.commands[Number(arg)],'Started '+S.snap.commands[Number(arg)]);break;
 case 'size':{
  const v=$('#size').value.trim().toLowerCase().replace('×','x').replace(/\s/g,'');
  const r=await call('set_setting',{key:'resolution',value:v});
  if(r.ok){dlg.close();refresh()}else $('#invalid').textContent='Use a size from 1280x720 to 7680x4320, such as 3440x1440.';
  break}
 }
});
document.addEventListener('change',e=>{
 const key=e.target.dataset.key,value=e.target.value;if(!key)return;
 if(key==='resolution'&&value==='custom'){
  render();modal('Custom resolution',`<p>Enter width × height from 1280×720 to 7680×4320.</p><label>Output size<input id="size" value="${esc(S.snap.settings.values.resolution)}" maxlength="11"></label><p class="bad" role="alert" id="invalid"></p>`,btn('size','Apply','','primary'),'Cancel');$('#size').select();return
 }
 if(key==='cmd'){S.cmd=value;return}
 if(key==='console')change('set_console',{console:value});
 else if(key==='preset')value==='custom'?go('settings'):change('apply_preset',{id:value},'Preset applied');
 else change('set_setting',{key,value})
});
document.addEventListener('keydown',e=>{
 if(e.repeat)return;
 if(dlg.open){if(e.key==='Enter'&&e.target.id==='size'){e.preventDefault();dlg.querySelector('[data-do="size"]').click()}return}
 if(e.target.matches?.('input,select,textarea'))return;
 if(e.altKey&&/^[1-5]$/.test(e.key)){e.preventDefault();go(screens[+e.key-1]);return}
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
reduced.addEventListener('change',e=>{if(e.matches){paused=true;motion()}});

(async()=>{
 await window.__TAURI__.event.listen('game-state',async({payload})=>{
  if(S.snap){S.snap.running=payload.running;render()}
  await refresh();
  if(payload.exit_code!=null&&payload.exit_code!==0)modal('The game did not exit cleanly',`<p>Exit code ${esc(payload.exit_code)}. The log usually says why.</p>`,btn('log','View log','cmd','primary'));
  if(!payload.running&&S.page!=='home')load(S.page)
 });
 await window.__TAURI__.event.listen('checks-changed',async()=>{await refresh();recheck()});
 await refresh();
 if(!S.snap)return;
 paused=S.snap.motion_paused||reduced.matches;
 motion();
 recheck()
})();
