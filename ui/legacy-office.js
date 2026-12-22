"use strict";

// Модель приходит от локального парсера. Всё, что пришло из файла (даже если
// выглядит как HTML, формула или URL), вставляется только как текст.
const LegacyOfficeView = (() => {
  function elem(tag, cls, value) {
    const node = document.createElement(tag);
    if (cls) node.className = cls;
    if (value != null) node.textContent = value;
    return node;
  }
  function button(label, title) {
    const b = elem("button","btn sm ghost lock-ok",label);
    b.type = "button";
    if (title) { b.title = title; b.setAttribute("aria-label",title); }
    return b;
  }
  const byKind = {"legacy-doc":"Документ Word (.doc)","legacy-ppt":"Презентация PowerPoint (.ppt)"};
  function active(model) { return model?.legacy === true || Object.hasOwn(byKind, model?.kind); }
  function label(model) {
    return byKind[model.kind] || ({docx:"Документ Word",pptx:"Презентация PowerPoint",xlsx:"Книга Excel"})[model.kind] || "Документ";
  }
  function docParts(model) {
    const paragraphs = model.paragraphs?.length ? model.paragraphs : String(model.text || "").split(/\r?\n/u);
    const parts = [];
    let part = [], size = 0;
    for (const p of paragraphs) {
      // Не называем эти фрагменты страницами: пагинация Word здесь неизвестна.
      if (part.length && (part.length >= 60 || size + p.length > 7000)) {
        parts.push(part); part = []; size = 0;
      }
      part.push(String(p)); size += p.length;
    }
    if (part.length) parts.push(part);
    return parts;
  }
  function validBox(box) {
    return box && typeof box.text === "string" && box.text.trim() &&
      [box.x,box.y,box.w,box.h].every(Number.isFinite) &&
      box.x >= 0 && box.y >= 0 && box.x < 1 && box.y < 1 && box.w > 0 && box.h > 0;
  }
  function draw(body,st) {
    const m = st.M, ppt = m.kind === "legacy-ppt";
    const view = st.legacyView ||= {index:0,layout:false,doc:ppt ? null : docParts(m)};
    const items = (ppt ? m.slides : view.doc) || [];
    const el = elem("section","lo-view");
    el.style.setProperty("--lo-size", String(st.zoom));
    const bar = elem("nav","lo-toolbar");
    bar.setAttribute("aria-label",ppt ? "Выбор слайда" : "Части документа");
    const previous = button("←",ppt ? "Предыдущий слайд" : "Предыдущий фрагмент");
    const next = button("→",ppt ? "Следующий слайд" : "Следующий фрагмент");
    const count = elem("span","lo-count");
    const selector = elem("select","select input sm lock-ok lo-select");
    selector.setAttribute("aria-label",ppt ? "Перейти к слайду" : "Перейти к фрагменту");
    const noun = ppt ? "Слайд" : "Фрагмент";
    items.forEach((v,i) => {
      const opt = elem("option","",noun+" "+(i+1)+(ppt && v.hidden ? " (скрыт)" : "")+(ppt && v.title ? ": "+v.title.slice(0,70) : ""));
      opt.value = String(i); selector.append(opt);
    });
    const deck = elem("div","lo-pages");
    deck.append(previous,selector,next);
    const mode = button("Расположение блоков");
    mode.classList.add("lo-mode");
    const target = elem("div","lo-target");
    bar.append(deck,count,mode);
    el.append(bar,target);
    body.replaceChildren(el);
    function drawPart() {
      const index = view.index, item = items[index];
      const boxes = ppt ? (item?.boxes || []).filter(validBox) : [];
      selector.value = String(index);
      previous.disabled = !index;
      next.disabled = index+1 >= items.length;
      count.textContent = ppt
        ? (index+1)+" / "+items.length
        : items.length > 1 ? (index+1)+" / "+items.length+" · по объёму текста" : "";
      deck.hidden = items.length <= 1;
      mode.hidden = !boxes.length;
      mode.setAttribute("aria-pressed", String(!!(view.layout && boxes.length)));
      mode.textContent = view.layout && boxes.length ? "Показать весь текст" : "Расположение блоков";
      bar.hidden = deck.hidden && mode.hidden && !count.textContent;
      target.replaceChildren();
      if (!item) {
        target.append(elem("p","muted",ppt ? "В презентации нет доступных слайдов." : "Текста в документе не найдено."));
        count.textContent = "";
        return;
      }
      if (view.layout && boxes.length) {
        const fig = elem("figure","lo-figure");
        const paper = elem("div","lo-canvas");
        const ratio = Number.isFinite(m.ratio) && m.ratio > .1 && m.ratio < 10 ? m.ratio : .75;
        paper.style.aspectRatio = "1 / "+ratio;
        const caption = elem("figcaption","lo-caption","Положение текстовых блоков в файле. Выберите блок, чтобы прочитать его целиком.");
        caption.setAttribute("aria-live","polite");
        for (const box of boxes) {
          const pin = button(box.text);
          pin.className = "lo-block lock-ok";
          const pos = n=>(100*n)+"%";
          Object.assign(pin.style,{left:pos(box.x),top:pos(box.y),width:pos(Math.min(box.w,1-box.x)),height:pos(Math.min(box.h,1-box.y))});
          pin.addEventListener("click", () => {
            paper.querySelector(".on")?.classList.remove("on"); pin.classList.add("on");
            caption.textContent = box.text;
          });
          paper.append(pin);
        }
        fig.append(paper,caption); target.append(fig); return;
      }
      const page = elem("article","lo-paper dv-page");
      page.setAttribute("aria-label",ppt ? "Содержание слайда "+(index+1) : "Текст документа");
      if (ppt) page.append(elem("small","lo-page-label","Слайд "+(index+1)+(item.hidden ? " · скрыт при показе в PowerPoint" : "")));
      const paras = ppt ? (item.paragraphs || []) : item;
      if (ppt && item.title) page.append(elem("h3","lo-heading",item.title));
      let first = true;
      for (const p of paras) {
        // Заголовок хранится и как отдельное поле, и в исходном тексте.
        if (ppt && first && p.trim() === item.title) { first = false; continue; }
        first = false;
        page.append(elem("p","lo-para",p));
      }
      if (!paras.some(p=>p.trim()) && !(ppt && item.title))
        page.append(elem("p","muted",ppt ? "На слайде не найден текст. На нём могут быть рисунки или другие объекты." : "Текста не найдено."));
      target.append(page);
    }
    function go(i) {
      if (!Number.isInteger(i) || i < 0 || i >= items.length) return;
      const focused = document.activeElement;
      view.index = i; drawPart(); body.scrollTop = 0;
      if (focused?.disabled) selector.focus({preventScroll:true});
    }
    previous.onclick = () => go(view.index-1);
    next.onclick = () => go(view.index+1);
    selector.onchange = () => go(Number(selector.value));
    mode.onclick = () => { view.layout = !view.layout; drawPart(); };
    drawPart();
  }
  return {active,label,draw};
})();
