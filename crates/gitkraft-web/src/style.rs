//! The stylesheet. Colours come from the theme as CSS custom properties.

/// `/style.css`.
pub const CSS: &str = r#"
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--text);font:14px/1.45 ui-sans-serif,system-ui,-apple-system,"Segoe UI",sans-serif;font-family:var(--dodai-font-body,ui-sans-serif,system-ui,-apple-system,"Segoe UI",sans-serif)}
html{background:var(--bg)}body{background-image:var(--gk-mesh,none);background-attachment:fixed;background-size:100% 100%;min-height:100vh}
a{color:var(--accent);text-decoration:none}a:hover{text-decoration:underline}
header.top{background:color-mix(in srgb,var(--surface) var(--gk-surf,100%),transparent);border-bottom:1px solid var(--border);padding:0 16px;display:flex;gap:4px;align-items:center;position:sticky;top:0;z-index:5}
header.top .brand{font-weight:700;margin-right:12px;color:var(--accent)}
nav{flex:1 1 auto;min-width:0;display:flex;flex-wrap:nowrap;overflow-x:auto;scrollbar-width:none}nav::-webkit-scrollbar{display:none}
nav a{display:inline-block;padding:10px 10px;white-space:nowrap;color:var(--text2);border-bottom:2px solid transparent;text-transform:var(--upper,none);letter-spacing:var(--dodai-tracking,normal)}
nav a.on{color:var(--text);border-bottom-color:var(--accent)}
nav a.bell{margin-left:auto}
main{max-width:1180px;margin:0 auto;padding:18px 16px 60px}
h1{font-size:20px;margin:0 0 4px;font-family:var(--dodai-font-display,inherit);text-transform:var(--upper,none);letter-spacing:var(--dodai-tracking,normal)}h2{font-size:15px;margin:18px 0 8px;color:var(--text2);text-transform:var(--upper,none);letter-spacing:var(--dodai-tracking,normal)}
.dim,.meta{color:var(--muted)}.small{font-size:12px}
table{width:100%;border-collapse:collapse}
td,th{padding:7px 8px;border-bottom:1px solid var(--border);text-align:left;vertical-align:top}
tr:hover td{background:var(--sel)}
.mark{width:1.4em;text-align:center}.ok{color:var(--ok)}.err{color:var(--err)}.warn{color:var(--warn)}.mu{color:var(--muted)}.acc{color:var(--accent)}
.scope{display:flex;gap:6px;flex-wrap:wrap;margin:0 0 10px}.scope a{padding:2px 10px;border:1px solid var(--border);border-radius:999px;font-size:12px;color:var(--text2);text-decoration:none}.scope a.on{background:var(--sel);color:var(--accent);border-color:var(--accent)}.scope:empty{display:none}
.badge{display:inline-block;padding:1px 8px;border-radius:999px;border:1px solid var(--border);font-size:12px;color:var(--text2)}
.badge.open{color:var(--ok);border-color:var(--ok)}.badge.merged{color:var(--accent);border-color:var(--accent)}.badge.closed{color:var(--err);border-color:var(--err)}
.panel{background:color-mix(in srgb,var(--surface) var(--gk-surf,100%),transparent);border:var(--bw,1px) solid var(--border);border-radius:var(--r,8px);box-shadow:var(--hard,none);clip-path:var(--dodai-clip-sm,none);padding:12px 14px;margin:12px 0}
.bar{display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin:10px 0}
button,.btn{font:inherit;background:var(--surface);color:var(--text);border:var(--bw,1px) solid var(--border);border-radius:var(--r,6px);box-shadow:var(--hard,none);clip-path:var(--dodai-clip-sm,none);padding:5px 12px;cursor:pointer;text-transform:var(--upper,none);letter-spacing:var(--dodai-tracking,normal)}
button:hover,.btn:hover{border-color:var(--accent);filter:var(--dodai-glow-filter,none)}
button:active,.btn:active{transform:translate(1px,1px)}
button+button,.btn+.btn,button+.btn,.btn+button{margin-left:8px}
.bar button+button,.bar .btn+.btn{margin-left:0}button.primary{background:var(--accent);color:var(--bg);border-color:var(--accent)}button.danger{color:var(--err)}
textarea{width:100%;min-height:80px;background:var(--bg);color:var(--text);border:var(--bw,1px) solid var(--border);border-radius:var(--r,6px);padding:8px;font:inherit}
pre{margin:0;white-space:pre-wrap;word-break:break-word;font:12px/1.5 ui-monospace,Menlo,Consolas,monospace;font-family:var(--dodai-font-mono,ui-monospace,Menlo,Consolas,monospace)}
.diff{background:color-mix(in srgb,var(--surface) var(--gk-surf,100%),transparent);border:var(--bw,1px) solid var(--border);border-radius:min(var(--r,6px),10px);overflow:auto}
.diff div{padding:0 10px;white-space:pre;font:12px/1.5 ui-monospace,Menlo,Consolas,monospace}
.diff .add{color:var(--add)}.diff .del{color:var(--del)}.diff .hunk{color:var(--hunk)}.diff .ctx{color:var(--muted)}
.log{background:color-mix(in srgb,var(--surface) var(--gk-surf,100%),transparent);border:var(--bw,1px) solid var(--border);border-radius:min(var(--r,6px),10px);padding:8px 0;overflow:auto}
.log .ln{display:block;padding:0 10px;content-visibility:auto;contain-intrinsic-size:auto 1.4em}.log .ln a{color:var(--muted);display:inline-block;min-width:4ch;margin-right:1.2ch;text-align:right}
.log .ln.err{color:var(--err)}.log .ln.warn{color:var(--warn)}.log .ln.cmd{color:var(--accent)}.log .ln:target,.log .ln.hit{background:var(--sel)}.log .ln.cur{outline:var(--bw,1px) solid var(--accent)}
.log details{margin-left:1.5ch}.log summary{cursor:pointer;color:var(--text);font-weight:600}
.tabs a{margin-right:14px;color:var(--text2)}.tabs a.on{color:var(--text);font-weight:600}
.reply{margin-left:28px}
.comment{border-left:3px solid var(--border);padding:4px 12px;margin:10px 0}.comment b{color:var(--accent)}
img.shot{max-width:100%;border:1px solid var(--border);border-radius:6px;margin:6px 0}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:10px}
.stat{background:var(--surface);border:var(--bw,1px) solid var(--border);border-radius:var(--r,8px);box-shadow:var(--hard,none);clip-path:var(--dodai-clip-sm,none);padding:10px 12px}.stat b{display:block;font-size:22px}
svg .l0{fill:color-mix(in srgb,var(--text) 12%,var(--bg))}svg .l1{fill:color-mix(in srgb,var(--accent) 30%,var(--bg))}svg .l2{fill:color-mix(in srgb,var(--accent) 55%,var(--bg))}svg .l3{fill:color-mix(in srgb,var(--accent) 80%,var(--bg))}svg .l4{fill:var(--accent)}
svg rect.day{cursor:pointer;outline:none}svg rect.day:hover,svg rect.day:focus{stroke:var(--text);stroke-width:1.5}svg rect.day.sel{stroke:var(--accent);stroke-width:2}
#day h3{margin:10px 0 4px;font-size:14px}#day ul{margin:0;padding-left:18px}#day li{margin:2px 0}#day .repo{color:var(--muted)}
svg .lbl{font:10px sans-serif;fill:var(--muted)}svg.heat{max-width:100%;height:auto}
#gk-pal{position:fixed;inset:0;background:rgba(0,0,0,.45);display:flex;justify-content:center;align-items:flex-start;padding-top:12vh;z-index:50}
#gk-pal[hidden]{display:none}
#gk-pal .box{width:min(640px,92vw);background:var(--surface);border:1px solid var(--border);border-radius:10px;overflow:hidden;box-shadow:0 12px 40px rgba(0,0,0,.4)}
#gk-pal input{width:100%;border:0;border-bottom:1px solid var(--border);background:var(--bg);color:var(--text);padding:12px 14px;font:inherit;outline:none}
#gk-pal ul{list-style:none;margin:0;padding:4px 0;max-height:50vh;overflow:auto}
#gk-pal li{padding:6px 14px;cursor:pointer;display:flex;justify-content:space-between;gap:12px}
#gk-pal li.on{background:var(--sel)}#gk-pal li small{color:var(--muted)}#gk-pal li.danger{color:var(--err)}
#gk-pal .none{padding:10px 14px;color:var(--muted)}
button.pal-hint{margin-left:8px;font-size:12px;color:var(--muted)}
input:not([type=checkbox]):not([type=radio]):not([type=hidden]),select{background:var(--bg);color:var(--text);border:var(--bw,1px) solid var(--border);border-radius:var(--r,6px);padding:5px 8px;font:inherit}
input:focus,select:focus,textarea:focus{outline:2px solid var(--accent);outline-offset:1px}
select.gk-theme{margin-left:8px;font:inherit;font-size:12px;background:var(--surface);color:var(--text);border:var(--bw,1px) solid var(--border);border-radius:var(--r,6px);padding:3px 6px;max-width:170px}
nav a.bell{margin-left:0}
svg.g{display:block}svg.g line,svg.g path{fill:none;stroke-width:2}
svg.g .e0{stroke:var(--accent)}svg.g .n0{fill:var(--accent)}
svg.g .e1{stroke:#e5a50a}svg.g .n1{fill:#e5a50a}svg.g .e2{stroke:#2ec27e}svg.g .n2{fill:#2ec27e}svg.g .e3{stroke:#c061cb}svg.g .n3{fill:#c061cb}
svg.g .e4{stroke:#e66100}svg.g .n4{fill:#e66100}svg.g .e5{stroke:#33b2c9}svg.g .n5{fill:#33b2c9}svg.g .e6{stroke:#ed333b}svg.g .n6{fill:#ed333b}svg.g .e7{stroke:#7a8fb5}svg.g .n7{fill:#7a8fb5}
table.blame td{padding:0 8px;vertical-align:top;white-space:nowrap}table.blame td pre{margin:0;font:12px/18px var(--mono,ui-monospace,monospace)}table.blame tr.run td{border-top:1px solid var(--border)}table.commits td{padding:0 8px;vertical-align:middle;height:26px}table.commits td.gcell{padding:0 4px 0 0;width:1%}table.commits tr.sel td{background:var(--sel)}
.ref{display:inline-block;padding:0 6px;margin-left:4px;border:1px solid var(--border);border-radius:999px;font-size:11px;color:var(--text2)}
.ref.head{color:var(--accent);border-color:var(--accent)}.ref.local{color:var(--ok);border-color:var(--ok)}.ref.remote{color:var(--warn);border-color:var(--warn)}
.head{display:flex;align-items:baseline;gap:10px;flex-wrap:wrap;margin-bottom:6px}.head h1{margin:0}.grow{flex:1 1 auto}
.head .btn.primary{background:var(--accent);color:var(--bg);border-color:var(--accent)}
.chip{display:inline-block;padding:0 8px;margin-left:6px;border-radius:999px;font-size:11px;line-height:18px;color:var(--text);border:1px solid var(--c,var(--border));background:color-mix(in srgb,var(--c,var(--border)) 22%,transparent);vertical-align:1px}
.fact{display:inline-block;margin-left:8px;font-size:12px;color:var(--muted);white-space:nowrap}
input.filter{width:100%;margin:4px 0 8px;padding:8px 12px}
table.list tr.item.sel td{background:var(--sel)}table.list tr.item.sel td:first-child{box-shadow:inset 3px 0 var(--accent)}
table.list a.title{font-weight:600}
.gk-chip{position:fixed;right:12px;bottom:10px;z-index:30;background:transparent;border:0;color:var(--muted,#888);font-size:12px;cursor:pointer;padding:2px 6px}.gk-chip:hover{color:var(--fg)}
.gk-sheet{position:fixed;right:12px;bottom:36px;z-index:40;width:340px;height:300px;display:flex;flex-direction:column;gap:6px;padding:10px;background:var(--surface);border:1px solid var(--border);border-radius:var(--r,8px);box-shadow:0 8px 28px #0006;transition:height .15s}.gk-sheet[hidden]{display:none}.gk-sheet.tall{height:calc(100vh - 56px)}
.gk-sh-head{display:flex;gap:6px;align-items:center}.gk-sh-head .meta{margin-left:auto}.gk-sh-list{overflow:auto;flex:1}.gk-row{padding:2px 4px;font-size:13px}.gk-row.remote{display:none;color:var(--muted,#888)}.gk-sheet.tall .gk-row.remote{display:block}.gk-row .mark{color:var(--ok,#4c4)}button.link{background:none;border:0;padding:0;color:inherit;cursor:pointer;text-align:left}button.link:hover{text-decoration:underline}
.form{display:grid;gap:12px;max-width:820px}.form label{display:grid;gap:4px;color:var(--text2);font-size:13px}
.form input[type=text],.form select{width:100%;padding:8px 10px}.form textarea{min-height:220px;font-family:var(--dodai-font-mono,ui-monospace,monospace)}
.form .row2{display:grid;grid-template-columns:1fr 1fr;gap:12px}
.md{line-height:1.6}.md h3,.md h4,.md h5,.md h6{margin:14px 0 6px}.md p{margin:8px 0}.md ul,.md ol{margin:6px 0 6px 22px;padding:0}
.md code{font:12px ui-monospace,Menlo,monospace;background:var(--sel);padding:1px 5px;border-radius:4px}
.md pre.code{background:var(--bg);border:1px solid var(--border);border-radius:8px;padding:10px 12px;margin:8px 0;overflow:auto}
.md blockquote{margin:8px 0;padding:0 12px;border-left:3px solid var(--border);color:var(--text2)}.md hr{border:0;border-top:1px solid var(--border)}
.review{display:inline-flex;gap:6px;align-items:center;margin:2px 10px 2px 0}
.mergebox{display:flex;gap:12px;align-items:center;flex-wrap:wrap}.mergebox .why{flex:1 1 220px}
details.more{display:inline-block}details.more>summary{list-style:none;cursor:pointer;display:inline-block;padding:5px 12px;border:var(--bw,1px) solid var(--border);border-radius:var(--r,6px);background:var(--surface)}
details.more[open]>summary{border-color:var(--accent)}details.more .pop{display:flex;gap:8px;flex-wrap:wrap;margin-top:8px}
@media(max-width:720px){main{padding:12px 10px 40px}header.top{padding:0 8px}nav a{padding:8px 6px}.form .row2{grid-template-columns:1fr}.head .btn{flex:1 1 auto;text-align:center}}
.files{margin-top:8px}.filelist{display:flex;flex-wrap:wrap;gap:6px 14px;margin:8px 0;font-size:12px}
details.file{margin:10px 0;border:var(--bw,1px) solid var(--border);border-radius:min(var(--r,6px),10px);background:color-mix(in srgb,var(--surface) var(--gk-surf,100%),transparent)}
details.file>summary{cursor:pointer;padding:8px 12px;font:600 13px ui-monospace,Menlo,monospace;position:sticky;top:42px;background:var(--surface);border-radius:inherit;z-index:2}
.fstat b{font-weight:600}.fstat .a{color:var(--add)}.fstat .d{color:var(--del)}.fthreads{color:var(--accent);font-size:12px}
details.file .diff{border:0;border-radius:0;border-top:1px solid var(--border)}
.diff .dl{display:flex;position:relative;padding:0}.diff .dl .no{flex:0 0 52px;text-align:right;padding-right:10px;color:var(--muted);user-select:none;opacity:.7}
.diff .dl .tx{flex:1 1 auto;padding-left:6px}.diff .dl.add{background:color-mix(in srgb,var(--add) 10%,transparent)}.diff .dl.del{background:color-mix(in srgb,var(--del) 10%,transparent)}
.diff .dl .plus{position:absolute;left:24px;top:1px;width:20px;height:20px;line-height:16px;padding:0;border-radius:4px;background:var(--accent);color:var(--bg);border:0;font-weight:700;cursor:pointer;opacity:0}
.diff .dl:hover .plus,.diff .dl .plus:focus{opacity:1}
.thread,.composer,.pcard{margin:6px 12px 8px 60px;padding:8px 12px;border:var(--bw,1px) solid var(--border);border-radius:8px;background:var(--bg);white-space:normal;font:14px/1.45 var(--dodai-font-body,system-ui,sans-serif)}
.thread.resolved{opacity:.8}.tres>summary{cursor:pointer;color:var(--muted)}.tc{padding:6px 0;border-bottom:1px solid var(--border)}.tc:last-of-type{border-bottom:0}
.tbadge{display:inline-block;font-size:11px;color:var(--warn);margin:2px 0}.tloc{font:12px ui-monospace,monospace}
.treply,.composer textarea,.pdlg textarea{width:100%;min-height:36px;margin-top:6px;resize:vertical}.composer textarea{min-height:90px}
.sugg{border:1px solid var(--ok);border-radius:8px;margin:8px 0;overflow:hidden}.sugg .sugglabel{padding:3px 10px;font-size:12px;color:var(--ok);border-bottom:1px solid var(--ok)}.sugg pre.code{margin:0;border:0;border-radius:0}
.thread pre,.composer,.pcard{font-family:inherit}.thread pre.code{font:12px ui-monospace,Menlo,monospace}
.pcard{border-style:dashed}.pcard pre{white-space:pre-wrap;margin:4px 0}
.pbar{position:fixed;left:50%;bottom:16px;transform:translateX(-50%);z-index:20;display:flex;gap:10px;align-items:center;padding:10px 16px;background:var(--surface);border:1px solid var(--accent);border-radius:999px;box-shadow:0 6px 30px #0008}
.pdlg{position:fixed;right:24px;bottom:76px;width:min(440px,calc(100vw - 32px));z-index:21;background:var(--surface);border:1px solid var(--border);border-radius:12px;padding:14px;box-shadow:0 10px 40px #000a}
.pdlg .rad{display:block;margin:6px 0}.pdlg .bar{margin-top:10px}
.svc .bar{margin:6px 0 0}
.rt{display:grid;grid-template-columns:minmax(260px,340px) 1fr;gap:16px;align-items:start}
.rtlist{display:grid;gap:8px}
button.live{max-height:9em;overflow:auto;margin:6px 0 0;padding:6px 8px;border-radius:6px;background:var(--panel2,rgba(127,127,127,.12));font-size:12px;white-space:pre-wrap}
.rcard{display:block;width:100%;text-align:left;padding:10px 12px;margin:0;line-height:1.35}
button.rcard+button.rcard{margin-left:0}
button.rcard.sel{border-color:var(--accent);background:var(--sel)}
.rtedit .panel:first-child{margin-top:0}
.rtedit h2{margin:0}
.newrt .bar input{flex:1 1 140px}
button.chip{cursor:pointer;margin:0;padding:0 8px}
@media(max-width:860px){.rt{grid-template-columns:1fr}}
.note{padding:6px 10px;border-radius:6px;background:var(--sel);margin:8px 0}
"#;

/// The script every page loads: sends an action as JSON and reloads.
pub const SCRIPT: &str = r#"
async function act(p){
  const r=await fetch('/api/action',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(Object.assign({token:document.querySelector('meta[name=gk-token]').content},p))});
  const t=await r.text();
  if(!r.ok){alert(t);document.querySelectorAll('button:disabled').forEach(b=>b.disabled=false);return false;}
  try{const j=JSON.parse(t);if(j.goto){location.href=j.goto;return true;}}catch(e){}
  location.reload();return true;
}
/* Command palette: every link of the navigation and every action button of the page, by fuzzy name. */
function gkEntries(){
  const out=[],seen=new Set();
  const add=(label,hint,run,danger)=>{const k=label+'\u0000'+hint;if(label&&!seen.has(k)){seen.add(k);out.push({label,hint,run,danger});}};
  document.querySelectorAll('header.top nav a').forEach(a=>add('Go to '+a.textContent.trim(),'',()=>{location.href=a.href;}));
  document.querySelectorAll('nav.tabs a').forEach(a=>add('View: '+a.textContent.trim(),'',()=>{location.href=a.href;}));
  document.querySelectorAll('button[data-act]').forEach(b=>add(b.textContent.trim(),b.dataset.confirm?'asks first':'',()=>b.click(),b.classList.contains('danger')));
  add('Refresh','',()=>location.reload());
  return out;
}
function gkScore(q,s){
  q=q.toLowerCase();s=s.toLowerCase();
  if(!q)return 1;
  const at=s.indexOf(q);
  if(at>=0)return 1000-at;
  let i=0,score=0,last=-2;
  for(let j=0;j<s.length&&i<q.length;j++){
    if(s[j]===q[i]){score+=(j===last+1)?3:1;last=j;i++;}
  }
  return i===q.length?score:0;
}
function gkPalette(){
  let pal=document.getElementById('gk-pal');
  if(!pal){
    pal=document.createElement('div');pal.id='gk-pal';
    pal.innerHTML='<div class="box"><input placeholder="Type a command…" aria-label="Command palette"><ul role="listbox"></ul></div>';
    pal.addEventListener('mousedown',e=>{if(e.target===pal)pal.hidden=true;});
    document.body.appendChild(pal);
  }
  const input=pal.querySelector('input'),list=pal.querySelector('ul');
  let all=gkEntries(),shown=[],sel=0;
  const draw=()=>{
    shown=all.map(e=>[gkScore(input.value,e.label),e]).filter(x=>x[0]>0).sort((a,b)=>b[0]-a[0]).map(x=>x[1]);
    sel=Math.min(sel,Math.max(shown.length-1,0));
    list.innerHTML='';
    if(!shown.length){list.innerHTML='<div class="none">nothing matches</div>';return;}
    shown.forEach((e,i)=>{
      const li=document.createElement('li');
      if(i===sel)li.className='on';
      if(e.danger)li.classList.add('danger');
      li.setAttribute('role','option');
      const l=document.createElement('span');l.textContent=e.label;li.appendChild(l);
      if(e.hint){const h=document.createElement('small');h.textContent=e.hint;li.appendChild(h);}
      li.onmousedown=ev=>{ev.preventDefault();run(i);};
      list.appendChild(li);
    });
    const on=list.querySelector('.on');if(on)on.scrollIntoView({block:'nearest'});
  };
  const close=()=>{pal.hidden=true;input.onkeydown=null;input.oninput=null;};
  const run=i=>{const e=shown[i];close();if(e)e.run();};
  input.oninput=()=>{sel=0;draw();};
  input.onkeydown=e=>{
    if(e.key==='Escape'){close();}
    else if(e.key==='ArrowDown'||(e.ctrlKey&&e.key==='n')){e.preventDefault();sel=Math.min(sel+1,shown.length-1);draw();}
    else if(e.key==='ArrowUp'||(e.ctrlKey&&e.key==='p')){e.preventDefault();sel=Math.max(sel-1,0);draw();}
    else if(e.key==='Enter'){e.preventDefault();run(sel);}
  };
  input.value='';sel=0;pal.hidden=false;draw();input.focus();
}
document.addEventListener('keydown',e=>{
  const t=e.target,typing=t&&(t.tagName==='INPUT'||t.tagName==='TEXTAREA'||t.tagName==='SELECT'||t.isContentEditable);
  if((e.metaKey||e.ctrlKey)&&e.key.toLowerCase()==='k'){e.preventDefault();gkPalette();}
  else if(!typing&&!e.metaKey&&!e.ctrlKey&&!e.altKey&&(e.key===':'||e.key==='/')){e.preventDefault();gkPalette();}
});
document.addEventListener('DOMContentLoaded',()=>{
  const top=document.querySelector('header.top');
  if(top){
    const s=document.createElement('select');s.className='gk-theme';s.title='Theme';s.setAttribute('aria-label','Theme');
    const cur=parseInt(getComputedStyle(document.documentElement).getPropertyValue('--gk-theme'),10);
    const g2=document.createElement('optgroup');g2.label='Dodai design system';const g1=document.createElement('optgroup');g1.label='GitKraft classic';
    GK_THEMES.forEach((n,i)=>{const o=document.createElement('option');o.value=i;o.textContent=n;o.selected=i===cur;(i<43?g1:g2).appendChild(o);});
    s.append(g2,g1);s.onchange=()=>act({action:'set_theme',index:parseInt(s.value,10)});
    top.appendChild(s);
    const b=document.createElement('button');b.className='pal-hint';b.title='Command palette (Ctrl/Cmd+K or :)';b.textContent='⌘K';b.onclick=gkPalette;top.appendChild(b);}
});
/* Calendar: a day opens what you did that day, like GitHub's panel; arrows move the cursor. */
function gkDay(rect){
  const panel=document.getElementById('day');if(!panel||!rect)return;
  document.querySelectorAll('svg.heat rect.sel').forEach(r=>r.classList.remove('sel'));
  rect.classList.add('sel');
  panel.hidden=false;panel.textContent='Loading '+rect.dataset.date+'…';
  fetch('/api/day?date='+encodeURIComponent(rect.dataset.date)).then(r=>r.ok?r.json():r.text().then(t=>{throw new Error(t);})).then(d=>{
    if(!rect.classList.contains('sel'))return;
    panel.textContent='';
    const h=document.createElement('b');h.textContent=d.headline;panel.appendChild(h);
    d.errors.forEach(e=>{const n=document.createElement('div');n.className='note warn';n.textContent=e;panel.appendChild(n);});
    d.groups.forEach(g=>{
      const t=document.createElement('h3');t.textContent=g.heading+' · '+g.count;panel.appendChild(t);
      const ul=document.createElement('ul');
      g.items.forEach(i=>{
        const li=document.createElement('li');
        const label=(i.number?'#'+i.number+' ':'')+i.title;
        if(/^https?:\/\//.test(i.url)){const a=document.createElement('a');a.href=i.url;a.textContent=label;a.target='_blank';a.rel='noopener';li.appendChild(a);}
        else li.appendChild(document.createTextNode(label));
        const r=document.createElement('span');r.className='repo';r.textContent=' · '+i.repo;li.appendChild(r);
        ul.appendChild(li);
      });
      panel.appendChild(ul);
    });
    if(!d.groups.length&&!d.errors.length){const n=document.createElement('div');n.className='dim';n.textContent='Nothing to show for this day.';panel.appendChild(n);}
  }).catch(e=>{panel.textContent='';const n=document.createElement('div');n.className='note err';n.textContent=String(e.message||e);panel.appendChild(n);});
}
function gkDayStep(rect,dx,dy){
  const d=new Date(rect.dataset.date+'T00:00:00Z');d.setUTCDate(d.getUTCDate()+dx*7+dy);
  const next=document.querySelector('svg.heat rect.day[data-date="'+d.toISOString().slice(0,10)+'"]');
  if(next)next.focus();
}
document.addEventListener('click',e=>{const r=e.target.closest&&e.target.closest('svg.heat rect.day');if(r)gkDay(r);});
document.addEventListener('keydown',e=>{
  const r=e.target.closest&&e.target.closest('svg.heat rect.day');if(!r)return;
  const step={ArrowLeft:[-1,0],ArrowRight:[1,0],ArrowUp:[0,-1],ArrowDown:[0,1]}[e.key];
  if(step){e.preventDefault();gkDayStep(r,step[0],step[1]);}
  else if(e.key==='Enter'||e.key===' '){e.preventDefault();gkDay(r);}
});
async function actShow(p,id,into){
  const el=document.getElementById(id);el.hidden=false;el.textContent='Asking…';
  const r=await fetch('/api/action',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(Object.assign({token:document.querySelector('meta[name=gk-token]').content},p))});
  const t=await r.text();
  if(!r.ok){el.textContent=t;return;}
  let m=t;try{m=JSON.parse(t).message;}catch(e){}
  const box=into&&document.getElementById(into);
  if(box){box.value=m.trim();el.textContent='Draft is in the comment box below: edit it, then send it yourself.';box.focus();}
  else el.textContent=m;
}
function gkDispatch(){
  const w=document.getElementById('d-workflow');
  act({action:'dispatch',repo:document.getElementById('d-repo').value,workflow:w?w.value:'',git_ref:document.getElementById('d-ref').value.trim(),inputs:document.getElementById('d-inputs').value});
}
let gkHits=[],gkAt=-1;
function gkLogFind(step){
  const box=document.getElementById('logq'),out=document.getElementById('logn');if(!box)return;
  const q=box.value.toLowerCase(),lines=[...document.querySelectorAll('.log .ln')];
  if(step===0){lines.forEach(l=>l.classList.remove('hit','cur'));gkHits=q?lines.filter(l=>l.textContent.toLowerCase().includes(q)):[];gkHits.forEach(l=>l.classList.add('hit'));gkAt=-1;step=1;}
  if(!gkHits.length){out.textContent=q?'0/0':'';return}
  if(gkAt>=0)gkHits[gkAt].classList.remove('cur');
  gkAt=(gkAt+step+gkHits.length)%gkHits.length;
  const l=gkHits[gkAt];l.classList.add('cur');
  for(let d=l.parentElement;d&&d.tagName==='DETAILS';d=d.parentElement)d.open=true;
  l.scrollIntoView({block:'center'});out.textContent=(gkAt+1)+'/'+gkHits.length;
}
if(document.querySelector('[data-running="yes"]'))setTimeout(()=>location.reload(),4000);
/* Review: a + on every line, a composer under it, conversations that can be answered and resolved,
   and a pending review that is sent in one piece. The pending comments live in this browser only
   until the review is sent. */
function gkBox(){return document.querySelector('.files');}
function gkPK(){const f=gkBox();return f?'gk-pending:'+f.dataset.repo+'#'+f.dataset.n:null;}
function gkPending(){try{return JSON.parse(localStorage.getItem(gkPK())||'[]');}catch(e){return [];}}
function gkSetPending(a){if(a.length)localStorage.setItem(gkPK(),JSON.stringify(a));else localStorage.removeItem(gkPK());gkPaintPending();}
function gkLines(){return [...document.querySelectorAll('.files .dl[data-path]')];}
function gkFindLine(c){return gkLines().find(l=>l.dataset.path===c.path&&Number(l.dataset.line)===c.line&&l.dataset.side===c.side);}
function gkEl(tag,cls,text){const e=document.createElement(tag);if(cls)e.className=cls;if(text!==undefined)e.textContent=text;return e;}
function gkCompose(line){
  let next=line.nextElementSibling;
  if(next&&next.classList.contains('composer')){next.querySelector('textarea').focus();return;}
  const box=gkEl('div','composer');
  const ta=gkEl('textarea');ta.rows=4;ta.placeholder='Leave a comment (Markdown). Ctrl/Cmd+Enter to send.';
  const bar=gkEl('div','bar');
  const where=gkEl('span','meta small',line.dataset.path+':'+line.dataset.line+(line.dataset.side==='old'?' (removed line)':''));
  const single=gkEl('button','primary','Comment');single.type='button';
  const add=gkEl('button',null,'Add to review');add.type='button';
  const sug=gkEl('button',null,'± Suggest a change');sug.type='button';
  const cancel=gkEl('button',null,'Cancel');cancel.type='button';
  const text=()=>ta.value.trim();
  single.onclick=()=>{if(!text())return ta.focus();single.disabled=true;const f=gkBox();act({action:'line_comment',repo:f.dataset.repo,number:Number(f.dataset.n),line:Number(line.dataset.i),body:text()});};
  add.onclick=()=>{if(!text())return ta.focus();const p=gkPending();p.push({path:line.dataset.path,line:Number(line.dataset.line),side:line.dataset.side,body:text()});gkSetPending(p);box.remove();};
  sug.onclick=()=>{const code=line.querySelector('.tx').textContent.replace(/^[+ -]/,'');ta.value+=(ta.value&&!ta.value.endsWith('\n')?'\n':'')+'```suggestion\n'+code+'\n```\n';ta.focus();};
  cancel.onclick=()=>box.remove();
  ta.addEventListener('keydown',e=>{if(e.key==='Escape'){box.remove();}else if(e.key==='Enter'&&(e.metaKey||e.ctrlKey)){e.preventDefault();single.click();}});
  bar.append(single,add);if(line.dataset.side!=='old')bar.append(sug);bar.append(cancel,where);
  box.append(ta,bar);line.after(box);ta.focus();
}
function gkPaintPending(){
  document.querySelectorAll('.pcard').forEach(e=>e.remove());
  const p=gkPending();
  p.forEach((c,i)=>{
    const l=gkFindLine(c);if(!l)return;
    const card=gkEl('div','pcard');
    card.append(gkEl('span','tbadge','Pending · '+c.path+':'+c.line));
    card.append(gkEl('pre',null,c.body));
    const del=gkEl('button','danger','Remove');del.type='button';del.onclick=()=>{const q=gkPending();q.splice(i,1);gkSetPending(q);};
    card.append(del);
    let at=l;while(at.nextElementSibling&&(at.nextElementSibling.classList.contains('pcard')||at.nextElementSibling.classList.contains('thread')||at.nextElementSibling.classList.contains('composer')))at=at.nextElementSibling;
    at.after(card);
  });
  let bar=document.getElementById('gk-pbar');
  if(!p.length){if(bar)bar.remove();return;}
  if(!bar){bar=gkEl('div','pbar');bar.id='gk-pbar';document.body.append(bar);}
  bar.textContent='';
  bar.append(gkEl('b',null,'Pending review: '+p.length+' comment'+(p.length===1?'':'s')));
  const fin=gkEl('button','primary','Finish your review');fin.type='button';fin.onclick=gkFinish;
  const dis=gkEl('button',null,'Discard');dis.type='button';dis.onclick=()=>{if(confirm('Discard '+p.length+' pending comment(s)?'))gkSetPending([]);};
  bar.append(fin,dis);
}
function gkFinish(){
  let d=document.getElementById('gk-pdlg');if(d){d.remove();return;}
  d=gkEl('div','pdlg');d.id='gk-pdlg';
  const ta=gkEl('textarea');ta.rows=5;ta.placeholder='Leave a summary comment (optional, required to request changes without line comments)';
  const mk=(v,label,on)=>{const l=gkEl('label','rad');const r=document.createElement('input');r.type='radio';r.name='gk-v';r.value=v;r.checked=!!on;l.append(r,' '+label);return l;};
  const send=gkEl('button','primary','Submit review');send.type='button';
  const close=gkEl('button',null,'Cancel');close.type='button';close.onclick=()=>d.remove();
  send.onclick=()=>{const f=gkBox();send.disabled=true;act({action:'review_batch',repo:f.dataset.repo,number:Number(f.dataset.n),verdict:d.querySelector('input:checked').value,body:ta.value,comments:gkPending()}).then(ok=>{if(ok)localStorage.removeItem(gkPK());});};
  d.append(gkEl('h3',null,'Finish your review'),ta,mk('comment','Comment',true),mk('approve','Approve'),mk('request_changes','Request changes'),gkEl('div','bar'));
  d.lastChild.append(send,close);document.body.append(d);ta.focus();
}
function gkThread(b){return b.closest('.thread');}
function gkTarget(){const m=document.querySelector('.files');if(m)return {repo:m.dataset.repo,number:Number(m.dataset.n)};const u=new URLSearchParams(location.search);return {repo:u.get('repo'),number:Number(u.get('n'))};}
function gkReply(b,resolve){
  const t=gkThread(b),ta=t.querySelector('.treply');
  if(!ta.value.trim()){ta.focus();if(!resolve)return;}
  const g=gkTarget();
  if(!ta.value.trim()&&resolve){b.disabled=true;return act(Object.assign({action:'thread_resolve',thread:t.dataset.thread,resolved:true},g));}
  b.disabled=true;act(Object.assign({action:'thread_reply',thread:t.dataset.thread,body:ta.value,resolve:!!resolve},g));
}
function gkResolve(b,resolved){b.disabled=true;act(Object.assign({action:'thread_resolve',thread:gkThread(b).dataset.thread,resolved:!!resolved},gkTarget()));}
document.addEventListener('click',e=>{const p=e.target.closest&&e.target.closest('.files .plus');if(p)gkCompose(p.closest('.dl'));});
document.addEventListener('DOMContentLoaded',()=>{if(gkBox())gkPaintPending();});
/* List: type to filter, j/k to move, Enter to open, "/" to jump to the filter. */
(function(){
  const list=document.getElementById('gk-list');if(!list)return;
  const rows=()=>[...list.querySelectorAll('tr.item')].filter(r=>!r.hidden);
  let at=-1;
  const mark=()=>{list.querySelectorAll('tr.item.sel').forEach(r=>r.classList.remove('sel'));const r=rows()[at];if(r){r.classList.add('sel');r.scrollIntoView({block:'nearest'});}};
  const box=document.getElementById('gk-filter'),count=document.getElementById('gk-count');
  if(box)box.addEventListener('input',()=>{
    const q=box.value.toLowerCase().trim();
    list.querySelectorAll('tr.item').forEach(r=>{r.hidden=q&&!r.textContent.toLowerCase().includes(q);});
    at=-1;mark();if(count)count.textContent=rows().length+' of '+list.querySelectorAll('tr.item').length+' items';
  });
  document.addEventListener('keydown',e=>{
    const t=e.target,typing=t&&(t.tagName==='INPUT'||t.tagName==='TEXTAREA'||t.tagName==='SELECT'||t.isContentEditable);
    if(e.metaKey||e.ctrlKey||e.altKey)return;
    if(typing){if(t===box&&(e.key==='ArrowDown'||e.key==='Enter')){e.preventDefault();box.blur();at=Math.max(at,0);mark();if(e.key==='Enter'){const a=rows()[at]&&rows()[at].querySelector('a.title');if(a)location.href=a.href;}}return;}
    if(e.key==='/'&&box){e.preventDefault();e.stopImmediatePropagation();box.focus();box.select();}
    else if(e.key==='j'){at=Math.min(at+1,rows().length-1);mark();}
    else if(e.key==='k'){at=Math.max(at-1,0);mark();}
    else if((e.key==='Enter'||e.key==='o')&&at>=0){const a=rows()[at].querySelector('a.title');if(a)location.href=a.href;}
    else if(e.key==='n'){location.href='/new?kind=issue';}
  },true);
})();
function gkCreate(f){
  const v=n=>f.elements[n]?f.elements[n].value.trim():'';
  const p={action:f.dataset.kind==='pr'?'new_pr':'new_issue',repo:v('repo'),title:v('title'),body:f.elements.body.value};
  if(f.dataset.kind==='pr'){p.head=v('head');p.base=v('base');p.draft=!!f.elements.draft.checked;}else{p.labels=v('labels');}
  const b=f.querySelector('button[type=submit]');b.disabled=true;b.textContent='Creating…';
  act(p).finally(()=>{b.disabled=false;b.textContent='Create';});
  return false;
}
function rtPick(s){const o=s.selectedOptions[0];const m=document.getElementById('rt-model');if(o&&m)m.value=o.dataset.model||'';}
function rtSave(b){
  const v=id=>{const e=document.getElementById(id);return e?e.value:'';};
  const edit={kind:v('rt-kind'),harness:((document.getElementById('rt-agent')||{selectedOptions:[]}).selectedOptions[0]||{dataset:{}}).dataset.harness||'builtin',schedule:v('rt-schedule'),model:v('rt-model'),prompt:v('rt-prompt'),workdir:v('rt-workdir'),description:v('rt-desc')};
  act({action:'agent',op:{edit:edit}});
}
document.addEventListener('DOMContentLoaded',()=>document.querySelectorAll('select[data-v]').forEach(s=>{s.value=s.dataset.v;}));
function gkFilter(i){const q=i.value.trim().toLowerCase();let n=i.closest('.bar');while(n=n.nextElementSibling){if(n.matches('table.gk-filter'))n.querySelectorAll('tr[data-q]').forEach(r=>{r.hidden=!!q&&!r.dataset.q.includes(q);});}}
function gkSheet(){const s=document.getElementById('gk-sheet');s.hidden=!s.hidden;if(!s.hidden){const q=document.getElementById('gk-sq');q.value='';gkSheetFilter();q.focus();}}
function gkExpand(){const s=document.getElementById('gk-sheet');s.classList.toggle('tall');document.getElementById('gk-mode').textContent=s.classList.contains('tall')?'Local + remote':'Local';}
function gkSheetFilter(){const q=document.getElementById('gk-sq').value.trim().toLowerCase();document.querySelectorAll('#gk-sheet .gk-row').forEach(r=>{r.style.display=(q&&!r.dataset.q.includes(q))?'none':'';});}
document.addEventListener('keydown',e=>{if(e.key==='Escape'){const s=document.getElementById('gk-sheet');if(s&&!s.hidden)s.hidden=true;}});
function actBtn(b){
  const p=JSON.parse(b.dataset.act);
  const field=b.dataset.field||'body';
  if(b.dataset.ask){const t=prompt(b.dataset.ask);if(!t)return;p[field]=t;}
  if(b.dataset.from){p[field]=document.getElementById(b.dataset.from).value;}
  if(b.dataset.kind){p.kind=document.getElementById(b.dataset.kind).value;}
  if(b.dataset.title){p.title=document.getElementById(b.dataset.title).value;}
  if(b.dataset.dest){p.into=document.getElementById(b.dataset.dest).value;}
  if(b.dataset.column){p.column=document.getElementById(b.dataset.column).value;}
  if(b.dataset.method){p.method=document.getElementById(b.dataset.method).value;}
  if(b.dataset.confirm&&!confirm(b.dataset.confirm))return;
  if(b.dataset.since){const s=prompt('Only what is new since (YYYY-MM-DD)? Empty for the whole thread');if(s===null)return;if(s.trim())p.since=s.trim();}
  if(b.dataset.show){actShow(p,b.dataset.show,b.dataset.into);return;}
  act(p);
}
"#;
