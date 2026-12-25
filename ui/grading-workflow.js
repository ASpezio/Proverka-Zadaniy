"use strict";

/* @edition journal */
// Только данные выбранной группы с действующими фильтрами журнала.
// Каждая работа студента попадает ровно в один сегмент, без изменения оценки.
function practiceStatus(cell) {
  if (cell?.returned) return ["missing", "возвращена на доработку"];
  if (cell?.missing_two || cell?.file === "не сдано") return ["missing", "«2» за несдачу"];
  const reasons = [];
  if (cell?.violation) reasons.push(violName(cell.violation));
  if (cell?.rule_debt || cell?.viol_debt) reasons.push("не зачтено по правилам журнала");
  if (cell?.grade != null && cell.grade < 3) reasons.push("оценка ниже 3");
  if (hasFlag(cell, "ai_text")) reasons.push("в отзыве упоминается ИИ");
  if (hasFlag(cell, "copy_text")) reasons.push("в отзыве упоминается списывание");
  if (hasFlag(cell, "no_variant")) reasons.push("нужно уточнить вариант");
  if (reasons.length) return ["look", reasons.join(" · ")];
  return cell?.grade == null ? ["missing", "нет оценки"] : ["done", "сдано"];
}

function openPracticeChart(group) {
  const keys = [["done", "Сдано"], ["missing", "Не сдано"], ["look", "Требуют внимания"]];
  const topics = orderedTopics(group).filter(t => t.kind === "work").map(t => ({...t}));
  if (!topics.length || !group.students.length) return toast("Для графика нужны студенты и практические работы. Проверьте фильтры журнала.");
  tLabelsUnique(topics);
  const students = sortStudents(group.students, group);
  const counts = topics.map(t => {
    const n = { done:0, missing:0, look:0 };
    for (const student of students) n[practiceStatus(student.cells?.[t.code])[0]]++;
    return n;
  });
  const md = simpleModal("Практические работы · " + (group.name || "Без группы"), `
    <div class="practice-chart">
      <div class="pc-legend">${keys.map(([k,label]) => `<span><i class="pc-${k}"></i>${label}</span>`).join("")}</div>
      <p class="muted small">По данным журнала · Студентов: ${students.length}${[S.journal?.filter?.subject,S.journal?.filter?.semester].filter(Boolean).map(s=>" · "+esc(s)).join("")}. Выберите часть полосы или число, чтобы увидеть список.</p>
      <div class="pc-split">
        <div class="pc-bars">${topics.map((t,i) => {
          const label = tLabel(t,28);
          const buttons = bars => keys.map(([k,name]) => {
            const n = counts[i][k];
            if (bars && !n) return "";
            const title = esc(`${t.title || t.code} · ${name}: ${n}${t.semester ? " · "+t.semester : ""}`);
            return `<button class="pc-${k}" data-practice="${i}" data-status="${k}" type="button" aria-pressed="false" aria-label="${title}" title="${title}"
              ${bars ? `tabindex="-1" style="flex:${n}"` : !n ? "disabled" : ""}>${bars ? "" : n}</button>`;
          }).join("");
          return `<div class="pc-row">
            <button type="button" class="pc-topic" data-practice="${i}" data-status="all" aria-pressed="false" title="${esc([t.code,t.title,t.semester].filter(Boolean).join(" · "))}">${esc(label)}</button>
            <div class="pc-bar">${buttons(true)}</div><div class="pc-counts">${buttons(false)}</div>
          </div>`;
        }).join("")}</div>
        <section class="pc-list" aria-label="Студенты по выбранной работе"></section>
      </div>
      <p class="muted small">«Не сдано» — нет оценки или выставлена «2» за несдачу. Это не обязательно долг. Внимания требуют оценки ниже 3, нарушения, пометки в отзыве и долги по правилам журнала. Такие работы в «Сдано» повторно не учитываются.</p>
    </div>`, { width:1040 });
  const list = $(".pc-list",md.el), buttons = $$("[data-practice]",md.el);
  const select = (i,status) => {
    const t = topics[i];
    for (const b of buttons) b.setAttribute("aria-pressed", String(+b.dataset.practice===i && b.dataset.status===status));
    const visible = [];
    for (const s of students) {
      const c = s.cells?.[t.code];
      const [k,why] = practiceStatus(c);
      if (status!=="all" && k!==status) continue;
      visible.push(`<li><strong>${esc(s.name)}</strong><span>${c?.grade!=null ? esc(fmtG(c.grade)) : "—"}</span><small class="muted">${esc(why)}</small></li>`);
    }
    const label = keys.find(([k])=>k===status)?.[1] || "Все студенты";
    list.innerHTML = `<h3 aria-live="polite">${esc(t.title || t.code)}<small>${esc(label)} · ${visible.length} из ${students.length}</small></h3><ul>${visible.join("")}</ul>`;
    list.scrollTop = 0;
  };
  for (const b of buttons) b.onclick = () => select(+b.dataset.practice,b.dataset.status);
  select(0,"all");
}
/* @end */

