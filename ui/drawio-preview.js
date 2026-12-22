/* Local, read-only view of the normalized model from doc_view.
 * Source XML, styles, embedded images and URLs never enter the DOM. */
(() => {
  "use strict";
  const SVG = "http://www.w3.org/2000/svg";
  let serial = 0;
  function svg(tag, attributes = {}, text) {
    const el = document.createElementNS(SVG, tag);
    for (const [k,v] of Object.entries(attributes)) el.setAttribute(k, String(v));
    if (text !== undefined) el.textContent = text;
    return el;
  }
  function html(tag, cls, text) {
    const el = document.createElement(tag);
    if (cls) el.className = cls;
    if (text !== undefined) el.textContent = text;
    return el;
  }
  const cap = (v, lo, hi) => Math.max(lo, Math.min(v, hi));
  const num = (v, def) => Number.isFinite(v) ? cap(v,-1e7,1e7) : def;
  const paint = (v, def) => v === "none" || /^#[0-9a-f]{6}$/i.test(v || "") ? v : def;
  const hasArrow = v => typeof v === "boolean" ? v : !!v && !["none","0","false"].includes(String(v).toLowerCase());
  const name = n => n.label || n.id || "Без подписи";
  const center = n => ({x:n.x+n.w/2,y:n.y+n.h/2});
  function polygon(n) {
    const {x,y,w,h,shape} = n;
    const points = shape === "diamond" ? [[.5,0],[1,.5],[.5,1],[0,.5]]
      : shape === "triangle" ? [[0,0],[1,.5],[0,1]]
      : shape === "parallelogram" ? [[.18,0],[1,0],[.82,1],[0,1]] : null;
    return points?.map(([a,b]) => ({x:x+w*a,y:y+h*b}));
  }
  function anchor(n, towards) {
    const c=center(n), dx=towards.x-c.x, dy=towards.y-c.y;
    if (!dx && !dy) return c;
    let t;
    const poly=polygon(n);
    if (poly) {
      t=Infinity;
      for(let i=0;i<poly.length;i++) {
        const a=poly[i], b=poly[(i+1)%poly.length], ex=b.x-a.x,ey=b.y-a.y,den=dx*ey-dy*ex;
        if(!den) continue;
        const ax=a.x-c.x,ay=a.y-c.y, k=(ax*ey-ay*ex)/den, u=(ax*dy-ay*dx)/den;
        if(k>=0 && u>=0 && u<=1) t=Math.min(t,k);
      }
    } else if(n.shape==="ellipse") t=1/Math.hypot(dx/(n.w/2),dy/(n.h/2));
    else t=1/Math.max(Math.abs(dx)/(n.w/2),Math.abs(dy)/(n.h/2));
    return Number.isFinite(t) ? {x:c.x+t*dx,y:c.y+t*dy} : c;
  }
  function route(edge, nodes) {
    const a=nodes.get(edge.source), b=nodes.get(edge.target);
    let p=(edge.points || []).filter(v=>v && Number.isFinite(v.x) && Number.isFinite(v.y))
      .map(v=>({x:num(v.x,0),y:num(v.y,0)}));
    if(a && a===b && !p.length) {
      const c=center(a);
      p=[{x:a.x+a.w+28,y:c.y},{x:a.x+a.w+28,y:a.y-26},{x:c.x,y:a.y-26}];
    } else if (a && b && !p.length && edge.orthogonal) {
      const from=center(a), to=center(b);
      if (from.x!==to.x && from.y!==to.y) {
        const mid=(from.x+to.x)/2;
        p=[{x:mid,y:from.y},{x:mid,y:to.y}];
      }
    }
    const first=p[0] || (b && center(b)), last=p.at(-1) || (a && center(a));
    if(a && first) p.unshift(anchor(a,first));
    if(b && last) p.push(anchor(b,last));
    return p.filter((v,i)=>!i || v.x!==p[i-1].x || v.y!==p[i-1].y);
  }
  function midpoint(p) {
    const lens=p.slice(1).map((b,i)=>Math.hypot(b.x-p[i].x,b.y-p[i].y));
    let remain=lens.reduce((a,b)=>a+b,0)/2;
    for(let i=0;i<lens.length;i++) {
      if(remain<=lens[i] && lens[i]) {
        const k=remain/lens[i];return {x:p[i].x+k*(p[i+1].x-p[i].x),y:p[i].y+k*(p[i+1].y-p[i].y)};
      }
      remain-=lens[i];
    }
    return p[0];
  }
  function outline(n) {
    const {x,y,w,h,shape}=n;
    let el;
    const points=polygon(n);
    if(points) el=svg("polygon",{points:points.map(p=>p.x+","+p.y).join(" ")});
    else if(shape==="ellipse") el=svg("ellipse",{cx:x+w/2,cy:y+h/2,rx:w/2,ry:h/2});
    else if(shape==="cylinder") {
      const d=Math.min(h/5,12);
      el=svg("path",{d:`M${x} ${y+d} C${x} ${y-d/3} ${x+w} ${y-d/3} ${x+w} ${y+d} V${y+h-d} C${x+w} ${y+h+d/3} ${x} ${y+h+d/3} ${x} ${y+h-d} Z M${x} ${y+d} C${x} ${y+2*d} ${x+w} ${y+2*d} ${x+w} ${y+d}`});
    } else el=svg("rect",{x,y,width:w,height:h,rx:shape==="rounded"?Math.min(w/5,h/5,14):0});
    const invisible=shape==="group" || shape==="text";
    const fill=paint(n.fill,invisible?"none":"#ffffff"),stroke=paint(n.stroke,invisible?"none":"#354354");
    el.setAttribute("fill",fill);el.setAttribute("stroke",stroke);el.setAttribute("stroke-width","1.5");
    return el;
  }
  function ink(hex) {
    if(!/^#[0-9a-f]{6}$/i.test(hex || "")) return "#162033";
    const rgb=[1,3,5].map(i=>parseInt(hex.slice(i,i+2),16)/255)
      .map(x=>x<=.04045?x/12.92:((x+.055)/1.055)**2.4);
    return .2126*rgb[0]+.7152*rgb[1]+.0722*rgb[2]>.18 ? "#10151c":"#ffffff";
  }
  // Wrap locally. The complete (unshortened) label remains in the structure list.
  function lines(label, limit, count) {
    const out=[];
    const chars=Array.from(label.slice(0,2000));
    let current="", broke=false;
    for(const c of chars) {
      if(c==="\n" || current.length>=limit) {
        const cut=c==="\n"?-1:current.lastIndexOf(" ");
        out.push(cut>0?current.slice(0,cut):current);
        current=cut>0?current.slice(cut+1):"";
        if(out.length>=count){broke=true;break;}
      }
      if(c!=="\n") current+=c;
    }
    if(!broke && current) out.push(current);
    if((broke || label.length>2000) && out.length) out[out.length-1]=out[out.length-1].slice(0,Math.max(1,limit-1)).trimEnd()+"…";
    return out;
  }
  function diagram(page, uid) {
    const g=svg("svg",{xmlns:SVG,role:"img","aria-label":page.name || "Схема",preserveAspectRatio:"xMidYMid meet"});
    const nodes=(page.nodes || []).map(n=>({...n,x:num(n.x,0),y:num(n.y,0),w:Math.max(1,num(n.w,80)),h:Math.max(1,num(n.h,40))}));
    const ids=new Map(nodes.map(n=>[n.id,n]));
    if (typeof page.vector === "string" && page.vector) {
      // Only the inert SVG subset rebuilt by the backend, loaded as an image, not DOM.
      const img=html("img","drawio-vector");img.alt=page.name || "Рисунок SVG";img.draggable=false;
      img.src="data:image/svg+xml;charset=utf-8,"+encodeURIComponent(page.vector);
      return {svg:img,w:Math.max(1,num(page.vectorWidth,300)),h:Math.max(1,num(page.vectorHeight,150)),ids};
    }
    const all=page.edges || [];
    const defs=svg("defs"), mark=svg("marker",{id:uid,viewBox:"0 0 10 10",refX:9,refY:5,markerWidth:7,markerHeight:7,orient:"auto-start-reverse"});
    mark.append(svg("path",{d:"M0 0 L10 5 L0 10 Z",fill:"#445166"}));defs.append(mark);
    const groups=svg("g"),links=svg("g"),shapes=svg("g"),labels=svg("g");
    g.append(svg("title",{},page.name || "Схема"),defs,groups,links,shapes,labels);
    let minX=Infinity,minY=Infinity,maxX=-Infinity,maxY=-Infinity;
    function include(x,y) {minX=Math.min(minX,x);maxX=Math.max(maxX,x);minY=Math.min(minY,y);maxY=Math.max(maxY,y);}
    for(const n of nodes) {
      include(n.x,n.y);include(n.x+n.w,n.y+n.h);
      const group=svg("g");group.append(svg("title",{},name(n)),outline(n));
      (n.shape==="group"?groups:shapes).append(group);
      if(!n.label)continue;
      const fontSize=cap(n.h*.35,8,13),targetW=n.w*(n.shape==="diamond"?.65:n.shape==="triangle"?.6:.92);
      const wrapped=lines(n.label,Math.max(1,Math.floor(targetW/(fontSize*.58))),cap(Math.floor(n.h*.88/(fontSize*1.14)),1,10));
      const c=center(n), tx=n.shape==="triangle"?n.x+n.w*.38:c.x, ty=n.shape==="group"?n.y+fontSize:c.y-(wrapped.length-1)*fontSize*.57;
      const txt=svg("text",{"text-anchor":"middle","dominant-baseline":"middle","font-size":fontSize,fill:ink(n.fill)});
      wrapped.forEach((s,i)=>txt.append(svg("tspan",{x:tx,y:ty+i*fontSize*1.14},s)));
      group.append(txt);
    }
    for(const e of all) {
      const p=route(e,ids);if(p.length<2)continue;
      p.forEach(v=>include(v.x,v.y));
      const line=svg("polyline",{points:p.map(v=>v.x+","+v.y).join(" "),fill:"none",stroke:"#445166","stroke-width":1.6,"stroke-linejoin":"round"});
      if(hasArrow(e.startArrow)) line.setAttribute("marker-start","url(#"+uid+")");
      if(hasArrow(e.endArrow)) line.setAttribute("marker-end","url(#"+uid+")");
      line.append(svg("title",{},e.label || "Связь"));links.append(line);
      if(e.label) {
        const m=midpoint(p),text=lines(e.label,35,1)[0] || "";
        const tx=svg("text",{x:m.x,y:m.y-4,"text-anchor":"middle","font-size":12,fill:"#162033",stroke:"white","stroke-width":4,"paint-order":"stroke","stroke-linejoin":"round"},text);
        tx.append(svg("title",{},e.label));labels.append(tx);
        const half=7*text.length/2; include(m.x-half,m.y-18);include(m.x+half,m.y);
      }
    }
    if(!Number.isFinite(minX)) {minX=0;minY=0;maxX=320;maxY=160;}
    const size={w:maxX-minX+44,h:maxY-minY+44};
    g.setAttribute("viewBox",[minX-22,minY-22,size.w,size.h].join(" "));
    return {svg:g,...size,ids};
  }
  function mount(root, model) {
    const pages=model.pages || [], panel=html("section","drawio-view");
    const toolbar=html("div","drawio-bar"), pick=html("label","drawio-pick","Страница "), select=html("select","select input drawio-pages");
    pages.forEach((p,i)=>{const o=html("option","",p.name || ("Страница "+(i+1)));o.value=String(i);select.append(o);});
    pick.append(select);toolbar.append(pick);
    function button(action,label,text) {
      const b=html("button","btn sm ghost",text);b.type="button";b.title=label;b.setAttribute("aria-label",label);b.dataset.drawio=action;toolbar.append(b);return b;
    }
    const minus=button("zoom-out","Уменьшить схему","−"), value=html("span","drawio-zoom");toolbar.append(value);
    const plus=button("zoom-in","Увеличить схему","+"), fit=button("fit","Показать всю страницу","По размеру");
    const stage=html("div","drawio-stage");stage.tabIndex=0;stage.setAttribute("role","region");stage.setAttribute("aria-label","Поле схемы. Стрелки прокручивают увеличенную страницу.");
    const warning=html("p","small drawio-warning");
    const info=html("details","drawio-info"), summary=html("summary"), information=html("div","drawio-index");info.append(summary,information);
    const viewport=html("div","drawio-viewport");stage.append(viewport);panel.append(toolbar,stage,warning,info);root.replaceChildren(panel);
    if(!pages.length) {panel.replaceChildren(html("p","muted","В файле нет страниц для просмотра."));return {stop(){}};}
    let current, sheet, scale=1, fitting=true, listed=false, grip=null;
    const uid="drawio-arrow-"+(++serial);
    function sizing(zoom) {
      if(!current || !stage.clientWidth || !stage.clientHeight)return;
      const roomW=Math.max(1,stage.clientWidth-16),roomH=Math.max(1,stage.clientHeight-16);
      const x=(stage.scrollLeft+stage.clientWidth/2)/Math.max(1,stage.scrollWidth), y=(stage.scrollTop+stage.clientHeight/2)/Math.max(1,stage.scrollHeight);
      const fitScale=Math.min(roomW/current.w,roomH/current.h,2);
      const hi=Math.max(fitScale,Math.min(5,150000/Math.max(current.w,current.h))),lo=Math.min(.12,fitScale);
      scale=fitting?fitScale:cap(zoom,lo,hi);
      current.svg.style.width=Math.max(1,current.w*scale)+"px";current.svg.style.height=Math.max(1,current.h*scale)+"px";
      const percent=scale*100;
      value.textContent=(percent<1 ? "<1" : String(Math.round(percent)))+"%";
      minus.disabled=scale<=lo*1.001;plus.disabled=scale>=hi*.999;
      if(fitting){stage.scrollLeft=0;stage.scrollTop=0;}
      else {stage.scrollLeft=x*stage.scrollWidth-stage.clientWidth/2;stage.scrollTop=y*stage.scrollHeight-stage.clientHeight/2;}
    }
    function list() {
      if(!info.open || listed)return;
      listed=true;
      const ul=html("ul"), table=html("ul"), nodes=sheet.nodes||[], edges=sheet.edges||[];
      for(const node of nodes)ul.append(html("li","",name(node)));
      const end=id=>id?name(current.ids.get(id) || {id}):"свободная точка";
      for(const e of edges) {
        const a=hasArrow(e.startArrow),b=hasArrow(e.endArrow), arrow=a?(b?" ↔ ":" ← "):(b?" → ":" — ");
        table.append(html("li","",end(e.source)+arrow+end(e.target)+(e.label?" · "+e.label:"")));
      }
      information.replaceChildren(html("h4","","Блоки"),nodes.length?ul:html("p","","Нет блоков."),html("h4","","Связи"),edges.length?table:html("p","","Нет связей."),
        html("p","muted","Просмотр без редактирования. Сложное оформление показано упрощённо; встроенные картинки и внешние ресурсы не загружаются."));
    }
    function show() {
      sheet=pages[select.selectedIndex] || pages[0];current=diagram(sheet,uid);
      const nodes=sheet.nodes||[], edges=sheet.edges||[];
      viewport.replaceChildren(current.svg);
      if(!nodes.length && !edges.length) viewport.replaceChildren(html("p","drawio-empty","На этой странице нет блоков и связей."));
      warning.textContent=(sheet.warnings || []).join(" ");warning.hidden=!warning.textContent;
      summary.textContent="Структура страницы · блоков: "+nodes.length+" · связей: "+edges.length;
      listed=false;information.replaceChildren();list();fitting=true;sizing();
    }
    select.addEventListener("change",show);
    minus.onclick=()=>{fitting=false;sizing(scale/1.35);};plus.onclick=()=>{fitting=false;sizing(scale*1.35);};fit.onclick=()=>{fitting=true;sizing();};
    info.addEventListener("toggle",list);
    // Touch uses native scrolling; mouse supports grabbing as well as scrollbars.
    stage.onpointerdown=e=>{
      if(e.pointerType!=="mouse" || e.button!==0 || (stage.scrollWidth<=stage.clientWidth && stage.scrollHeight<=stage.clientHeight))return;
      grip=[e.clientX,e.clientY,stage.scrollLeft,stage.scrollTop];stage.setPointerCapture(e.pointerId);stage.classList.add("panning");e.preventDefault();stage.focus({preventScroll:true});
    };
    stage.onpointermove=e=>{if(grip){stage.scrollLeft=grip[2]+grip[0]-e.clientX;stage.scrollTop=grip[3]+grip[1]-e.clientY;}};
    stage.onlostpointercapture=()=>{grip=null;stage.classList.remove("panning");};
    const ro=new ResizeObserver(()=>{if(fitting)sizing();});ro.observe(stage);
    show();
    return {stop(){ro.disconnect();}};
  }
  window.DrawioPreview=Object.freeze({mount});
})();
