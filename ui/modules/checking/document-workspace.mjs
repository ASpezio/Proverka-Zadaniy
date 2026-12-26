import { createPptReference } from "./ppt-reference-controls.mjs";
import { createPictureGallery } from "./picture-gallery.mjs";
import { createOfficeRenderer } from "./office-renderer.mjs";
import { xlCol, xlRef, xlPos, xlPreviewMerges } from "./workbook-grid.mjs";
import { mdToHtml } from "../passive-markdown.mjs";

// IPC, подтверждения и состояние принадлежат оболочке. Модуль не запускает
// просмотрщик при импорте и не читает глобальные переменные главного окна.
export function createDocumentWorkspace({
  $, $$, trimText, esc, S, ICON, SND, settings, works, api, refresh, rerender,
  askConfirm, simpleModal, mountKeyboardDialog, closeDrawer, copyText, toast, pickSave, showSavedResult,
  BlindReview, DrawioPreview, ExcelReview, LegacyOfficeView, accessPreview, b64ToBytes,
  labOption, labTable, markCriterion, openRemarkCell, openWorkPhotoEditor, pdfPageText, showErrorCell,
}) {
  const renderer = createOfficeRenderer({ $, $$, trimText, esc });
  const { dvAlign, dvColor, dvDrawWord, dvOrig, dvParaEdits, dvSlide, placeDrawings } = renderer;
  const { photoPath, stopThumbnails, workThumbnails, openPictures } = createPictureGallery({
    $, $$, trimText, esc, ICON, api, openWorkPhotoEditor, settings, toast,
  });

  function accessViewer(root, db) {
    const tabs = ["Таблицы", "Связи (Схема данных)", "SQL-запросы", "Формы", "Отчёты"];
    let stop;
    const table = (heads, rows) => labTable(heads, rows.map(row =>
      `<tr>${row.map(v=>`<td>${v == null ? '<span class="muted">NULL</span>' : esc(v)}</td>`).join("")}</tr>`).join(""));
    function draw(tab, index = 0, objectName) {
      stop?.();
      const t = db.tables[index];
      let html = tab >= 3 ? '<div data-db-object></div>' : "";
      if (tab===0) html = !t ? "Нет локальных пользовательских таблиц" :
        `<label class="field"><span>Первые 100 записей · ${esc(db.driver)}</span><select id="dbTable" class="input select">${db.tables.map((x,i)=>labOption(i,x.name,index)).join("")}</select></label>
       ${table(t.fields.map(f=>f.name+" · "+f.type), t.rows)}`;
      if (tab===1) html = db.relations.length ? table(["Главная таблица и поле","Зависимая таблица и поле","Связь","Целостность"],
        db.relations.map(r=>[r.from,r.to,r.type,r.integrity?"Да":"Нет"])) : "Связей нет";
      if (tab===2) html = db.queries.map((q,i)=>`<h3 data-db-query="${i}">${esc(q.name)}</h3><pre class="edu-sql">${esc(q.sql)}</pre>`).join("") || "Сохранённых запросов нет";
      if (db.read_error && tab < 3) html = `<p class="small">${esc(db.read_error)}. Для просмотра макета из базы откройте «Формы» или «Отчёты».</p>`;
      root.innerHTML=`<div class="card edu-panel"><div class="section-actions">${tabs.map((s,i)=>`<button class="btn sm ${i===tab?"primary":""}" data-db-tab="${i}">${s}</button>`).join("")}</div>${html}</div>`;
      if (tab >= 3) stop = accessPreview.open($("[data-db-object]",root), db, tab === 3, objectName);
      if (objectName) {
        root.scrollTop = 0;
        const title = tab === 2 && $$("[data-db-query]",root)[index];
        if (title) { title.classList.add("wk-match"); title.scrollIntoView({block:"center"}); }
      }
      $$("[data-db-tab]",root).forEach(b=>{b.setAttribute("aria-pressed", String(+b.dataset.dbTab===tab));b.onclick=()=>draw(+b.dataset.dbTab);});
      $("#dbTable",root)?.addEventListener("change",e=>draw(0,+e.target.value));
    }
    draw(0);
    return {stop:() => stop?.(), show:({tab,index,name}) => draw(tab,index,name)};
  }

  // Общий просмотрщик. В карточке — панель чтения, в отдельном окне — редактор.
  async function openDocView(path, { title = "", criterion = null, sourceText = "", targetCell = null, inline = null, onClose = null, originalConfirmed = false } = {}) {
    if (!originalConfirmed && BlindReview.active() && works().some(w=>w.path===path || w.source_paths?.includes(path))) {
      if (!await askConfirm("В оригинале видны текст, изображения и свойства файла. Они могут раскрыть имя студента.", {title:"Показать оригинал?",ok:"Открыть оригинал"})) return;
      title = BlindReview.redact(title) || "Работа";
    }
    const owner = !inline && !criterion && works().find(w => w.pages && (w.path === path || w.source_paths?.includes(path)));
    async function gallery() {
      if (owner) {
        try {
          const work = await api("work", {id:owner.id});
          if (work.page_list?.length) {
            openPictures(work, Math.max(0, work.page_list.findIndex(p => p.src === path)));
            return;
          }
        } catch (e) { toast(String(e), "err"); }
      }
      if (photoPath(path)) {
        const name = title || path.split(/[\\/]/).pop();
        openPictures({name, text:sourceText, page_list:[{src:path, name}]});
      }
    }
    if (!inline && !criterion && (photoPath(path) || (owner && /\.tiff?$/i.test(path)))) return gallery();
    const m = document.createElement("div");
    const heading = `<div class="dv-title">${inline ? "" : `<h2>${esc(title || path.split(/[\\/]/).pop())}</h2>`}<span class="small muted" id="dvSub"></span></div>
      <div class="dv-tools" id="dvTools"></div>`;
    const content = '<p class="lo-notice" hidden></p><div class="dv-body" id="dvBody" tabindex="0" aria-label="Страницы документа"><div class="thinking"><div class="spinner"></div><span>Открываю документ…</span></div></div>';
    if (inline) {
      m.className = "wk-viewer";
      m.innerHTML = `<div class="dv-head">${heading}</div>${content}`;
      inline.root.replaceChildren(m);
    } else {
      m.className = "modal-veil dv-veil";
      m.innerHTML = `<div class="modal dv-modal" role="dialog" aria-modal="true">
      <div class="dv-head"><div class="dv-head-main">${heading}
        ${owner ? `<button class="btn sm" id="dvGallery">Фото и текст · ${esc(owner.pages)}</button>` : ""}
        <button class="btn ghost sm" id="dvExt" title="Открыть в программе, назначенной для этого формата">В программе</button></div>
        <button class="btn ghost sm" id="dvClose" aria-label="Закрыть документ" title="Закрыть (Esc)">${ICON.x}</button></div>
      ${content}</div>`;
    }
    const st = { M: null, edit: false, dirty: false, hid: true, zoom: 1, sheet: 0, slide: 0, cells: {}, sel: null };
    try { st.hid = localStorage.getItem("dvHid") !== "0"; } catch (e) { /* нет хранилища */ }
    const body = $("#dvBody", m), tools = $("#dvTools", m);
    const key = (e) => {
      if (!m.contains(e.target) || e.defaultPrevented) return;
      if ((e.ctrlKey || e.metaKey) && (e.key === "s" || e.key === "ы")) { e.preventDefault(); if (st.dirty) save(); }
    };
    let closeDialog;
    let closing = false;
    const releasePdf = () => {
      const pdf = st.pdf;
      if (!pdf) return;
      pdf.drawId = (pdf.drawId || 0) + 1;
      const job = pdf.loading;
      pdf.loading = pdf.doc = null;
      if (job) Promise.resolve().then(() => job.destroy()).catch(() => {});
    };
    const dispose = () => {
      if (st.disposed) return;
      st.disposed = true;
      pptRef.dispose();
      document.removeEventListener("keydown", key, true);
      window.removeEventListener("resize", resize);
      // Сбои освобождения ресурсов не должны удерживать окно или фокус.
      if (st.access) Promise.resolve().then(() => st.access.stop()).catch(() => {});
      st.drawio?.stop();
      releasePdf();
    };
    const close = async () => {
      if (closing || st.disposed || st.saving) return;
      closing = true;
      try {
        if (st.dirty && !(await askConfirm("Изменения не сохранены. Закрыть без сохранения?", { ok: "Закрыть", cancel: "Вернуться" }))) return;
        closeDialog();
        dispose();
        onClose?.();
      } finally { closing = false; }
    };
    if (inline) inline.dispose = dispose;
    else {
      closeDialog = mountKeyboardDialog(m, {
        initial: "#dvClose", onEscape: close,
        // Escape у редактора ячейки или пометки сначала завершает ввод.
        canEscape: e => !m.contains(e.target) || !e.target.matches?.(".dv-pdftext, .dv-grid-wrap input, #dvFx:not([readonly])"),
      });
      document.addEventListener("keydown", key, true);
      $("#dvClose", m).onclick = close;
      $("#dvGallery", m)?.addEventListener("click", gallery);
      // Do not hand executable student source to the system file association.
      $("#dvExt", m).hidden=/\.(mdb|accdb|py|js|ts|sql|html?|ipynb)$/i.test(path);
      $("#dvExt", m).onclick = () => api("open_path", { path }).catch((e) => toast(String(e), "err"));
      m.addEventListener("mousedown", (e) => { if (e.target === m) close(); });
    }
    const markDirty = () => { if (!st.dirty) { st.dirty = true; drawTools(); } };

    const jumpToCriterion = () => {
      if (!criterion) return;
      const sub = $("#dvSub", m);
      sub.textContent = `${criterion.name} · ${criterion.points ?? "—"} из ${criterion.max ?? "—"}`;
      const root = $(".dv-page, .dv-grid, .dv-slide", body);
      if (markCriterion(root, criterion)) return;
      // PDF на холсте, сканы, фрагменты с других листов и недоступные оригиналы.
      body.innerHTML = '<div class="dv-paper"><div class="dv-page dv-plain"></div></div>';
      const page = $(".dv-page", body);
      page.style.whiteSpace = "pre-wrap";
      page.textContent = sourceText;
      sub.textContent += " · текст на момент проверки";
      if (!markCriterion(page, criterion)) {
        const note = document.createElement("p");
        note.className = "review";
        note.textContent = `Точного совпадения нет. Цитата модели — «${criterion.quote}»`;
        page.prepend(note);
      }
    };

    const pptRef = createPptReference({root:m, body, st, esc, api, askConfirm, b64ToBytes, draw:()=>drawSlides()});
    const load = async () => {
      pptRef.reset();
      try { st.M = inline ? {...inline.model, editable:false} : await api("doc_view", { path }); } catch (e) { if (st.disposed) return; if (criterion) return jumpToCriterion(); body.innerHTML = `<div class="ev"><span class="w bad"></span><div>${esc(String(e))}</div></div>`; return; }
      if (st.disposed) return;
      st.dirty = false; st.cells = {};
      const M = st.M;
      const old = LegacyOfficeView.active(M);
      const notice = $(".lo-notice", m);
      notice.hidden = !(old || M.sourceLabel);
      if (old || M.sourceLabel) {
        M.editable = false; st.edit = false;
        const badge = document.createElement("b");
        badge.textContent = "Только чтение";
        notice.replaceChildren(badge, String(M.note || "Упрощённое представление. Исходный файл не изменяется."));
      }
      if (M.kind === "pdf") releasePdf(); // После сохранения или отката читаем новую версию файла.
      if (inline && M.kind === "docx" && M.page?.w > 0) st.zoom = Math.max(.4,Math.min(1,(body.clientWidth - 32) / M.page.w));
      st.codeText = null;
      $("#dvSub", m).textContent = [M.sourceLabel || (old ? LegacyOfficeView.label(M) : { notebook:"Ноутбук Jupyter · только чтение", drawio:`Схема ${M.format || "Draw.io"} · только чтение`, access:"База данных Access · только чтение", docx: "документ Word", xlsx: "книга Excel", pptx: "презентация", pdf: "PDF", image: "изображение", text: "текст (только просмотр)", csv: "таблица CSV", code: "текстовый файл", html: "веб-страница" }[M.kind]), M.size ? `${(M.size / 1024).toFixed(M.size > 1e6 ? 0 : 1)} КБ` : "", M.work ? "работа студента" : M.task ? "файл задания" : ""].filter(Boolean).join(" · ");
      if (targetCell) {
        const cell = targetCell;
        targetCell = null;
        return openRemarkCell(st,body,cell,draw);
      }
      if (criterion) {
        // Показ цитаты только для чтения. Разметка никогда не попадёт в редактор.
        if (old || M.sourceLabel || ["docx", "text", "pptx", "xlsx", "csv"].includes(M.kind)) draw();
        jumpToCriterion();
      } else draw();
    };

    const drawTools = () => {
      if (criterion) return;
      const M = st.M; if (!M) return;
      const fmt = st.edit && !st.saving && (M.kind === "docx" || M.kind === "pptx");
      tools.innerHTML = `${M.editable ? `<button class="btn sm ${st.edit ? "primary" : ""}" id="dvEdit" title="Править текст прямо здесь">${st.edit ? "Правка включена" : "Править"}</button>` : !inline && !LegacyOfficeView.active(M) && (M.kind === "docx" || M.kind === "xlsx" || M.kind === "pptx") ? `<span class="small muted">файл только для чтения</span>` : ""}
      ${fmt ? `<span class="dv-fmt"><button class="btn sm ghost" data-cmd="bold" title="Жирный (Ctrl+B)"><b>Ж</b></button><button class="btn sm ghost" data-cmd="italic" title="Курсив (Ctrl+I)"><i>К</i></button><button class="btn sm ghost" data-cmd="underline" title="Подчёркнутый (Ctrl+U)"><u>Ч</u></button><button class="btn sm ghost" data-cmd="strikeThrough" title="Зачёркнутый"><s>З</s></button><button class="btn sm ghost" data-cmd="undo" title="Отменить (Ctrl+Z)">↶</button><button class="btn sm ghost" data-cmd="redo" title="Повторить (Ctrl+Y)">↷</button></span>` : ""}
      ${st.edit && M.kind === "pdf" ? `<span class="dv-fmt">${[["sel", "↖", "Выбрать, двигать (Delete — удалить)"], ["pen", "✎", "Ручка"], ["text", "T", "Надпись: щёлкните по месту на странице"], ["hl", "▮", "Маркер — выделить фрагмент"], ["wo", "▭", "Замазка — закрыть текст белым"]].map(([k, ic, t]) => `<button class="btn sm ${st.pdf.tool === k ? "primary" : "ghost"}" data-ptool="${k}" title="${t}">${ic}</button>`).join("")}</span>
        ${st.pdf.tool === "text" ? `<select class="select input sm" id="dvPsz" title="Размер надписи">${[10, 12, 14, 18, 24, 36].map((z) => `<option ${z === st.pdf.size ? "selected" : ""}>${z}</option>`).join("")}</select>` : ""}
        <span class="dv-fmt">${PDF_COLORS.map((c) => `<button class="dv-color ${st.pdf.color === c ? "on" : ""}" data-pcol="${c}" style="background:${c}" title="Цвет"></button>`).join("")}</span>` : ""}
      ${M.kind === "pdf" ? `<button class="btn sm ghost" id="dvPdfText" title="Текст страниц — чтобы скопировать">Текст</button>` : ""}
      ${M.kind === "docx" || M.kind === "pptx" ? `<label class="idea dv-chk" title="Белый, крошечный или «скрытый» текст — так прячут ловушки для нейросетей"><input type="checkbox" class="cbx" id="dvHid" ${st.hid ? "checked" : ""}><span>скрытый текст</span></label>` : ""}
      ${M.kind !== "drawio" && M.kind !== "access" && M.kind !== "xlsx" && M.kind !== "csv" ? `<span class="dv-zoom"><button class="btn sm ghost" id="dvZm" title="Мельче">−</button><span class="small">${Math.round(st.zoom * 100)}%</span><button class="btn sm ghost" id="dvZp" title="Крупнее">+</button></span>` : ""}
      ${M.editable ? `<button class="btn sm primary" id="dvSave" ${st.dirty ? "" : "disabled"}>Сохранить</button><button class="btn sm ghost" id="dvSaveAs" ${st.dirty ? "" : "disabled"} title="Сохранить исправленную копию, исходный файл не трогать">Сохранить как…</button>` : ""}`;
      $("#dvEdit", tools)?.addEventListener("click", () => {
        if (st.saving) return;
        pptRef.reset();
        st.edit = !st.edit;
        if (st.M.kind === "pdf" && st.pdf.doc) { drawTools(); body.classList.toggle("dv-editing", st.edit); drawPdf(); return; }
        if (st.edit && (st.M.kind === "code" || st.M.kind === "html")) st.codeTab = "code";
        draw();
      });
      $$("[data-cmd]", tools).forEach((b) => (b.onmousedown = (e) => { e.preventDefault(); document.execCommand("styleWithCSS", false, false); document.execCommand(b.dataset.cmd); markDirty(); }));
      $("#dvHid", tools)?.addEventListener("change", (e) => { st.hid = e.target.checked; try { localStorage.setItem("dvHid", st.hid ? "1" : "0"); } catch (x) { /* нет хранилища */ } body.classList.toggle("dv-showhid", st.hid); });
      $("#dvZm", tools)?.addEventListener("click", () => { st.zoom = Math.max(0.5, +(st.zoom - 0.1).toFixed(2)); draw(); });
      $("#dvZp", tools)?.addEventListener("click", () => { st.zoom = Math.min(2.5, +(st.zoom + 0.1).toFixed(2)); draw(); });
      $$("[data-ptool]", tools).forEach((b) => (b.onclick = () => { st.pdf.tool = b.dataset.ptool; st.pdf.sel = null; drawTools(); $$("svg.dv-pdfsvg", body).forEach((x) => { x.dataset.tool = st.pdf.tool; }); }));
      $("#dvPsz", tools)?.addEventListener("change", (e) => { st.pdf.size = +e.target.value; });
      $$("[data-pcol]", tools).forEach((b) => (b.onclick = () => { st.pdf.color = b.dataset.pcol; drawTools(); }));
      $("#dvPdfText", tools)?.addEventListener("click", async () => {
        const doc = st.pdf.doc; if (!doc || st.disposed) return;
        try {
          const parts = [];
          for (let i = 1; i <= Math.min(doc.numPages, 300) && !st.disposed; i++) parts.push(`— страница ${i} —\n` + pdfPageText(await (await doc.getPage(i)).getTextContent()));
          if (st.disposed) return;
          const txt = trimText(parts.join("\n\n"));
          const dlg = simpleModal("Текст PDF", `<textarea class="input" style="min-height:60vh;font-size:13px" readonly>${esc(txt || "В PDF нет текстового слоя — это скан. Текст распознаёт нейросеть при проверке.")}</textarea>`, {
            width: 820, foot: '<button class="btn" id="ptCopy">Копировать</button><span style="flex:1"></span><button class="btn ghost" id="ptClose">Закрыть</button>',
          });
          $("#ptClose", dlg.el).onclick = dlg.close;
          $("#ptCopy", dlg.el).onclick = () => { copyText(txt); toast("Скопировано"); };
        } catch (e) { if (!st.disposed) toast(String(e), "err"); }
      });
      $("#dvSave", tools)?.addEventListener("click", () => save());
      $("#dvSaveAs", tools)?.addEventListener("click", () => save(true));
    };

    const draw = () => {
      const M = st.M;
      drawTools();
      body.classList.toggle("dv-showhid", st.hid);
      body.classList.toggle("dv-editing", st.edit);
      if (M.kind === "access") st.access = accessViewer(body,M);
      else if (M.kind === "rtf" || M.kind === "odp") drawOpenContent();
      else if (M.kind === "drawio") { st.drawio?.stop(); st.drawio = DrawioPreview.mount(body,M); }
      else if (M.kind === "image") {
        const frames = M.frames || [M.src], i = st.rasterPage || 0;
        const nav = frames.length > 1 ? `<div class="section-actions"><button class="btn sm" data-frame-prev ${i ? "" : "disabled"}>Назад</button><span>Страница ${i+1} из ${frames.length}</span><button class="btn sm" data-frame-next ${i+1 === frames.length ? "disabled" : ""}>Далее</button></div>` : "";
        body.innerHTML = nav + `<img class="wk-image" alt="Страница ${i+1}" style="width:${st.zoom*100}%" src="${esc(frames[i])}">`;
        $("[data-frame-prev]",body)?.addEventListener("click",()=>{st.rasterPage=i-1;draw();});
        $("[data-frame-next]",body)?.addEventListener("click",()=>{st.rasterPage=i+1;draw();});
      }
      else if (M.kind === "legacy-doc") LegacyOfficeView.draw(body,st);
      else if (M.kind === "docx") dvDrawWord(body, st, markDirty);
      else if (M.kind === "pptx" || M.kind === "legacy-ppt") drawSlides();
      else if (M.kind === "xlsx" || M.kind === "csv") drawSheet();
      else if (M.kind === "notebook") drawNotebook();
      else if (M.kind === "code" || M.kind === "html") drawCode();
      else if (M.kind === "pdf") drawPdf();
      else body.innerHTML = `<div class="dv-paper" style="width:${800 * st.zoom}px"><div class="dv-page dv-plain" style="font-size:${15 * st.zoom}px">${esc(M.text || "").replace(/\n/g, "<br>") || `<p class="muted">Текста нет.</p>`}${(M.hidden || []).length ? `<h4>Скрытый текст</h4>${M.hidden.map((h) => `<p class="dv-hid">${esc(h)}</p>`).join("")}` : ""}</div></div>`;
    };

    // RTF presents only validated, escaped text runs; ODP is an explicitly
    // labelled text view per slide, not a reconstruction of Impress layout.
    const drawOpenContent = () => {
      const M = st.M;
      const run = r => {
        let text = esc(String(r.text || "")).replace(/\n/g,"<br>");
        for (const [bit, tag] of [[1,"b"],[2,"i"],[4,"u"],[8,"s"]]) if (r.fmt & bit) text = "<"+tag+">"+text+"</"+tag+">";
        return text;
      };
      let html = "", inTable = false;
      const nav = M.kind === "odp";
      if (nav) {
        const slide = M.slides[st.slide] || { paragraphs:[] };
        html = '<h3>Слайд '+(st.slide+1)+(slide.title ? ": "+esc(slide.title) : "")+"</h3>"+(slide.paragraphs.map(p=>"<p>"+esc(p)+"</p>").join("") || "<p>На слайде нет доступного текста.</p>");
      } else {
        for (const block of M.blocks || []) {
          if (block.cells) {
            if (!inTable) html+='<table class="dv-tbl"><tbody>';
            inTable=true; html+="<tr>"+block.cells.map(c=>"<td>"+c.map(run).join("")+"</td>").join("")+"</tr>";
          } else {
            if (inTable) { html+="</tbody></table>"; inTable=false; }
            html+="<p>"+(block.runs.map(run).join("") || "<br>")+"</p>";
          }
        }
        if (inTable) html+="</tbody></table>";
      }
      const picker = nav ? '<label>Слайд <select class="select input sm lock-ok" aria-label="Выбрать слайд">'+M.slides.map((s,i)=>'<option value="'+i+'"'+(i===st.slide?" selected":"")+'>'+(i+1)+(s.title?" · "+esc(s.title):"")+(s.hidden?" (скрыт)":"")+"</option>").join("")+"</select></label>" : "";
      body.innerHTML = '<div class="lo-view">'+picker+'<article class="lo-paper dv-page" style="font-size:'+Math.round(16*st.zoom)+'px;white-space:pre-wrap">'+(html || "<p>Нет доступного текста.</p>")+"</article></div>";
      const selector = body.querySelector("select");
      if (selector) selector.onchange=()=>{st.slide=Number(selector.value); drawOpenContent();body.querySelector("select")?.focus();};
    };

    const drawNotebook = () => {
      const cells = st.M.cells || [], i = Math.max(0, Math.min(st.nbCell || 0, cells.length-1)), cell=cells[i];
      body.innerHTML = '<div class="dv-paper dv-notebook"><div class="dv-page"><div class="dv-nb-nav"></div><p class="small muted dv-nb-note"></p><h3 class="dv-nb-title"></h3><div class="dv-nb-content"></div></div></div>';
      const page=$(".dv-page",body), nav=$(".dv-nb-nav",page), note=$(".dv-nb-note",page), dest=$(".dv-nb-content",page);
      page.style.fontSize=(14*st.zoom)+"px";
      note.textContent="Режим чтения. Код не запускается. Вывод сохранён автором."+(st.M.omitted ? " Графический и интерактивный вывод пропущен." : "");
      const labels={markdown:"Markdown",code:"Код",raw:"Текст"};
      $(".dv-nb-title",page).textContent=cell ? "Ячейка "+(i+1)+" · "+labels[cell.type] : "В ноутбуке нет ячеек";
      if(!cell) return;
      const select=document.createElement("select"); select.setAttribute("aria-label","Перейти к ячейке");
      cells.forEach((v,n)=>select.add(new Option((n+1)+" / "+cells.length+" · "+labels[v.type],n)));
      select.value=String(i); select.onchange=()=>{st.nbCell=Number(select.value);drawNotebook();$(".dv-nb-nav select",body).focus();}; nav.append(select);
      function block(s){const pre=document.createElement("pre");pre.style.whiteSpace="pre-wrap";pre.style.overflowWrap="anywhere";pre.textContent=s;dest.append(pre);}
      block(cell.source); (cell.outputs||[]).forEach(s=>{const h=document.createElement("h4");h.textContent="Сохранённый текстовый вывод";dest.append(h);block(s);});
    };

    const drawCode = () => {
      const M = st.M;
      if (st.codeText == null) st.codeText = M.text;
      const isMd = M.ext === "md" || M.ext === "markdown", isHtml = M.kind === "html", isJson = M.ext === "json" || M.ext === "ipynb";
      const canView = isMd || isHtml;
      if (!st.codeTab) st.codeTab = canView ? "view" : "code";
      if (!canView) st.codeTab = "code";
      const encName = { utf8bom: "UTF-8 с BOM", utf8: "UTF-8", cp1251: "Windows-1251", utf16le: "UTF-16", utf16be: "UTF-16 BE" }[M.enc] || M.enc;
      const fs = (14 * st.zoom).toFixed(1);
      body.innerHTML = `<div class="dv-codewrap">
      ${canView ? `<div class="seg dv-ctabs"><button class="${st.codeTab === "view" ? "on" : ""}" data-ctab="view">${isHtml ? "Читаемый вид" : "Просмотр"}</button><button class="${st.codeTab === "code" ? "on" : ""}" data-ctab="code">${isHtml ? "Код" : "Текст"}</button></div>` : ""}
      ${st.codeTab === "view" ? (isHtml ? `<iframe class="dv-frame" sandbox="" title="Просмотр страницы"></iframe>` : `<div class="dv-paper" style="width:${Math.round(820 * st.zoom)}px"><div class="dv-page dv-md" style="font-size:${fs}px">${mdToHtml(st.codeText, esc)}</div></div>`)
          : `<div class="dv-code" style="font-size:${fs}px"><pre class="dv-ln" aria-hidden="true"></pre><textarea class="dv-ta" spellcheck="${isMd || M.ext === "txt" ? "true" : "false"}" ${st.edit ? "" : "readonly"} wrap="${isMd || M.ext === "txt" ? "soft" : "off"}"></textarea></div>`}
      <div class="dv-cstat small muted"><span id="dvCs"></span>${isJson && st.edit ? ` <button class="btn sm ghost" id="dvJfmt">Выровнять JSON</button>` : ""}</div></div>`;
      $$("[data-ctab]", body).forEach((b) => (b.onclick = () => { st.codeTab = b.dataset.ctab; drawCode(); }));
      const stat = () => {
        const t = st.codeText;
        let extra = isHtml && st.codeTab==="view" ? " · Без скриптов, внешних ресурсов и авторских стилей" : "";
        if (isJson) { try { JSON.parse(t); extra = " · JSON без ошибок"; } catch (e) { extra = ` · ошибка JSON: ${e.message}`; } }
        $("#dvCs", body).textContent = `строк ${t.split("\n").length} · символов ${t.length} · ${encName}, ${M.eol === "crlf" ? "Windows (CRLF)" : "LF"}${extra}`;
      };
      if (st.codeTab === "view" && isHtml) {
        // Parse into an inert template, then reconstruct a passive fragment. No URLs,
        // styles, handlers, frames, or other active content from the submitted page.
        const input=document.createElement("template"), safe=document.createElement("div");
        input.innerHTML=st.codeText;
        const tags=new Set("article aside section header footer main nav h1 h2 h3 h4 h5 h6 p br hr ol ul li table thead tbody tfoot tr td th caption div span b i u em strong s small sub sup code pre blockquote dl dt dd figure figcaption".split(" "));
        const omit=new Set("head title script style link meta base object embed iframe svg math template noscript".split(" "));
        let inspected=0;
        function copy(src,to,depth) {
          if(depth>64 || inspected>32000) return;
          for(const node of src.childNodes) {
            if(++inspected>32000) break;
            if(node.nodeType===3) {to.append(document.createTextNode(node.textContent));continue;}
            if(node.nodeType!==1) continue;
            const name=node.localName.toLowerCase(); if(omit.has(name)) continue;
            if(name==="img"){if(node.alt)to.append(document.createTextNode("["+node.alt+"]"));continue;}
            const dest=tags.has(name)?document.createElement(name):to;
            if(dest!==to)to.append(dest);
            copy(node,dest,depth+1);
          }
        }
        copy(input.content,safe,0);
        $(".dv-frame", body).srcdoc='<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src \'none\'; base-uri \'none\'; form-action \'none\'"><title>Читаемая версия</title>'+safe.innerHTML;
      }
      const ta = $(".dv-ta", body);
      if (ta) {
        ta.value = st.codeText;
        const ln = $(".dv-ln", body);
        const lines = () => { const n = ta.value.split("\n").length; ln.textContent = Array.from({ length: n }, (_, i) => i + 1).join("\n"); };
        lines();
        ta.oninput = () => { st.codeText = ta.value; lines(); stat(); const d = st.codeText !== M.text; if (d !== st.dirty) { st.dirty = d; drawTools(); } };
        ta.onscroll = () => { ln.scrollTop = ta.scrollTop; };
        ta.onkeydown = (e) => {
          if (e.key === "Tab" && st.edit) {
            e.preventDefault();
            const a = ta.selectionStart, b = ta.selectionEnd, ind = /\t/.test(st.codeText) ? "\t" : "    ";
            ta.setRangeText(ind, a, b, "end"); ta.oninput();
          }
        };
      }
      $("#dvJfmt", body)?.addEventListener("click", () => {
        try { st.codeText = JSON.stringify(JSON.parse(st.codeText), null, 2); st.dirty = st.codeText !== M.text; drawTools(); drawCode(); } catch (e) { toast(`В JSON ошибка: ${e.message}`, "err"); }
      });
      stat();
    };

    const drawSlides = () => {
      const M = st.M;
      const legacy = M.kind === "legacy-ppt", narrow = body.clientWidth < 760;
      const inset = parseFloat(getComputedStyle(body).paddingLeft) + parseFloat(getComputedStyle(body).paddingRight);
      const avail = Math.max(120, body.clientWidth - inset - (narrow ? 2 : 200));
      const W = Math.round(Math.min(avail, 1100, Math.max(200, (body.clientHeight - (narrow ? 105 : 60)) / (M.ratio || .5625))) * st.zoom);
      const s = M.slides[st.slide];
      // Full text stays selectable even if a huge outline would generate too many DOM nodes.
      const denseText = legacy && !!s && (s.paragraphs.reduce((n,t)=>n+t.length,0)>65536 ||
        s.paragraphs.reduce((n,t)=>n+t.split("\n",513).length,0)>512);
      const hasLayout = !!s?.shapes.length && !denseText;
      const textMode = !st.edit && (st.pptText === true || (legacy && !hasLayout));
      const ref = !criterion && !legacy && !st.edit && !st.dirty && !!s;
      const shot = ref && pptRef.src();
      const slideWords=(shapes,out=[])=>{
        for(const sh of shapes||[]){
          if(sh.objectText)out.push(sh.objectText);
          else if(sh.children)slideWords(sh.children,out);
          for(const ps of [sh.paras,...(sh.rows||[]).flatMap(r=>r.map(c=>c.paras))]){
            if(ps)for(const p of ps){const t=(p.runs||[]).map(r=>r.t||"").join("");if(t.trim())out.push(t);}
          }
        }
        return out;
      };
      body.innerHTML = `<div class="dv-deck${narrow ? " dv-compact-deck" : ""}"><div class="dv-thumbs" role="group" aria-label="Слайды">${M.slides.map((x, i) => {
        const options=x.shapes.filter(sh=>!sh.template && sh.paras?.length);
        const first=(options.find(sh=>sh.ph==="title"||sh.ph==="ctrTitle") ||
          options.find(sh=>sh.paras.some(p=>p.runs?.some(r=>/[\p{L}\p{N}]{2}/u.test(r.t||"")))) || options[0])?.paras;
        const t = (x.title || (first ? trimText(first.slice(0,4).map((p) => (p.runs || []).slice(0,4).map((r) => (r.t || "").slice(0,60)).join("")).join(" ")) : "")).slice(0, 60);
        return `<button class="dv-thumb ${i === st.slide ? "on" : ""}" data-sl="${i}" aria-pressed="${i === st.slide}"><b>${i + 1}</b><span>${esc(t || "без текста")}</span>${x.hidden ? `<small class="muted">скрыт</small>` : ""}</button>`;
      }).join("")}</div>
      <div class="dv-stage">${s && !st.edit ? `<div class="lo-slide-status"><span>Слайд ${st.slide+1} из ${M.slides.length}${ref?" · "+(textMode?"Текст слайда":pptRef.label()):""}</span>${ref?pptRef.bar():""}${hasLayout || ref ? `<button class="btn sm ghost lock-ok" id="dvPptText" aria-pressed="${textMode}">${textMode ? "К макету слайда" : "Текст слайда"}</button>` : ""}</div>` : ""}
        ${ref?pptRef.panel():""}
        ${!s ? `<p class="muted">В презентации нет слайдов.</p>` : textMode ? `<article class="lo-paper dv-page lo-slide-text" aria-label="Содержание слайда" style="--lo-size:${st.zoom}"></article>` : shot ? `<img class="dv-reference-img" alt="Статический вид слайда ${st.slide+1}" width="${W}" src="${esc(shot)}">` : dvSlide(s, M, W)}
        ${s?.notes ? `<div class="dv-notes"><b>Заметки докладчика</b><div>${esc(s.notes).replace(/\n/g, "<br>")}</div></div>` : ""}</div></div>`;
      if (ref) pptRef.bind();
      const hid = $("#dvHid", tools);
      if (hid) hid.disabled = !!shot;
      if (s && !st.edit) {
        if (textMode) {
          const page = $(".lo-slide-text",body);
          page.textContent = (legacy?s.paragraphs:slideWords(s.shapes)).join("\n\n") || "На слайде нет доступного текста.";
        } else if(legacy) {
          for (const img of $$("[data-ppt-img]",body)) img.src = M.pictures[img.dataset.pptImg];
        }
        $("#dvPptText",body)?.addEventListener("click",()=>{st.pptText=!textMode;drawSlides();$("#dvPptText",body)?.focus({preventScroll:true});});
      }
      const changeSlide = i => {
        if (st.edit) collectSlide();
        if(i!==st.slide)pptRef.invalidate();
        st.slide = i; drawSlides();
        const thumb = $(`[data-sl="${i}"]`,body);
        thumb?.focus({preventScroll:true}); thumb?.scrollIntoView({block:"nearest",inline:"nearest"});
      };
      $$("[data-sl]", body).forEach((b) => {
        b.onclick = () => changeSlide(+b.dataset.sl);
        b.onkeydown = e => {
          if (!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Home","End"].includes(e.key)) return;
          e.preventDefault();
          const i=e.key==="Home"?0:e.key==="End"?M.slides.length-1:Math.max(0,Math.min(M.slides.length-1,st.slide+(/Right|Down/.test(e.key)?1:-1)));
          changeSlide(i);
        };
      });
      if (st.edit) $$(".dv-slide .dv-txt", body).forEach((t) => { t.contentEditable = "true"; t.addEventListener("input", markDirty); });
      // правки этого слайда, сделанные раньше, — на месте (DOM перерисован из модели)
      const sl = $(".dv-slide", body);
      if (sl) st.origSlide = dvOrig(sl);
    };
    // правки слайда копятся в модели: абзацы с изменениями → st.pedits[slide]
    st.pedits = {};
    const collectSlide = () => {
      const sl = $(".dv-slide", body);
      if (!sl || !st.origSlide) return;
      const ed = dvParaEdits(sl, st.origSlide);
      if (!ed.length) return;
      const cur = (st.pedits[st.slide] ||= new Map());
      for (const e of ed) cur.set(e.pi, e);
      // обновить модель, чтобы при возврате на слайд правки были видны
      const s = st.M.slides[st.slide];
      const all = [];
      const collect = sh => { if (sh.paras) all.push(sh.paras); (sh.rows || []).forEach((r) => r.forEach((c) => all.push(c.paras))); (sh.children||[]).forEach(collect); };
      s.shapes.forEach(collect);
      for (const list of all) {
        for (let k = list.length - 1; k >= 0; k--) {
          const e = cur.get(list[k].pi);
          if (!e) continue;
          if (!e.paras.length) list.splice(k, 1);
          else list.splice(k, 1, ...e.paras.map((p) => ({ ...list[k], runs: p.runs })));
        }
      }
    };

    const drawSheet = () => {
      const M = st.M;
      const sh = M.sheets[st.sheet];
      if (!sh) { body.innerHTML = `<p class="muted">В книге нет листов.</p>`; return; }
      const ch = (st.cells[st.sheet] ||= {});
      const limit = st.rowsShown || Math.min(sh.rows, 400);
      const { covered, spans } = xlPreviewMerges(sh.merges, sh.cols, limit, sh.heights);
      const head = `<tr><th class="dv-corner"></th>${sh.widths.map((w, c) => `<th style="width:${w}px;min-width:${w}px;max-width:${w}px">${xlCol(c)}</th>`).join("")}</tr>`;
      let rows = "";
      for (let r = 1; r <= limit; r++) {
        const hh = sh.heights[r];
        if (hh === 0) continue;
        rows += `<tr${hh ? ` style="height:${hh}px"` : ""}><th data-xr="${r}">${r}</th>`;
        for (let c = 0; c < sh.cols; c++) {
          const ref = xlRef(c, r);
          if (covered[(r - 1) * sh.cols + c] === 2) continue;
          const cell = sh.cells[ref];
          const sp = spans[ref];
          const style = cell?.s != null ? M.styles[cell.s] || {} : {};
          const changed = ch[ref] != null;
          // формула без сохранённого результата (файл не из Excel) — показываем саму формулу
          const v = changed ? ch[ref] : cell ? cell.v || (cell.f ? cell.raw : "") : "";
          const num = !changed && /^-?[\d\s ]+([,.]\d+)?%?$/.test(v || "");
          const css = [];
          if (style.b) css.push("font-weight:700");
          if (style.i) css.push("font-style:italic");
          if (dvColor(style.color)) css.push(`color:${dvColor(style.color)}`);
          if (dvColor(style.bg)) css.push(`background:${dvColor(style.bg)}`);
          const al = (style.align === "centerContinuous" ? "center" : dvAlign(style.align)) || (num ? "right" : "");
          if (al) css.push(`text-align:${al}`);
          if (style.wrap) css.push("white-space:pre-wrap");
          rows += `<td data-ref="${ref}"${sp ? ` colspan="${sp.cs}" rowspan="${sp.rs}"` : ""} class="${changed ? "dv-chg" : ""}${(changed ? M.kind === "xlsx" && ch[ref].startsWith("=") : cell?.f) ? " dv-fx" : ""}"${css.length ? ` style="${css.join(";")}"` : ""}>${esc(v || "")}</td>`;
        }
        rows += "</tr>";
      }
      body.innerHTML = `<div class="dv-xl">
      <div class="dv-fbar"><span class="dv-ref" id="dvRef">${st.sel || "A1"}</span><span class="dv-fx-l">fx</span><input class="input sm" id="dvFx" ${st.edit ? "" : "readonly"} placeholder="${st.edit ? "значение или формула: =СУММ(B2:B10)" : !M.editable ? "значение выбранной ячейки или формула" : "включите «Править», чтобы менять ячейки"}"></div>
      <div class="dv-grid-wrap"><table class="dv-grid"><thead>${head}</thead><tbody>${rows}</tbody></table>${limit < sh.rows ? `<div class="section-actions"><button class="btn sm" id="dvMore">Показать ещё строки (${sh.rows - limit})</button></div>` : ""}${sh.truncated ? `<p class="small muted">Лист очень большой — показана только часть. Целиком — «В программе».</p>` : ""}</div>
      <div class="dv-tabs">${M.sheets.map((x, i) => `<button class="dv-tab ${i === st.sheet ? "on" : ""}${x.hidden ? " muted" : ""}" data-sh="${i}">${esc(x.name)}${x.hidden ? " (скрыт)" : ""}${st.cells[i] && Object.keys(st.cells[i]).length ? " •" : ""}</button>`).join("")}</div>
      ${st.edit ? `<p class="small muted dv-xnote">Excel пересчитает формулы при открытии файла; здесь у изменённых ячеек видно введённое значение. Двойной щелчок или ввод с клавиатуры — правка ячейки, Enter — записать, Esc — отменить.</p>` : ""}</div>`;
      placeDrawings(sh, body, st.M.sheets || []);
      const inspect = M.kind === "xlsx" && !M.legacy && !M.sourceLabel && !criterion ? ExcelReview.attach(body, st, drawSheet) : null;
      $("#dvMore", body)?.addEventListener("click", () => { st.rowsShown = Math.min(sh.rows, limit + 1000); drawSheet(); });
      $$("[data-sh]", body).forEach((b) => (b.onclick = () => { st.sheet = +b.dataset.sh; st.sel = null; st.rowsShown = 0; drawSheet(); }));
      const fx = $("#dvFx", body);
      const rawOf = (ref) => (ch[ref] != null ? ch[ref] : sh.cells[ref] ? sh.cells[ref].raw || sh.cells[ref].v : "");
      const select = (ref, jump = false) => {
        $$(".dv-grid td.on", body).forEach((t) => t.classList.remove("on","error-location"));
        const td = $(`td[data-ref="${ref}"]`, body);
        if (!td) {
          if (jump) {
            $("#dvRef",body).textContent = "—";
            $("#dvSub",m).textContent = `${sh.name}!${ref} · Ячейка скрыта или объединена, точный переход невозможен.`;
          }
          return;
        }
        td.classList.add("on");
        st.sel = ref;
        $("#dvRef", body).textContent = ref;
        fx.value = rawOf(ref);
        inspect?.(ref);
        fx.title = sh.cells[ref]?.shared && ch[ref] == null ? "Формула протянута из первой ячейки диапазона (общая формула Excel)" : "";
        if (jump) showErrorCell(td);
        else td.scrollIntoView({ block: "nearest", inline: "nearest" });
      };
      const commit = (ref, val) => {
        const orig = sh.cells[ref] ? (sh.cells[ref].shared ? null : sh.cells[ref].raw) : "";
        if (val === orig || (val === "" && !sh.cells[ref])) delete ch[ref]; else ch[ref] = val;
        const td = $(`td[data-ref="${ref}"]`, body);
        if (td) {
          const cell = sh.cells[ref];
          td.textContent = ch[ref] ?? (cell?.v || (cell?.f ? cell.raw : ""));
          td.classList.toggle("dv-chg", ch[ref] != null);
          td.classList.toggle("dv-fx", ch[ref] != null ? M.kind === "xlsx" && ch[ref].startsWith("=") : !!cell?.f);
        }
        if (ref === st.sel) { fx.value = rawOf(ref); inspect?.(ref); }
        st.dirty = Object.values(st.cells).some((x) => Object.keys(x).length);
        drawTools();
        $$(".dv-tab", body)[st.sheet].textContent = sh.name + (Object.keys(ch).length ? " •" : "");
      };
      const move = (dc, dr) => {
        const p = xlPos(st.sel || "A1");
        let c = Math.max(0, Math.min(sh.cols - 1, p.c + dc)), r = Math.max(1, Math.min(limit, p.r + dr));
        let ref = xlRef(c, r);
        for (let k = 0; k < 50 && !$(`td[data-ref="${ref}"]`, body); k++) { c += dc || 0; r += dr || 0; if (!dc && !dr) break; ref = xlRef(c, r); }
        select(ref);
      };
      const inline = (ref, initial) => {
        if (!st.edit) return;
        const td = $(`td[data-ref="${ref}"]`, body); if (!td) return;
        const inp = document.createElement("input");
        inp.className = "dv-cin";
        inp.value = initial != null ? initial : rawOf(ref);
        td.textContent = ""; td.appendChild(inp); inp.focus();
        if (initial == null) inp.select();
        let done = false;
        const fin = (ok, dc = 0, dr = 0, blur = false) => {
          if (done) return; done = true;
          if (ok) commit(ref, inp.value); else { td.textContent = ch[ref] ?? (sh.cells[ref]?.v || (sh.cells[ref]?.f ? sh.cells[ref].raw : "")); }
          if (dc || dr) move(dc, dr); else select(ref);
          if (!blur) $(".dv-grid-wrap", body)?.focus({ preventScroll: true });
        };
        inp.onkeydown = (e) => {
          if (e.key === "Enter") { e.preventDefault(); fin(true, 0, e.shiftKey ? -1 : 1); }
          else if (e.key === "Tab") { e.preventDefault(); fin(true, e.shiftKey ? -1 : 1, 0); }
          else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); fin(false); }
        };
        inp.onblur = () => fin(true, 0, 0, true);
      };
      $(".dv-grid", body).addEventListener("click", (e) => { const td = e.target.closest("td[data-ref]"); if (td && !e.target.closest("input")) select(td.dataset.ref); });
      $(".dv-grid", body).addEventListener("dblclick", (e) => { const td = e.target.closest("td[data-ref]"); if (td) inline(td.dataset.ref); });
      fx.onkeydown = (e) => {
        if (!st.edit || !st.sel) return;
        if (e.key === "Enter") { e.preventDefault(); commit(st.sel, fx.value); move(0, 1); }
        if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); fx.value = rawOf(st.sel); }
      };
      const grid = $(".dv-grid-wrap", body);
      grid.tabIndex = 0;
      grid.onkeydown = (e) => {
        if (e.target !== grid) return;
        const k = e.key;
        if (k === "ArrowDown") { e.preventDefault(); move(0, 1); }
        else if (k === "ArrowUp") { e.preventDefault(); move(0, -1); }
        else if (k === "ArrowLeft") { e.preventDefault(); move(-1, 0); }
        else if (k === "ArrowRight" || (k === "Tab" && !inline)) { e.preventDefault(); move(1, 0); }
        else if (k === "Enter" || k === "F2") { e.preventDefault(); inline(st.sel || "A1"); }
        else if ((k === "Delete" || k === "Backspace") && st.edit && st.sel) { e.preventDefault(); commit(st.sel, ""); }
        else if (k.length === 1 && !e.ctrlKey && !e.metaKey && st.edit && st.sel) { e.preventDefault(); inline(st.sel, k); }
      };
      select(st.jumpRef || st.sel || "A1", !!st.jumpRef);
      st.jumpRef = null;
      if (!inline) grid.focus({ preventScroll: true });
    };

    // PDF: страницы рисует pdf.js; поверх — слой правок (надписи, ручка, маркер, замазка),
    // повороты и удаление страниц. При сохранении всё вписывает в файл pdf-lib.
    st.pdf = { tool: "pen", color: "#d32f2f", size: 14, anns: {}, rot: {}, del: new Set(), vps: [], doc: null, sel: null, text: false };
    const PDF_COLORS = ["#d32f2f", "#1565c0", "#2e7d32", "#111111"];
    const pdfSvg = (i) => {
      const P = st.pdf, vp = P.vps[i];
      const list = P.anns[i] || [];
      return `<svg class="dv-pdfsvg" viewBox="0 0 ${vp.width} ${vp.height}" data-pg="${i}">${list.map((a, k) => {
        const sel = P.sel && P.sel[0] === i && P.sel[1] === k ? " dv-asel" : "";
        if (a.t === "ink") return `<polyline class="dv-a${sel}" data-k="${k}" points="${a.pts.map((p) => p.join(",")).join(" ")}" fill="none" stroke="${a.color}" stroke-width="${a.w}" stroke-linecap="round" stroke-linejoin="round"/>`;
        if (a.t === "hl") return `<rect class="dv-a${sel}" data-k="${k}" x="${a.x}" y="${a.y}" width="${a.w}" height="${a.h}" fill="${a.color}" fill-opacity=".35"/>`;
        if (a.t === "wo") return `<rect class="dv-a${sel}" data-k="${k}" x="${a.x}" y="${a.y}" width="${a.w}" height="${a.h}" fill="#fff" stroke="#bbb" stroke-dasharray="3 2" stroke-width=".6"/>`;
        if (a.t === "text") return `<text class="dv-a${sel}" data-k="${k}" x="${a.x}" y="${a.y + a.size}" fill="${a.color}" font-size="${a.size}" font-family="Inter, Segoe UI, sans-serif">${a.text.split("\n").map((ln, j) => `<tspan x="${a.x}" dy="${j ? a.size * 1.25 : 0}">${esc(ln) || " "}</tspan>`).join("")}</text>`;
        return "";
      }).join("")}</svg>`;
    };
    const pdfDirty = () => { st.dirty = Object.values(st.pdf.anns).some((l) => l.length) || st.pdf.del.size > 0 || Object.values(st.pdf.rot).some((r) => r % 360); drawTools(); };
    const textExtent = (a) => {
      const lines = a.text.split("\n");
      const cv = document.createElement("canvas").getContext("2d");
      cv.font = `${a.size}px Inter, Segoe UI, sans-serif`;
      return { w: Math.max(...lines.map((l) => cv.measureText(l).width), 4) + 2, h: lines.length * a.size * 1.25 + a.size * 0.3 };
    };
    const drawPdf = async () => {
      const P = st.pdf;
      const drawId = P.drawId = (P.drawId || 0) + 1;
      const active = () => !st.disposed && m.isConnected && P.drawId === drawId;
      body.innerHTML = `<div class="dv-pdf"><div class="thinking"><div class="spinner"></div><span>Рисую страницы…</span></div></div>`;
      try {
        const pdfjs = await import("../../vendor/pdf.min.js");
        pdfjs.GlobalWorkerOptions.workerSrc = new URL("../../vendor/pdf.worker.min.js", import.meta.url).href;
        if (!active()) return;
        P.loading ||= pdfjs.getDocument({ data: b64ToBytes(st.M.b64) });
        const doc = await P.loading.promise;
        if (!active()) return;
        P.doc = doc;
        const box = $(".dv-pdf", body); box.innerHTML = "";
        const W = Math.min(body.clientWidth - 60, 1000) * st.zoom;
        const n = Math.min(doc.numPages, 300);
        for (let i = 0; i < n; i++) {
          const page = await doc.getPage(i + 1);
          if (!active()) return;
          const rot = ((page.rotate || 0) + (P.rot[i] || 0)) % 360;
          const v1 = page.getViewport({ scale: 1, rotation: rot });
          P.vps[i] = v1;
          const k = W / v1.width;
          const vp = page.getViewport({ scale: k * (window.devicePixelRatio || 1), rotation: rot });
          const wrap = document.createElement("div");
          wrap.className = `dv-pdfpage-w${P.del.has(i) ? " dv-pdel" : ""}`;
          wrap.style.width = `${W}px`;
          wrap.innerHTML = `<div class="dv-pdfbar"><span>Страница ${i + 1} из ${doc.numPages}</span>${st.edit ? `<button class="btn ghost sm" data-prot="${i}" title="Повернуть на 90°">↻ повернуть</button><button class="btn ghost sm" data-pdel="${i}">${P.del.has(i) ? "вернуть страницу" : "удалить страницу"}</button>` : ""}</div><div class="dv-pdfbox" style="height:${(v1.height * k).toFixed(0)}px"><canvas class="dv-pdfpage"></canvas>${pdfSvg(i)}</div>`;
          box.appendChild(wrap);
          const cv = $("canvas", wrap);
          cv.width = vp.width; cv.height = vp.height; cv.style.width = `${W}px`;
          await page.render({ canvasContext: cv.getContext("2d"), viewport: vp }).promise;
          if (!active()) return;
        }
        if (doc.numPages > n) box.insertAdjacentHTML("beforeend", `<p class="small muted">Показаны первые ${n} страниц из ${doc.numPages}.</p>`);
        bindPdf();
      } catch (e) { if (active()) body.innerHTML = `<div class="ev"><span class="w bad"></span><div>PDF не открылся: ${esc(String(e))}</div></div>`; }
    };
    const redrawSvg = (i) => { const old = $(`svg[data-pg="${i}"]`, body); if (old) { old.outerHTML = pdfSvg(i); bindSvg($(`svg[data-pg="${i}"]`, body)); } };
    const bindPdf = () => {
      $$("[data-prot]", body).forEach((b) => (b.onclick = () => { const i = +b.dataset.prot; st.pdf.rot[i] = ((st.pdf.rot[i] || 0) + 90) % 360; st.pdf.anns[i] = []; pdfDirty(); drawPdf(); }));
      $$("[data-pdel]", body).forEach((b) => (b.onclick = () => { const i = +b.dataset.pdel; st.pdf.del.has(i) ? st.pdf.del.delete(i) : st.pdf.del.add(i); pdfDirty(); b.closest(".dv-pdfpage-w").classList.toggle("dv-pdel", st.pdf.del.has(i)); b.textContent = st.pdf.del.has(i) ? "вернуть страницу" : "удалить страницу"; }));
      $$("svg.dv-pdfsvg", body).forEach(bindSvg);
    };
    const bindSvg = (svg) => {
      if (!svg || !st.edit) return;
      const P = st.pdf, i = +svg.dataset.pg;
      svg.classList.add("on");
      svg.dataset.tool = P.tool;
      const pt = (e) => { const r = svg.getBoundingClientRect(), vp = P.vps[i]; return [+((e.clientX - r.left) / r.width * vp.width).toFixed(1), +((e.clientY - r.top) / r.height * vp.height).toFixed(1)]; };
      svg.onpointerdown = (e) => {
        const list = (P.anns[i] ||= []);
        if (P.tool === "sel") {
          const k = e.target.closest(".dv-a")?.dataset.k;
          P.sel = k != null ? [i, +k] : null;
          $$("svg.dv-pdfsvg", body).forEach((x) => redrawSvg(+x.dataset.pg));
          if (k != null) {
            // перетаскивание выбранного
            const a = list[+k], st0 = pt(e);
            const orig = JSON.parse(JSON.stringify(a));
            const s2 = $(`svg[data-pg="${i}"]`, body);
            const el = $(`.dv-a[data-k="${k}"]`, s2);
            s2.setPointerCapture(e.pointerId);
            s2.onpointermove = (ev) => {
              const p = pt(ev), dx = p[0] - st0[0], dy = p[1] - st0[1];
              if (a.t === "ink") a.pts = orig.pts.map(([x, y]) => [+(x + dx).toFixed(1), +(y + dy).toFixed(1)]);
              else { a.x = orig.x + dx; a.y = orig.y + dy; }
              el?.setAttribute("transform", `translate(${dx} ${dy})`);
            };
            s2.onpointerup = () => { s2.onpointermove = null; s2.onpointerup = null; redrawSvg(i); pdfDirty(); };
          }
          return;
        }
        if (P.tool === "text") { e.preventDefault(); textAt(i, pt(e)); return; }
        svg.setPointerCapture(e.pointerId);
        const p0 = pt(e);
        let a;
        if (P.tool === "pen") a = { t: "ink", pts: [p0], color: P.color, w: 2 };
        else a = { t: P.tool, x: p0[0], y: p0[1], w: 0, h: 0, color: P.tool === "hl" ? "#ffeb3b" : "#fff" };
        if (P.tool === "hl" && P.color !== "#d32f2f") a.color = P.color;
        list.push(a);
        const NS = "http://www.w3.org/2000/svg";
        const live = document.createElementNS(NS, a.t === "ink" ? "polyline" : "rect");
        if (a.t === "ink") { live.setAttribute("fill", "none"); live.setAttribute("stroke", a.color); live.setAttribute("stroke-width", a.w); live.setAttribute("stroke-linecap", "round"); live.setAttribute("stroke-linejoin", "round"); }
        else { live.setAttribute("fill", a.color); if (a.t === "hl") live.setAttribute("fill-opacity", ".35"); else { live.setAttribute("stroke", "#bbb"); live.setAttribute("stroke-dasharray", "3 2"); } }
        svg.appendChild(live);
        svg.onpointermove = (ev) => {
          const p = pt(ev);
          if (a.t === "ink") { a.pts.push(p); live.setAttribute("points", a.pts.map((q) => q.join(",")).join(" ")); }
          else {
            a.x = Math.min(p0[0], p[0]); a.y = Math.min(p0[1], p[1]); a.w = Math.abs(p[0] - p0[0]); a.h = Math.abs(p[1] - p0[1]);
            live.setAttribute("x", a.x); live.setAttribute("y", a.y); live.setAttribute("width", a.w); live.setAttribute("height", a.h);
          }
        };
        svg.onpointerup = () => {
          svg.onpointermove = null; svg.onpointerup = null;
          if ((a.t === "ink" && a.pts.length < 2) || (a.t !== "ink" && (a.w < 3 || a.h < 3))) list.pop();
          redrawSvg(i); pdfDirty();
        };
      };
    };
    // надпись: поле ввода прямо на странице; Ctrl+Enter или щелчок мимо — готово
    const textAt = (i, [x, y], edit = null) => {
      const P = st.pdf;
      const box = $(`svg[data-pg="${i}"]`, body)?.parentElement; if (!box) return;
      const scale = box.clientWidth / P.vps[i].width;
      const size = edit ? edit.size : P.size;
      const ta = document.createElement("textarea");
      ta.className = "dv-pdftext";
      ta.style.left = `${x * scale}px`; ta.style.top = `${y * scale}px`;
      ta.style.fontSize = `${size * scale}px`; ta.style.color = edit ? edit.color : P.color;
      ta.value = edit ? edit.text : "";
      ta.placeholder = "Текст…";
      box.appendChild(ta);
      setTimeout(() => ta.focus(), 0);
      const done = () => {
        const t = ta.value.replace(/\s+$/, "");
        ta.remove();
        if (edit) { if (t) edit.text = t; else P.anns[i].splice(P.anns[i].indexOf(edit), 1); }
        else if (t) (P.anns[i] ||= []).push({ t: "text", x, y, text: t, size, color: P.color });
        redrawSvg(i); pdfDirty();
      };
      ta.onblur = done;
      ta.onkeydown = (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); ta.blur(); } if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); ta.value = edit ? edit.text : ""; ta.blur(); } };
      ta.oninput = () => { ta.style.height = "auto"; ta.style.height = `${ta.scrollHeight}px`; };
    };
    // клавиши: Delete — убрать выбранную пометку; двойной щелчок по надписи — изменить
    body.addEventListener("keydown", (e) => {
      const P = st.pdf;
      if (st.M?.kind !== "pdf" || !st.edit || !P.sel || e.target.tagName === "TEXTAREA") return;
      if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); const [i, k] = P.sel; P.anns[i].splice(k, 1); P.sel = null; redrawSvg(i); pdfDirty(); }
    });
    body.addEventListener("dblclick", (e) => {
      const P = st.pdf;
      const t = e.target.closest("svg.dv-pdfsvg text.dv-a"); if (!t || !st.edit) return;
      const i = +t.closest("svg").dataset.pg, a = P.anns[i][+t.dataset.k];
      a.text = a.text; P.sel = null;
      const keep = a; const k = +t.dataset.k;
      P.anns[i].splice(k, 1); redrawSvg(i);
      P.anns[i].splice(k, 0, keep);
      textAt(i, [a.x, a.y], keep);
    });
    body.tabIndex = -1;

    /** Готовый PDF с правками (pdf-lib): base64. */
    const pdfBuild = async () => {
      if (!window.PDFLib) await new Promise((ok, bad) => { const sc = document.createElement("script"); sc.src = "./vendor/pdf-lib.min.js"; sc.onload = ok; sc.onerror = () => bad(new Error("не загрузилась библиотека PDF")); document.head.appendChild(sc); });
      const { PDFDocument, rgb, degrees } = window.PDFLib;
      const P = st.pdf;
      const doc = await PDFDocument.load(b64ToBytes(st.M.b64), { ignoreEncryption: true, updateMetadata: false });
      const pages = doc.getPages();
      const col = (h) => { const n = parseInt(h.slice(1), 16); return rgb(((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255); };
      for (let i = 0; i < pages.length; i++) {
        const page = pages[i], vp = P.vps[i];
        if (P.rot[i]) page.setRotation(degrees(((page.getRotation().angle || 0) + P.rot[i]) % 360));
        const list = P.anns[i] || [];
        if (!vp || !list.length) continue;
        const rot = ((page.getRotation().angle || 0)) % 360;
        const to = (x, y) => vp.convertToPdfPoint(x, y);
        for (const a of list) {
          if (a.t === "ink") {
            for (let k = 1; k < a.pts.length; k++) {
              const [x1, y1] = to(...a.pts[k - 1]), [x2, y2] = to(...a.pts[k]);
              page.drawLine({ start: { x: x1, y: y1 }, end: { x: x2, y: y2 }, thickness: a.w, color: col(a.color), lineCap: 1 });
            }
          } else if (a.t === "hl" || a.t === "wo") {
            const [x, y] = to(a.x, a.y + a.h);
            page.drawRectangle({ x, y, width: a.w, height: a.h, rotate: degrees(rot), color: a.t === "wo" ? rgb(1, 1, 1) : col(a.color), opacity: a.t === "hl" ? 0.35 : 1 });
          } else if (a.t === "text") {
            // кириллица стандартными шрифтами PDF не пишется — надпись вставляется картинкой (×4, чётко при печати)
            const ex = textExtent(a), q = 4;
            const cv = document.createElement("canvas");
            cv.width = Math.ceil(ex.w * q); cv.height = Math.ceil(ex.h * q);
            const g = cv.getContext("2d");
            g.scale(q, q); g.fillStyle = a.color; g.font = `${a.size}px Inter, Segoe UI, sans-serif`; g.textBaseline = "top";
            a.text.split("\n").forEach((ln, j) => g.fillText(ln, 1, j * a.size * 1.25 + a.size * 0.15));
            const png = await doc.embedPng(cv.toDataURL("image/png"));
            const [x, y] = to(a.x, a.y + ex.h);
            page.drawImage(png, { x, y, width: ex.w, height: ex.h, rotate: degrees(rot) });
          }
        }
      }
      [...P.del].sort((x, y) => y - x).forEach((i) => doc.removePage(i));
      if (doc.getPageCount() === 0) throw new Error("Нельзя удалить все страницы");
      const bytes = await doc.save();
      let bin = ""; for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
      return btoa(bin);
    };

    const writeEdits = async (as) => {
      const M = st.M;
      let edits = [];
      if (M.kind === "docx") edits = dvParaEdits($(".dv-page", body), st.orig);
      else if (M.kind === "code" || M.kind === "html") edits = st.codeText != null && st.codeText !== M.text ? [{ text: st.codeText }] : [];
      else if (M.kind === "xlsx" || M.kind === "csv") edits = Object.entries(st.cells).filter(([, c]) => Object.keys(c).length).map(([i, cells]) => ({ sheet: +i, cells }));
      else if (M.kind === "pptx") {
        collectSlide();
        edits = Object.entries(st.pedits).map(([i, mp]) => ({ slide: +i, paras: [...mp.values()] }));
      }
      let b64 = "";
      if (M.kind === "pdf") {
        if (!st.dirty) { toast("Изменений нет"); return; }
        try { b64 = await pdfBuild(); } catch (e) { toast(`PDF не сохранён: ${e.message || e}`, "err"); return; }
        edits = [{ pdf: true }];
      }
      if (!edits.length) { toast("Изменений нет"); st.dirty = false; drawTools(); return; }
      let out = "";
      if (as) {
        const ext = path.split(".").pop();
        out = await pickSave(path.split(/[\\/]/).pop().replace(/(\.[^.]+)$/, "_испр$1"), ext);
        if (!out) return;
      } else if (M.work && !(await askConfirm("Это файл работы студента. Сохранить изменения в оригинал? Прежняя оценка останется только в истории. Сам файл можно будет вернуть из резервной копии. Чтобы не трогать работу, нажмите «Сохранить как…».", { ok: "Сохранить в файл" }))) return;
      try {
        const r = await api("doc_save", { path, out, edits, b64 });
        SND.play("done");
        if (out) showSavedResult("Сохранить как", r.path || out);
        else {
          const reloadWork = async () => {
            await refresh();
            S.journal = null;
            if (M.work && $("#drawer.on")) closeDrawer();
            if (["works", "report", "check", "journal"].includes(S.view)) rerender();
          };
          toast(r.refreshed && M.work ? "Файл обновлён. Проверьте изменённую работу заново." : "Сохранено", "ok", r.backup ? {
            label: "Отменить", run: async () => {
              await api("doc_restore", { path, backup: r.backup });
              await reloadWork();
              toast("Файл возвращён как был");
              if (m.isConnected) load();
            }
          } : null);
          if (r.refreshed) await reloadWork();
        }
        if (!out) { st.pedits = {}; Object.assign(st.pdf, { anns: {}, rot: {}, del: new Set(), vps: [], sel: null }); await load(); }
        else if (M.kind !== "docx") { st.dirty = false; drawTools(); }
      } catch (e) { toast(String(e), "err"); }
    };

    const save = async (as = false) => {
      if (st.saving || !st.M?.editable) return;
      if (st.M.kind !== "docx") return writeEdits(as);
      st.saving = true;
      dvDrawWord(body, st, markDirty);
      drawTools();
      try { await writeEdits(as); }
      finally {
        st.saving = false;
        if (st.wordPage.paper.parentNode === body) dvDrawWord(body, st, markDirty);
        drawTools();
      }
    };

    const resize = () => { if (!criterion && m.isConnected && ["pptx","legacy-ppt"].includes(st.M?.kind)) { if (st.edit) collectSlide(); drawSlides(); } };
    window.addEventListener("resize", resize);
    if (inline) inline.jump = target => {
      if (target.cell) openRemarkCell(st,body,target.cell,draw);
      else if (target.sheet != null) {
        st.sheet = target.sheet; st.rowsShown = 0; st.sel = null;
        draw();
      } else if (target.object) st.access?.show(target.object);
      else if ($(".dv-target",body)) draw();
    };
    return load();
  }

  return {
    photoPath, stopThumbnails, workThumbnails, openPictures, openDocView,
    dvPlaceFloats: renderer.dvPlaceFloats, dvBlocks: renderer.dvBlocks,
    dvParaEdits, dvDrawWord, dvSlide, dvAlign, xlCol, xlRef, xlPos, xlPreviewMerges,
  };
}