/* @edition checking */
// Источник документа — только состав открытой работы. Текст замечания не может
// задать путь, команду или селектор. По книге из нескольких файлов не гадаем.
function workRemarks(w, workspace) {
  const books = [...new Set([w.path,...(w.source_paths || [])])].filter(p=>/\.(xls|xlsx|xlsm|xltx)$/i.test(p));
  const jumps = [];
  const reference = (text, source, item) => {
    const control = source && typeof source === "object";
    let paths = control ? books.filter(p=>/\.xlsx$/i.test(p)) : books;
    let message = String(text || "");
    if (paths.length > 1 || source === "formula") {
      const named = paths.filter(p=>message.startsWith(p.split(/[\\/]/).pop()+": "));
      if (named.length === 1) {
        paths = named;
        message = message.slice(named[0].split(/[\\/]/).pop().length+2);
      }
    }
    const cells = paths.length && source !== "access" ? remarkCells(message,source) : [];
    return {text:String(text || ""),item:item || {},books:paths,cells,source};
  };
  const proof = (text,item) => workspace?.proof(reference(text,null,item)) || "";
  const actionsFor = (info,mark,compact) => {
    const why = workspace?.proof(info) || "";
    const targets = [];
    if (!info.item.hallucinated && info.books.length === 1) {
      for (const cell of info.cells) {
        const index = jumps.push({path:info.books[0], cell}) - 1;
        targets.push([`data-cell-jump="${index}"`, "→ " + (cell.sheet ? cell.sheet+"!" : "") + cell.ref]);
      }
    }
    if (mark && !info.item.hallucinated) targets.push([`data-mark="${esc(mark)}"`, compact ? "Показать в тексте" : "→ показать в тексте"]);
    if (!targets.length) return (compact ? "" : esc(info.text)) + why;
    return targets.map(([attrs,caption],i)=>`<button type="button" class="remark-link lock-ok${attrs.startsWith("data-mark")?" to-mark":""}" ${attrs}>${i===0&&!compact?esc(info.text)+" ":""}<span>${esc(caption)}</span></button>`).join(" ") + why;
  };
  const render = (text,mark=null,source=null,item=null) => actionsFor(reference(text,source,item),mark,false);
  const taskRow = (t,mark) => {
    // n бывает и номером, и полным заголовком: не восстанавливаем название из комментария.
    const name = [t.title,t.name].find(v=>typeof v==="string" && v.trim())?.trim();
    const title = [t.n.trim(),name].filter((v,i,a)=>v && a.indexOf(v)===i).join(" · ");
    const short = /^\d{1,4}[.)]?$/u.test(title);
    const ok = t.status === "верно";
    const actions = ok ? "" : actionsFor(reference(t.comment,null,t),mark,true);
    const comment = esc(t.comment) + quoteWarning(t);
    return `<div class="task-row${short ? " task-numbered" : ""}"><b class="task-title">${esc(title)}</b><span class="task-status chip ${ok?"ok":t.status==="не выполнено"?"bad":"warn"}">${esc(t.status)}</span>${comment?`<div class="task-comment">${comment}</div>`:""}${actions?`<div class="task-actions">${actions}</div>`:""}</div>`;
  };
  const bind = root => $$("[data-cell-jump]",root).forEach(button=>button.onclick=()=>{
    const jump = jumps[+button.dataset.cellJump];
    if (!jump) return;
    if (workspace) workspace.show(jump.path, {cell:jump.cell});
    else openDocView(jump.path,{targetCell:jump.cell});
  });
  return {render,taskRow,proof,bind};
}

