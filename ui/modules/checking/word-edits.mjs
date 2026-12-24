// Редактор привязывает текст к исходным абзацам Word. Защищённые фрагменты
// остаются в оригинале, удаление абзаца передаётся явно.
/** @typedef {{r:number,b?:boolean,i?:boolean,u?:boolean,s?:boolean}} Format */
/** @typedef {{r:number,t:string,b:boolean,i:boolean,u:boolean,s:boolean}} Run */
/** @typedef {{runs:Run[]}} Paragraph */
/** @type {Readonly<Record<string,"b"|"i"|"u"|"s"|undefined>>} */
const tags = { B:"b", STRONG:"b", I:"i", EM:"i", U:"u", S:"s", STRIKE:"s", DEL:"s" };

/** @param {Element} p @param {number} pi @returns {Run[]} */
function runs(p, pi) {
  /** @type {Run[]} */
  const out = [];
  /** @param {string} t @param {Format} f */
  function append(t, f) {
    if (!t) return;
    const last = out[out.length - 1];
    if (last && last.r === f.r && last.b === !!f.b && last.i === !!f.i && last.u === !!f.u && last.s === !!f.s) last.t += t;
    else out.push({r:f.r, t, b:!!f.b, i:!!f.i, u:!!f.u, s:!!f.s});
  }
  /** @param {Node} parent @param {Format} f */
  function walk(parent, f) {
    for (const n of Array.from(parent.childNodes)) {
      if (n.nodeType === Node.TEXT_NODE) {
        append((n.nodeValue || "").replace(/\u00a0/g, " ").replace(/\u200b/g, ""), f);
        continue;
      }
      if (!(n instanceof Element)) continue;
      if (n instanceof HTMLElement && !n.isContentEditable && n.getAttribute("contenteditable") === "false") continue;
      if (n.tagName === "BR") { if (n !== p.lastChild || !n.previousSibling) append("\n", f); continue; }
      if (n.tagName === "IMG") continue;
      const next = {...f};
      const key = tags[n.tagName];
      if (key) next[key] = true;
      const rp = n.getAttribute("data-rp");
      if (rp !== null) {
        const [owner, r] = rp.split(":").map(Number);
        next.r = owner === pi ? r : -1;
      }
      if (n instanceof HTMLElement || n instanceof SVGElement) {
        const st = n.style;
        if (/^(bold|[6-9]00)$/.test(st.fontWeight)) next.b = true;
        else if (st.fontWeight === "normal" || st.fontWeight === "400") next.b = false;
        if (st.fontStyle === "italic") next.i = true;
        if (/underline/.test(st.textDecorationLine || st.textDecoration)) next.u = true;
        if (/line-through/.test(st.textDecorationLine || st.textDecoration)) next.s = true;
      }
      walk(n, next);
    }
  }
  walk(p, {r:-1});
  return out.length === 1 && out[0].t === "\n" ? [] : out;
}

/** Пустой data-pi, как и в старом редакторе, означает первый абзац.
 * @param {Element} root @param {boolean} includeLocked
 */
function collect(root, includeLocked) {
  /** @type {Map<number,(Paragraph|null)[]>} */
  const groups = new Map();
  for (const p of Array.from(root.querySelectorAll("[data-pi]"))) {
    const pi = Number(p.getAttribute("data-pi")), locked = p.hasAttribute("data-locked");
    if (pi < 0 || (includeLocked ? !locked && p.closest("[data-locked]") : locked)) continue;
    const paragraphs = groups.get(pi) || [];
    paragraphs.push(locked ? null : {runs:runs(p, pi)});
    groups.set(pi, paragraphs);
  }
  return groups;
}

/** @param {Element} root @returns {Map<number,string>} */
export function dvOrig(root) {
  return new Map(Array.from(collect(root, false), ([pi, paras]) => [pi, JSON.stringify(paras)]));
}

/** @param {Element} root @param {ReadonlyMap<number,string>} orig
 * @returns {{pi:number,paras:Paragraph[]}[]}
 */
export function dvParaEdits(root, orig) {
  const groups = collect(root, true);
  const edits = [];
  for (const [pi, was] of orig) {
    const now = groups.get(pi);
    if (!now) { edits.push({pi, paras:[]}); continue; }
    if (now.some(p => p === null) || JSON.stringify(now) === was) continue;
    edits.push({pi, paras:now.filter(p => p !== null)});
  }
  return edits;
}
