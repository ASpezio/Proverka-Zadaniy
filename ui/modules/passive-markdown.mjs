/** Markdown → HTML для просмотра (без внешних библиотек): заголовки, списки, цитаты, код, жирный/курсив, ссылки. */
/** @param {string} src @param {(text: string) => string} esc @param {number} [inlineLimit] */
export function mdToHtml(src, esc, inlineLimit = Infinity) {
  /** @param {string} t */
  // Длинную строку внешнего описания сохраняем целиком без поиска парных маркеров.
  const inline = (t) => t.length > inlineLimit ? esc(t) : esc(t)
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<b>$1</b>").replace(/__([^_]+)__/g, "<b>$1</b>")
    .replace(/(^|[^*])\*([^*\s][^*]*)\*/g, "$1<i>$2</i>")
    .replace(/!?\[([^\]]+)\]\(([^)]+)\)/g, "<u>$1</u>");
  /** @type {string[]} */
  const out = [];
  /** @type {"ul" | "ol" | null} */
  let list = null;
  let code = false;
  /** @type {string[]} */
  let buf = [];
  const flushList = () => { if (list) { out.push(`</${list}>`); list = null; } };
  for (const line of src.replace(/\r/g, "").split("\n")) {
    if (/^```/.test(line)) { if (code) { out.push(`<pre><code>${esc(buf.join("\n"))}</code></pre>`); buf = []; } else flushList(); code = !code; continue; }
    if (code) { buf.push(line); continue; }
    let mm;
    if ((mm = /^(#{1,6})\s+(.*)$/.exec(line))) { flushList(); out.push(`<h${Math.min(mm[1].length + 1, 6)}>${inline(mm[2])}</h${Math.min(mm[1].length + 1, 6)}>`); }
    else if ((mm = /^\s*[-*+•]\s+(.*)$/.exec(line))) { if (list !== "ul") { flushList(); out.push("<ul>"); list = "ul"; } out.push(`<li>${inline(mm[1])}</li>`); }
    else if ((mm = /^\s*\d+[.)]\s+(.*)$/.exec(line))) { if (list !== "ol") { flushList(); out.push("<ol>"); list = "ol"; } out.push(`<li>${inline(mm[1])}</li>`); }
    else if ((mm = /^>\s?(.*)$/.exec(line))) { flushList(); out.push(`<blockquote>${inline(mm[1])}</blockquote>`); }
    else if (/^\s*(-{3,}|\*{3,})\s*$/.test(line)) { flushList(); out.push("<hr>"); }
    else if (!line.trim()) flushList();
    else { flushList(); out.push(`<p>${inline(line)}</p>`); }
  }
  if (code) out.push(`<pre><code>${esc(buf.join("\n"))}</code></pre>`);
  flushList();
  return out.join("");
}