function remarkCells(message,source) {
  const found = [];
  const add = (sheet,addr) => {
    const ref = String(addr).replaceAll("$","").toUpperCase();
    if (!/^[A-Z]{1,3}[1-9]\d{0,6}$/.test(ref)) return;
    const {c,r} = xlPos(ref);
    if (c<16384 && r<=1048576 && !found.some(x=>x.ref===ref && x.sheet===sheet)) found.push({ref,sheet});
  };
  if (source && typeof source==="object") {
    if (typeof source.sheet==="string") add(source.sheet,source.cell);
  } else if (source==="formula") {
    // Собственная диагностика Excel: у диапазона открываем первую ячейку.
    const m = /^(?:значения без формул в |итог без формулы: )(.{1,31})!([A-Z0-9:, ]+)/u.exec(message);
    if (m) for (const part of m[2].split(",",12)) add(m[1], part.trim().split(":")[0]);
  } else {
    // Текст нейросети: только адреса A1, в том числе 'Лист 2'!$D$14.
    // Отсутствие имени листа не означает, что следует открыть первый.
    const named = [...message.matchAll(/(?:^|[\s(])лист(?:е|а)?\s+[«"“]([^»"”]{1,31})[»"”]/giu)];
    for (const m of message.matchAll(/(?<![\p{L}\d_])\$?[A-Za-z]{1,3}\$?[1-9]\d{0,6}(?![\p{L}\d_]|\s*!)/gu)) {
      if (found.length>=12) break;
      const before = message.slice(Math.max(0,m.index-80),m.index);
      const full = /(?:'((?:[^']|''){1,62})'|[«"“]([^»"”]{1,31})[»"”]|((?:Лист|Sheet)\s+\d{1,20}|[\p{L}\d_.]{1,31}))\s*!\s*$/iu.exec(before);
      const sheet = full ? (full[1]?.replaceAll("''","'")||full[2]||full[3]) : named.length===1 ? named[0][1] : null;
      if (!full && /!\s*$/.test(before)) continue;
      if (!sheet && !/(?:ячейк[а-яё]*|формул[а-яё]*|столб[а-яё]*|значени[а-яё]*|адрес|ошибк[а-яё]*|расч[её]т[а-яё]*)/iu.test(message) &&
          !/(?:^|[:;,] *)$/.test(before)) continue;
      add(sheet,m[0]);
    }
  }
  return found;
}

// Вызов только после чтения книги, до первой отрисовки. Для неоднозначного
// адреса преподаватель выбирает лист сам. Файл и оценка остаются неизменными.
function openRemarkCell(st,body,{sheet,ref},draw) {
  const sheets = st.M.kind==="xlsx" ? st.M.sheets : [];
  const {c,r} = xlPos(ref);
  function open(index) {
    const sh = sheets[index];
    if (!sh || r>sh.rows || c>=sh.cols || sh.heights[r]===0) {
      const reason = !sh ? "Указанный лист не найден." : "Ячейка скрыта или находится за пределами предпросмотра.";
      body.innerHTML = `<div class="dv-target"><p>${esc(sheet ? sheet+"!"+ref : ref)} · ${reason}</p><button class="btn sm lock-ok">Открыть файл без перехода</button></div>`;
      $("button",body).onclick=draw;
      return;
    }
    st.sheet = index;
    st.rowsShown = Math.min(sh.rows,Math.max(400,r+10));
    st.jumpRef = ref;
    draw();
  }
  if (sheet==null && sheets.length>1) {
    body.innerHTML = `<div class="dv-target"><h3>На каком листе показать ${esc(ref)}?</h3>
      <p class="muted small">В замечании не указан лист.</p>
      ${sheets.map((s,i)=>`<button class="btn sm lock-ok" data-jump-sheet="${i}">${esc(s.name)}${s.hidden?" (скрыт)":""}</button>`).join(" ")}</div>`;
    $$("[data-jump-sheet]",body).forEach(b=>b.onclick=()=>open(+b.dataset.jumpSheet));
  } else {
    // Пустая строка из проверки подстановок — тот же первый лист, что в numeric_sheet.
    const indices = sheets.flatMap((s,i)=>sheet && s.name.toLowerCase()===sheet.toLowerCase() ? [i] : []);
    open(!sheet ? 0 : indices.length===1 ? indices[0] : -1);
  }
}

function showErrorCell(td) {
  const still = typeof reducedMotion==="function" ? reducedMotion() :
    document.body.classList.contains("no-anim") || matchMedia("(prefers-reduced-motion: reduce)").matches;
  td.scrollIntoView({block:"center",inline:"center",behavior:still ? "instant" : "smooth"});
  td.classList.add("error-location");
}
/* @end */
