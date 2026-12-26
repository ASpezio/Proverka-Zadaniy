"use strict";

// Анализируем только модель просмотрщика. Здесь нет вычислителя формул:
// никаких макросов, переходов по ссылкам, сетевых запросов или записи книги.
const ExcelReview = (() => {
  const maxRows = 3000, maxCols = 150; // X_MAX_ROWS, X_MAX_COLS в docview.rs
  const toKey = ({r,c}) => (r - 1) * maxCols + c;
  const fromKey = key => xlRef(key % maxCols, 1 + Math.floor(key / maxCols));
  const short = (value, n = 64) => value.length <= n ? value : value.slice(0,n) + "…";
  const sheetKey = name => name.normalize("NFC").toLowerCase();
  function findSheet(book,name) {
    const key = sheetKey(name);
    let at = -1;
    for (let i=0; i<book.sheets.length; i++) {
      if (sheetKey(book.sheets[i].name) !== key) continue;
      if (at >= 0) return -1; // неоднозначное имя, не угадываем
      at = i;
    }
    return at;
  }

  function area(text) {
    const m = /^\s*(\$?[a-z]{1,3}\$?[1-9]\d{0,6})(?:\s*:\s*(\$?[a-z]{1,3}\$?[1-9]\d{0,6}))?\s*$/i.exec(text);
    if (!m) return null;
    const a=xlPos(m[1].replaceAll("$","")), b=m[2] ? xlPos(m[2].replaceAll("$","")) : a;
    if (Math.max(a.c,b.c)>=16384 || Math.max(a.r,b.r)>1048576) return null;
    return { top:Math.min(a.r,b.r), bottom:Math.max(a.r,b.r), left:Math.min(a.c,b.c), right:Math.max(a.c,b.c) };
  }

  // У формулы массива (и таблицы подстановки) запись <f> часто есть только
  // у верхней левой ячейки, остальные числа — результаты, а не константы.
  const arrayMaps = new WeakMap(), unknownArray=0xffffffff;
  function arrayMap(sheet) {
    if (!sheet.arrays?.length) return null;
    if (arrayMaps.has(sheet)) return arrayMaps.get(sheet);
    const rows=Math.min(maxRows,sheet.rows);
    const bits = new Uint32Array(rows * maxCols);
    let budget = bits.length * 2;
    for (const ref of sheet.arrays) {
      const box = area(ref);
      if (!box) { bits.fill(unknownArray); break; }
      const {top,left}=box, right=Math.min(box.right,maxCols-1), bottom=Math.min(box.bottom,rows);
      if (bottom < top || right < left) continue;
      budget -= (bottom-top+1)*(right-left+1);
      if (budget < 0) { bits.fill(unknownArray); break; }
      for (let r=top; r<=bottom; r++) bits.fill(toKey({r:top,c:left})+1,(r-1)*maxCols+left,(r-1)*maxCols+right+1);
    }
    arrayMaps.set(sheet,bits);
    return bits;
  }

  // Только прямые A1-ссылки, включая абсолютные адреса, диапазоны и имена
  // листов с экранированным апострофом. Не выдаём содержимое строк за ссылки.
  function sources(book, index, formula) {
    const refs=[], seen=new Set(), ranges=[];
    let scanned=0;
    let limited=false, unknown=false;
    const text=formula.slice(0,16384).replace(/"(?:[^"]|"")*(?:"|$)/g, '""');
    if (/[\[\]]/.test(text)) return {refs,note:"Внешние и структурированные ссылки не раскрываются."};
    if (text.includes("#ССЫЛКА!") || text.includes("#REF!")) unknown=true;
    const token=/(?:^|[=+\-*/^&<>,:;%(\s@])(?:'((?:[^']|'')+)'!|([\p{L}\d_.]+)!)?(\$?[a-z]{1,3}\$?[1-9]\d{0,6}(?:\s*:\s*\$?[a-z]{1,3}\$?[1-9]\d{0,6})?)(?![\p{L}\d_.$!:]|\s*\()/giu;
    for (const match of text.matchAll(token)) {
      if (++scanned>64) { limited=true; break; }
      if (match[0][0] === ":") { unknown = true; continue; } // не интерпретируем 3D-ссылки
      const name = match[1]?.replaceAll("''","'") ?? match[2];
      const i = name == null ? index : findSheet(book,name);
      const box = area(match[3]);
      if (i<0 || !box) { unknown=true; continue; }
      if (refs.length===12 || ranges.length===12) { limited=true; break; }
      const {top,bottom,left,right}=box;
      if (top!==bottom || left!==right) ranges.push(match[3].replaceAll("$",""));
      let examined=0;
      next: for (let r=top; r<=bottom; r++) for (let c=left; c<=right; c++) {
        if (++examined>24 || refs.length===12) { limited=true; break next; }
        const ref=xlRef(c,r), key=i+":"+ref;
        if (!seen.has(key)) {
          refs.push({i,ref,c,r,label:(i===index?"":book.sheets[i].name+"!")+ref});
          seen.add(key);
        }
      }
    }
    const note = [limited || formula.length>16384 ? "Показаны первые ссылки." : "",
      unknown ? "Часть ссылок не распознана." : "",
      !refs.length && !unknown ? "Прямых ссылок A1 не найдено." : ""].filter(Boolean).join(" ");
    return {refs,ranges,note};
  }

  const formulaText = cell => cell?.f && cell.raw?.startsWith("=") ? cell.raw : "";
  const result = cell => cell?.v ?? "";
  const display = cell => result(cell) || formulaText(cell) || (cell?.f ? "ƒx" : "");
  const hasNumber = cell => Number.isFinite(cell?.num);
  const numberText = cell => String(cell.num).replace(".",",");
  function inspect(book,index,ref,{drafts,go,back}={}) {
    const sheet=book.sheets[index], cell=sheet.cells[ref], draft=drafts?.[index]?.[ref];
    const raw = draft ?? formulaText(cell);
    const isFormula=draft!=null ? draft.startsWith("=") : !!cell?.f;
    const spill=arrayMap(sheet)?.[toKey(xlPos(ref))];
    const value = draft ?? result(cell);
    const kind = draft != null ? "Правка" : spill===unknownArray ? "Значение" : spill ? "Результат массива" :
      !value ? "Пустая ячейка" : hasNumber(cell) ? "Число" :
      ({boolean:"Логическое значение",error:"Ошибка Excel",date:"Дата"})[cell.valueType] || "Текст";
    const text = v => `<span class="xr-text" title="${esc(short(v,800))}">${esc(short(v,160))}</span>`;
    const parts = back ? ['<button type="button" class="btn sm" data-xr-back>← Назад</button>'] : [];
    if (!go) parts.push(`<b>${ref}</b>`);
    if (isFormula) {
      parts.push(`<strong>${cell?.shared && draft==null ? "Общая формула" : "Формула"}</strong>`);
      if (!go || !raw) parts.push(`<code>${esc(raw || "Текст формулы недоступен")}</code>`);
      parts.push(draft!=null ? "Правка без пересчёта" :
        value ? "Сохранённый результат: " + text(value) : "Нет сохранённого результата");
    } else {
      parts.push(`<strong>${kind}</strong>`);
      if (value) parts.push(text(value));
      if (spill && spill!==unknownArray && draft==null) {
        const anchor=fromKey(spill-1), expr=formulaText(sheet.cells[anchor]);
        if (expr) parts.push("Источник: "+text(anchor+" · "+expr));
      }
    }
    if (draft==null && hasNumber(cell) && numberText(cell)!==value) parts.push("Исходное число: "+text(numberText(cell)));
    if (isFormula && raw) {
      const {refs,ranges,note}=sources(book,index,raw);
      if (refs.length) parts.push("Источники"+(ranges?.length?" ("+esc(ranges.join(", "))+")":"")+":");
      for (const {i,ref:addr,c,r,label} of refs) {
        const sh=book.sheets[i], source=sh.cells[addr];
        const outside=r>maxRows || c>=maxCols;
        const val=outside ? "за пределами просмотра" :
          (drafts?.[i]?.[addr] ?? display(source)) || "пусто";
        const caption=esc(short(label,65)+" · "+short(val,42));
        const title=esc(short(label+" · "+val,400));
        parts.push(go && !outside && r<=sh.rows && c<sh.cols && sh.heights[r]!==0 ?
          `<button type="button" class="xr-source" title="${title}" data-xr-sheet="${i}" data-xr-ref="${addr}">${caption}</button>` :
          `<span class="xr-source" title="${title}">${caption}</span>`);
      }
      if (note) parts.push(note);
    }
    return parts.join(" ");
  }

  function attach(body,st,drawSheet) {
    const bar=$(".dv-fbar",body);
    bar.insertAdjacentHTML("beforeend",'<button type="button" class="btn sm lock-ok" id="xlCompare">Сравнить Excel</button>');
    bar.insertAdjacentHTML("afterend",'<div class="xr-inspector" aria-live="polite"></div>');
    const info=$(".xr-inspector",body), history=(st.xlHistory ||= []);
    $("#xlCompare",bar).onclick = () => {
      if (Object.values(st.cells).some(ch=>Object.keys(ch).length))
        return toast("Сначала сохраните правки или откройте копию: сравниваются файлы с диска.");
      openCompare(st.M,st.sheet);
    };
    info.onclick = e => {
      const btn=e.target.closest("button");
      if (!btn) return;
      let target;
      if (btn.hasAttribute("data-xr-back")) target=history.pop();
      else if (btn.dataset.xrRef) {
        history.push({sheet:st.sheet,ref:st.sel});
        if (history.length>24) history.shift();
        target={sheet:+btn.dataset.xrSheet,ref:btn.dataset.xrRef};
      }
      if (!target || !st.M.sheets[target.sheet]) return;
      st.sheet=target.sheet;
      st.sel=target.ref;
      const sh=st.M.sheets[st.sheet];
      st.rowsShown=Math.min(sh.rows,Math.max(400,xlPos(st.sel).r));
      drawSheet();
      if (!$(".dv-grid td.on",body)) {
        const panel=$(".xr-inspector",body);
        panel.innerHTML=(history.length?'<button type="button" class="btn sm" data-xr-back>← Назад</button> ':"")+
          esc(st.sel)+" скрыта или входит в объединённую область.";
        st.sel=null;
      }
    };
    return ref => { info.innerHTML=inspect(st.M,st.sheet,ref,{drafts:st.cells,go:true,back:history.length>0}); };
  }

  const labels = ["Совпадает", "Разные значения", "Разные формулы", "Число вместо формулы из эталона",
    "Нет в работе", "Нет в эталоне", "Разные типы ячеек", "Разные сохранённые результаты",
    "Разные типы значений", "Нельзя сверить текст формулы", "В одной из книг нет сохранённого результата"];
  function difference(a,b,array) {
    const blank=c=>!c?.f && !result(c) && !hasNumber(c);
    if (blank(a)) return blank(b) ? 0 : 5;
    if (blank(b)) return 4;
    if (a.f && !b.f && hasNumber(b) && !array && formulaText(a)) return 3;
    if (!!a.f !== !!b.f) return 6;
    if (a.f && (!formulaText(a) || !formulaText(b))) return 9;
    if (a.f && a.raw !== b.raw) return 2;
    if (a.f && !!result(a)!==!!result(b)) return 10;
    if (a.valueType!==b.valueType || hasNumber(a)!==hasNumber(b)) return a.f ? 7 : 8;
    if (hasNumber(a) ? a.num!==b.num : result(a)!==result(b)) return a.f ? 7 : 1;
    return 0;
  }
  function differences(a,b,box) {
    const flags=new Uint8Array(maxRows*maxCols), keys=[], arrays=arrayMap(b);
    let numbers=0;
    for (const sheet of [a,b]) {
      for (const addr in sheet.cells) {
        if (sheet===b && Object.hasOwn(a.cells,addr)) continue;
        const p=xlPos(addr);
        if (p.r<box.top || p.r>box.bottom || p.c<box.left || p.c>box.right) continue;
        const k=toKey(p);
        const reason=difference(a.cells[addr],b.cells[addr],arrays?.[k]);
        if (reason) { flags[k]=reason; keys.push(k); if(reason===3) numbers++; }
      }
    }
    keys.sort((x,y)=>x-y);
    return {flags,keys,numbers};
  }

  // У обоих листов одно адресное пространство и одинаковая геометрия, даже
  // при разных ширинах колонок, объединениях и скрытых строках оригиналов.
  // В DOM попадает только окно просмотра с небольшим запасом по краям.
  function mountGrid(panes,books,indices,box,diff,modal) {
    const sheets=books.map((book,i)=>book.sheets[indices[i]]);
    const rows=Math.min(maxRows,Math.max(box.bottom,...sheets.map(s=>s.rows)));
    const cols=Math.min(maxCols,Math.max(box.right+1,...sheets.map(s=>s.cols)));
    const rowH=30, colW=132, gutter=48;
    const grids=panes.map(p=>$(".xr-scroll",p));
    const formulas=$("#xrFormulas",modal), status=$("#xrCurrent",modal);
    const prev=$("#xrPrev",modal), next=$("#xrNext",modal), numbers=$("#xrNumbers",modal);
    const [left,right]=grids;
    // scroll публикуется асинхронно. Запоздалое событие из второй панели
    // не должно отменять уже начавшееся движение в первой.
    const expected=new WeakMap();
    function position(g) { return g.scrollLeft+":"+g.scrollTop; }
    let selected="", frame=0;
    for (const grid of grids) {
      grid.setAttribute("aria-rowcount", rows);
      grid.setAttribute("aria-colcount", cols);
      grid.innerHTML=`<div class="xr-canvas" style="width:${cols*colW+gutter}px;height:${(rows+1)*rowH}px;--xr-h:${rowH}px;--xr-w:${colW}px;--xr-g:${gutter}px">
        <div class="xr-data"></div><div class="xr-columns"></div><div class="xr-rows"></div><div class="xr-corner"></div></div>`;
    }
    const last=["",""];
    function paint(force=false) {
      grids.forEach((g,i)=>{
        const x=g.scrollLeft, y=g.scrollTop;
        const x0=Math.max(0,Math.floor(x/colW)-2), y0=Math.max(1,Math.floor(y/rowH)-1);
        const x1=Math.min(cols,Math.ceil((x+g.clientWidth)/colW)+2);
        const y1=Math.min(rows,Math.ceil((y+g.clientHeight)/rowH)+2);
        const head=$(".xr-columns",g), side=$(".xr-rows",g), data=$(".xr-data",g);
        head.style.transform=`translate(${gutter+x0*colW}px,${y}px)`;
        side.style.transform=`translate(${x}px,${y0*rowH}px)`;
        $(".xr-corner",g).style.transform=`translate(${x}px,${y}px)`;
        const stamp=[x0,y0,x1,y1].join("/");
        if (!force && stamp===last[i]) return;
        last[i]=stamp;
        let cells="", labelsX="", labelsY="";
        for (let c=x0;c<x1;c++) {
          const hidden=sheets[i].widths[c]===0;
          labelsX+=`<span role="columnheader">${xlCol(c)}${hidden?" · скрыт":""}</span>`;
        }
        for (let r=y0;r<=y1;r++) {
          const hidden=sheets[i].heights[r]===0;
          labelsY+=`<span role="rowheader"${hidden?' title="Скрытая строка"':""}>${r}${hidden?"*":""}</span>`;
          cells+=`<div role="row" aria-rowindex="${r}">`;
          for (let c=x0;c<x1;c++) {
            const ref=xlRef(c,r), cell=sheets[i].cells[ref];
            const reason=diff.flags[toKey({c,r})];
            const value=(formulas.checked && formulaText(cell)) || display(cell);
            const marker=reason===3 ? "!" : reason ? "≠" : "";
            const title=[ref, reason ? labels[reason] : "", cell?.f?"Формула":"", short(value,360)].filter(Boolean).join(" · ");
            cells+=`<span role="gridcell" data-xr-cell="${ref}" aria-colindex="${c+1}" aria-selected="${ref===selected}"
              class="xr-cell${reason?" xr-diff":""}${reason===3?" xr-replaced":""}" title="${esc(title)}" aria-label="${esc(title)}">${marker?`<b>${marker}</b>`:""}${cell?.f?'<i>ƒx</i>':""}${esc(short(value,100))}</span>`;
          }
          cells+="</div>";
        }
        data.style.transform=`translate(${gutter+x0*colW}px,${y0*rowH}px)`;
        head.innerHTML=labelsX;
        side.innerHTML=labelsY;
        data.innerHTML=cells;
      });
    }
    function sync(source,programmatic=false) {
      if (!programmatic && expected.get(source)===position(source)) return;
      expected.set(source,position(source));
      const other=source===left ? right : left;
      if (Math.abs(source.scrollTop-other.scrollTop)>.5) other.scrollTop=source.scrollTop;
      if (Math.abs(source.scrollLeft-other.scrollLeft)>.5) other.scrollLeft=source.scrollLeft;
      expected.set(other,position(other));
      if (!frame) frame=requestAnimationFrame(()=>{frame=0;paint();});
    }
    function select(ref,jump=true) {
      const {r,c}=xlPos(ref);
      selected=ref;
      const reason=diff.flags[toKey({r,c})];
      const inRange=r>=box.top && r<=box.bottom && c>=box.left && c<=box.right;
      status.textContent=ref+" · "+(inRange?labels[reason]:"вне диапазона сравнения");
      status.classList.toggle("xr-warn",reason===3);
      if (jump) {
        const x=c*colW, y=(r-1)*rowH;
        if (x<left.scrollLeft || x+colW+gutter>left.scrollLeft+left.clientWidth) left.scrollLeft=Math.max(0,x-colW,Math.min(x,x+colW+gutter-left.clientWidth));
        if (y<left.scrollTop || y+2*rowH>left.scrollTop+left.clientHeight) left.scrollTop=Math.max(0,y-rowH*2,Math.min(y,y+2*rowH-left.clientHeight));
        sync(left,true);
      }
      panes.forEach((pane,i)=>{
        const detail=$(".xr-detail",pane);
        detail.innerHTML=inspect(books[i],indices[i],ref);
        detail.scrollTop=0;
      });
      paint(true);
    }
    function change(offset,substitutions=false) {
      const key=toKey(xlPos(selected)), keys=diff.keys;
      if (!keys.length) return;
      let lo=0, hi=keys.length;
      while (lo<hi) {
        const mid=(lo+hi)>>1;
        if (keys[mid]<key || (keys[mid]===key && offset>0)) lo=mid+1; else hi=mid;
      }
      let i=lo+(offset<0?-1:0);
      for (let step=0;step<keys.length;step++,i+=offset) {
        const k=keys[(i+keys.length)%keys.length];
        if (!substitutions || diff.flags[k]===3) return select(fromKey(k));
      }
    }
    for (const g of grids) {
      g.onscroll=()=>sync(g);
      g.onclick=e=>{
        const target=e.target.closest("[data-xr-cell]");
        if (target) { g.focus({preventScroll:true}); select(target.dataset.xrCell,false); }
      };
      g.onkeydown=e=>{
        const p=xlPos(selected);
        if (e.key==="ArrowLeft") p.c--;
        else if (e.key==="ArrowRight") p.c++;
        else if (e.key==="ArrowUp") p.r--;
        else if (e.key==="ArrowDown") p.r++;
        else return;
        e.preventDefault();
        select(xlRef(Math.max(0,Math.min(cols-1,p.c)),Math.max(1,Math.min(rows,p.r))));
      };
    }
    formulas.onchange=()=>paint(true);
    prev.onclick=()=>change(-1); next.onclick=()=>change(1);
    numbers.onclick=()=>change(1,true);
    prev.disabled=next.disabled=!diff.keys.length;
    numbers.disabled=!diff.numbers;
    numbers.textContent="Числа вместо формул: "+diff.numbers;
    select(diff.keys.length ? fromKey(diff.keys[0]) : xlRef(box.left,box.top));
    let width=left.clientWidth, height=left.clientHeight;
    const observer=new ResizeObserver(()=>{
      if (!modal.isConnected || (width===left.clientWidth && height===left.clientHeight)) return;
      const {r,c}=xlPos(selected);
      const oldX=c*colW-left.scrollLeft, oldY=(r-1)*rowH-left.scrollTop;
      const visible=oldX>=0 && oldX+colW+gutter<=width && oldY>=0 && oldY+2*rowH<=height;
      width=left.clientWidth; height=left.clientHeight;
      if (visible) select(selected);
      else { sync(left,true); paint(true); }
    });
    grids.forEach(g=>observer.observe(g));
    return ()=>{
      observer.disconnect();
      cancelAnimationFrame(frame);
      formulas.onchange=prev.onclick=next.onclick=numbers.onclick=null;
      for (const g of grids) {
        g.onscroll=g.onclick=g.onkeydown=null;
        g.replaceChildren();
      }
    };
  }

  function openCompare(opened,index) {
    const fromTask=opened.task && !opened.work;
    const books=fromTask ? [opened,null] : [null,opened];
    const titles=["Эталон","Работа"];
    const previous=document.activeElement, modal=document.createElement("div");
    modal.className="modal-veil xr-veil on";
    modal.innerHTML=`<section class="modal xr-modal" role="dialog" aria-modal="true" aria-labelledby="xrTitle">
      <div class="xr-header"><h2 id="xrTitle">Сравнение Excel</h2><span class="small muted">Только чтение · Синхронная прокрутка</span>
        <button type="button" class="btn sm" id="xrClose">Закрыть</button></div>
      <div class="xr-options">
        <label>Диапазон <input class="input sm" id="xrRange" maxlength="28" placeholder="Весь лист" spellcheck="false" aria-describedby="xrHint"></label>
        <button class="btn sm primary" type="button" id="xrApply">Сравнить</button>
        <label><input class="cbx" type="checkbox" id="xrFormulas"> Показывать формулы</label>
        <label><input class="cbx" type="checkbox" id="xrManual"> Выбрать разные листы</label>
      </div>
      <div class="xr-stage">${titles.map((title,i)=>`<section class="xr-pane" aria-label="${title}">
        <div class="xr-files"><b>${title}</b><span class="xr-name"></span>
          <button type="button" class="btn sm" id="xrFile${i}">Выбрать файл</button></div>
        <label class="xr-sheet">Лист <select class="select input sm" id="xrSheet${i}"></select></label>
        <div class="xr-scroll" tabindex="0" role="grid" aria-label="${title} · ячейки"></div>
        <div class="xr-detail" tabindex="0"></div>
      </section>`).join("")}</div>
      <p class="xr-notice" id="xrNotice" role="status"></p>
      <div class="xr-footer">
        <strong id="xrSummary"></strong>
        <button type="button" class="btn sm" id="xrPrev" title="Предыдущее отличие" aria-label="Предыдущее отличие">↑</button>
        <button type="button" class="btn sm" id="xrNext" title="Следующее отличие" aria-label="Следующее отличие">↓</button>
        <button type="button" class="btn sm" id="xrNumbers" title="К следующему числу вместо формулы">Числа вместо формул</button>
        <span id="xrCurrent" aria-live="polite"></span>
      </div>
      <div id="xrHint" class="small muted">Диапазон: например, B2:F20. Сравниваются значения, текст формул и сохранённые результаты, без пересчёта и оформления. Скрытые строки (*) и столбцы раскрыты.</div>
    </section>`;
    document.body.append(modal);
    const get=sel=>$(sel,modal);
    const panes=$$(".xr-pane",modal), range=get("#xrRange"), notice=get("#xrNotice");
    const selectors=panes.map(p=>$("select",p)), manual=get("#xrManual");
    const buttons=panes.map(p=>$("button",p));
    let stop, lastSide=fromTask?0:1;
    const close=()=>{
      stop?.();
      window.removeEventListener("keydown",key,true);
      modal.remove();
      previous?.focus({preventScroll:true});
    };
    function key(e) {
      if (e.key==="Escape") { e.preventDefault(); e.stopPropagation(); close(); }
      if ((e.ctrlKey || e.metaKey) && /^(s|ы)$/i.test(e.key)) { e.stopPropagation(); e.preventDefault(); }
      if (e.key!=="Tab") return;
      const targets=$$('button:enabled,input:enabled,select:enabled,[tabindex="0"]',modal);
      const first=targets[0], last=targets.at(-1);
      if (e.shiftKey && e.target===first) { e.preventDefault(); last.focus(); }
      if (!e.shiftKey && e.target===last) { e.preventDefault(); first.focus(); }
    }
    get("#xrClose").onclick=close;
    modal.onmousedown=e=>{ if (e.target===modal) close(); };
    window.addEventListener("keydown",key,true);

    function clear(message="") {
      stop?.(); stop=null;
      notice.textContent=message;
      get("#xrCurrent").textContent="";
      get("#xrSummary").textContent="";
      get("#xrPrev").disabled=get("#xrNext").disabled=get("#xrNumbers").disabled=true;
      get("#xrNumbers").textContent="Числа вместо формул";
      for (const pane of panes) {
        $(".xr-detail",pane).replaceChildren();
        $(".xr-scroll",pane).tabIndex=-1;
      }
    }
    function refresh() {
      clear();
      range.removeAttribute("aria-invalid");
      if (!books[0] || !books[1]) return clear(books[0] ? "Выберите файл работы справа." : "Выберите файл эталона слева.");
      const indices=selectors.map(s=>+s.value);
      if (indices.includes(-1)) return clear(manual.checked ? "Выберите лист в каждой книге." :
        "Однозначного совпадения по имени нет. Выберите другой лист или отметьте «Выбрать разные листы» и укажите пару вручную.");
      const [a,b]=books.map((book,i)=>book.sheets[indices[i]]);
      const box=range.value.trim() ? area(range.value) :
        {top:1,left:0,bottom:Math.max(a.rows,b.rows),right:Math.max(a.cols,b.cols)-1};
      if (!box || box.bottom>maxRows || box.right>=maxCols) {
        range.setAttribute("aria-invalid","true");
        return clear("Укажите ячейку или прямоугольный диапазон от A1 до "+xlRef(maxCols-1,maxRows)+", например B2:D12.");
      }
      if (a.truncated || b.truncated) notice.textContent="Сравниваем только область просмотра до "+xlRef(maxCols-1,maxRows)+". В книге есть данные за её пределами.";
      const diff=differences(a,b,box);
      get("#xrSummary").textContent="Отличий: "+diff.keys.length;
      for (const pane of panes) $(".xr-scroll",pane).tabIndex=0;
      stop=mountGrid(panes,books,indices,box,diff,modal);
    }
    function align(i) {
      const other=1-i;
      const sheet=books[i]?.sheets[+selectors[i].value];
      if (!sheet) return refresh();
      lastSide=i;
      if (!manual.checked && books[other]) selectors[other].value=String(findSheet(books[other],sheet.name));
      refresh();
    }
    manual.onchange=()=>align(lastSide);
    range.oninput=()=>{ range.removeAttribute("aria-invalid"); clear("Нажмите «Сравнить» или Enter, чтобы применить диапазон."); };
    range.onkeydown=e=>{ if(e.key==="Enter") { e.preventDefault(); refresh(); } };
    get("#xrApply").onclick=refresh;

    function showFile(i,chosen) {
      const book=books[i], select=selectors[i], label=$(".xr-name",panes[i]);
      const name=window.BlindReview?.active() ? "Файл выбран" : book?.name || "Книга Excel";
      label.textContent=book ? name : "Нет файла";
      label.title=label.textContent;
      buttons[i].textContent=book ? "Изменить" : "Выбрать файл";
      select.innerHTML='<option disabled value="-1">Нет пары</option>'+(book?.sheets || []).map((s,k)=>
        `<option value="${k}">${esc(s.name)}${s.hidden?" (скрыт)":""}</option>`).join("");
      select.disabled=!book;
      select.value=String(book ? chosen : -1);
      select.onchange=()=>align(i);
    }
    for (const i of [0,1]) {
      showFile(i,index);
      buttons[i].onclick=async()=>{
        const other=1-i;
        try {
          buttons.forEach(b=>b.disabled=true);
          const [path]=await pickFiles({multiple:false,title:titles[i]+" · Excel",
            only:[{name:"Книга Excel",extensions:["xlsx","xlsm","xltx"]}]});
          if (!path || !modal.isConnected) return;
          if (!/\.(xlsx|xlsm|xltx)$/i.test(path)) throw Error("Выберите .xlsx, .xlsm или .xltx.");
          if (path===books[other]?.path) throw Error("Выберите другую книгу: этот файл уже открыт в соседней панели.");
          buttons[i].textContent="Читаю книгу…";
          buttons[i].setAttribute("aria-busy","true");
          const book=await api("doc_view",{path});
          if (!modal.isConnected) return;
          if (book.kind!=="xlsx" || !book.sheets?.length) throw Error("В этой книге нет доступных листов.");
          books[i]=book;
          showFile(i,0);
          align(books[other] && +selectors[other].value>=0 ? other : i);
        } catch(e) {
          if (modal.isConnected) notice.textContent="Не удалось выбрать книгу. "+(window.BlindReview?.active() ? "Проверьте файл Excel." : String(e));
        } finally {
          buttons[i].removeAttribute("aria-busy");
          buttons[i].textContent=books[i] ? "Изменить" : "Выбрать файл";
          buttons.forEach(b=>b.disabled=false);
        }
      };
    }
    refresh();
    buttons[1-lastSide].focus();
  }
  return {attach};
})();
