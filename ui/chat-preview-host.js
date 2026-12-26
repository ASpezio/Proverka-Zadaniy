"use strict";
// Browser-only development shell. The installed Tauri app NEVER embeds chat.html
// in the main renderer. Development snapshots stay in memory on this loopback origin.
window.PreviewChat=(()=>{
  let frame=null,active=null,seed=null,queue=[],returnTo=null;
  const enabled=()=>!window.__TAURI__&&["localhost","127.0.0.1","[::1]"].includes(location.hostname);
  function known(w){try{return enabled()&&!!w&&!w.closed&&w===active&&w.location.origin===location.origin&&w.location.pathname==="/chat.html";}catch(_){return false;}}
  let inert=[];
  function foreground(on){for(const node of inert)node.inert=false;inert=[];if(on)for(const e of document.body.children){if(e!==frame&&!e.inert&&!["SCRIPT","STYLE"].includes(e.tagName)){e.inert=true;inert.push(e);}}}
  const placement=()=>frame?"docked":"window";
  function hide(){if(frame)frame.hidden=true;foreground(false);returnTo?.focus(); }
  function change(layout,ctx=null){
    if(!enabled())throw Error("Этот режим предназначен только для локального стенда");
    if(active?.closed){active=null;seed=null;queue=[];}
    if(active&&layout===placement()){
      if(ctx)queue.push(ctx);if(frame){frame.hidden=false;foreground(true);}active.focus();return;
    }
    const snap=active?(known(active)&&structuredClone(active.previewSnapshot?.())):null;
    if(active&&!snap)throw Error("Дождитесь загрузки или завершите текущую операцию в чате.");
    let next=null,popup=null;
    if(layout==="window"){
      popup=window.open("about:blank","_blank","width=900,height=720");
      if(!popup)throw Error("Браузер заблокировал отдельное окно. Разрешите всплывающие окна для локального стенда.");
    }else{
      next=document.createElement("iframe");next.title="Диалог с ИИ";next.id="chatDockPreview";
      next.style.cssText="position:fixed;inset:0;width:100%;height:100%;z-index:2147483640;border:0;background:var(--paper)";
    }
    if(frame)frame.remove();else if(active&&!active.closed)active.close();
    seed=snap;if(ctx)queue.push(ctx);
    frame=next;foreground(!!next);
    if(next){next.src="chat.html";document.body.append(next);active=next.contentWindow;}
    else{active=popup;popup.location.replace("chat.html");popup.focus();}
  }
  window.addEventListener("pagehide",()=>{if(!frame&&active&&!active.closed)active.close();});
  return {
    open(layout,ctx){returnTo=document.activeElement;change(active&&!active.closed&&(!frame||!frame.hidden)?placement():layout,ctx);},
    boot(w){if(!known(w))return null;const item=seed;seed=null;return item;},
    poll(w){return known(w)?{layout:placement(),contexts:queue.splice(0)}:null;},
    move(w,layout){if(!known(w))return;change(layout);void saveSettings({chat_layout:layout});},
    back(w){if(known(w)&&frame)hide();},
    reset(){foreground(false);if(frame)frame.remove();else if(active&&!active.closed)active.close();active=null;frame=null;queue=[];seed=null;}
  };
})();
