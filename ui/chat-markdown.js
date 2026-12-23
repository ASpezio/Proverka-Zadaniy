"use strict";
// Model output is data. All tags and UI actions below are chosen locally, never
// parsed from supplied HTML. No image, hyperlink or other resource is loaded.
const ChatMarkdown = (() => {
  const element = (tag, cls, value) => {
    const node = document.createElement(tag);
    if (cls) node.className = cls;
    if (value != null) node.textContent = value;
    return node;
  };
  const labels = { exact: "Точное совпадение", multiple: "Несколько совпадений", similar: "Только похожий фрагмент", missing: "Не найдено в источнике", unattributed: "Источник не указан" };
  const validLocation = l => l && Number.isSafeInteger(l.start) && l.start >= 0 && Number.isSafeInteger(l.end) && l.end > l.start;
  const listItem = /^( *)([-+*]|\d{1,9}[.)])\s+(.+)$/;
  const heading = /^ {0,3}(#{1,6})[ \t]+(.+)$/;
  const rule = /^ {0,3}(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,})$/;
  const fence = /^ {0,3}(`{3,}|~{3,})(.*)$/;
  const blockQuote = /^ {0,3}> ?/;
  const divider = /^:?-{3,}:?$/;
  function cells(line) {
    // Keep literal pipes in citations, code spans and escaped cell values.
    let s = line.trim().replace(/^\|/, "").replace(/(?<!\\)\|$/, ""), start = 0, out = [];
    for (let i=0;i<s.length;i++) {
      if (s[i] === "\\") { i++; continue; }
      if (s[i] === "`" || s.startsWith("[[",i)) {
        const code = s[i] === "`", n = s.indexOf(code ? "`" : "]]",i+(code?1:2));
        if (n >= 0) { i=n+(code?0:1); continue; }
      }
      if (s[i] === "|") { out.push(s.slice(start,i).trim());start=i+1;if(out.length>=24)return []; }
    }
    out.push(s.slice(start).trim());return out;
  }

  function render(message) {
    const body = element("div", "body chat-md"), details = element("details","chat-sources");
    const refs = new Map(), rows = [], seen = new Set();
    // The Rust runner stores external_safe (true OR false) only on locally
    // generated messages; clean_import removes it even for same-profile files.
    const local = message.status === "done" && typeof message.external_safe === "boolean";
    for (const c of Array.isArray(message.citations) ? message.citations.slice(0,80) : []) {
      if (!c || typeof c !== "object" || typeof c.quote !== "string" || !c.quote.trim()) continue;
      const id = typeof c.source === "string" && /^S\d{1,4}$/.test(c.source) ? c.source : "";
      const loc = Array.isArray(c.locations) ? c.locations.filter(validLocation).slice(0,2) : [];
      const verified = !!(local && id && c.match === "exact" && c.hallucinated === false && loc.length === 1);
      const state = verified ? labels.exact : local && c.match !== "exact" && Object.hasOwn(labels,c.match) ? labels[c.match] : "Не проверено";
      const key=id+"|"+c.quote;
      if(seen.has(key))continue;
      seen.add(key);
      const row = element("li");
      row.tabIndex = -1;
      const name = typeof c.source_label === "string" ? c.source_label.slice(0,500) : "";
      row.append(element("strong",null,[id,name].filter(Boolean).join(" · ") || "Без указанного источника"),
        element("span","chat-source-status",state),element("q",null,c.quote.slice(0,8000)));
      if (verified) row.append(element("small",null,`Позиция в нормализованном тексте (UTF-16): ${loc[0].start}–${loc[0].end}`));
      if (id) refs.set(key,{verified,state,row});
      rows.push(row);
    }
    if (rows.length) {
      const list=element("ol");list.append(...rows);
      details.append(element("summary",null,"Источники ответа · "+rows.length),list);
    }
    let budget = 3200;
    function inline(parent, s, depth=0) {
      if (!s || depth >= 5 || budget < 1 || s.length > 12000) {parent.append(s); return;}
      const token=/\\[\\*`_~|\[\]#>]|\[\[|!?\[|\*{1,3}|_{1,3}|`+|~~|\n/g;
      let start=0,m;
      while ((m=token.exec(s)) && budget>0) {
        const mark=m[0], from=m.index, after=token.lastIndex;
        let to=after, node=null;
        if (mark[0]==="\\") node=mark[1];
        else if (mark==="\n") node=element("br");
        else if (mark==="[[") {
          const close=s.indexOf("]]",after);
          if(close<0)continue;
          const raw=s.slice(after,close), sep=raw.indexOf("|");
          if (!raw.trim()) node="";
          // A bare ID is a mention, not a quotation, even if some *other*
          // quotation from this source was verified.
          else if (/^S\d{1,4}$/.test(raw)) node=element("span","chat-cite-badge",raw+" · ссылка модели");
          else if (sep>0 && /^S\d{1,4}$/.test(raw.slice(0,sep)) && raw.slice(sep+1).trim()) {
            const id=raw.slice(0,sep), quote=raw.slice(sep+1), ref=refs.get(raw);
            const state=ref?.state||"Не проверено";
            const badge=element(ref?.verified?"button":"span","chat-cite-badge",id+" · "+state);
            if (ref?.verified) {
              badge.type="button";badge.setAttribute("aria-label","Показать источник "+id+": "+state);
              badge.addEventListener("click",()=>{details.open=true;ref.row.focus();});
            }
            node=element("span","chat-citation");node.append(element("q",null,quote),document.createTextNode(" "),badge);
          } else continue;
          to=close+2;
        } else if (mark.endsWith("[")) {
          // Represent Markdown links and images as plain text, never as URL attributes.
          const labelEnd=s.indexOf("](",after);
          if(labelEnd<0 || labelEnd-after>800 || s.slice(after,labelEnd).includes("["))continue;
          const urlEnd=s.indexOf(")",labelEnd+2);if(urlEnd<0 || urlEnd-labelEnd>2048)continue;
          const label=s.slice(after,labelEnd),url=s.slice(labelEnd+2,urlEnd);
          node=mark==="![" ? "Изображение: "+(label||"без подписи") : (label||url)+(label&&url?" ("+url+")":"");
          to=urlEnd+1;
        } else {
          const close=s.indexOf(mark,after);if(close<=after)continue;
          const content=s.slice(after,close);
          if(mark[0]==="`") node=element("code",null,content);
          else {
            if(/^\s|\s$/u.test(content) || (mark[0]==="_" && /[\p{L}\p{N}]/u.test(s[from-1]||"") && /[\p{L}\p{N}]/u.test(s[after]||"")))continue;
            node=element(mark==="~~"?"del":mark.length===1?"em":"strong");
            if(mark.length===3){const em=element("em");inline(em,content,depth+1);node.append(em);}
            else inline(node,content,depth+1);
          }
          to=close+mark.length;
        }
        parent.append(s.slice(start,from),node);start=to;token.lastIndex=to;budget--;
      }
      if(start<s.length)parent.append(s.slice(start));
    }
    function blocks(parent,lines,depth=0) {
      let i=0;
      const tableAt=j=> {
        if(j+1>=lines.length || !lines[j].includes("|") || !lines[j+1].includes("|") || lines[j].length>12000 || lines[j+1].length>400)return false;
        const ds=cells(lines[j+1]), hs=cells(lines[j]);
        return ds.length>0&&hs.length===ds.length&&ds.every(x=>divider.test(x));
      };
      const starts=j=>!lines[j].trim()||fence.test(lines[j])||heading.test(lines[j])||rule.test(lines[j])||listItem.test(lines[j])||blockQuote.test(lines[j])||tableAt(j);
      while(i<lines.length) {
        if(!lines[i].trim()){i++;continue;}
        if(--budget<=0 || depth>5){parent.append(element("div","chat-md-plain",lines.slice(i).join("\n")));break;}
        const line=lines[i],open=fence.exec(line),h=heading.exec(line);
        if(open) {
          const parts=[],closing=new RegExp("^ {0,3}"+open[1][0]+"{"+open[1].length+",}[ \\t]*$");i++;
          while(i<lines.length&&!closing.test(lines[i]))parts.push(lines[i++]);
          if(i<lines.length)i++;
          const pre=element("pre");pre.append(element("code",null,parts.join("\n")));parent.append(pre);
        } else if(h){const hd=element("h"+Math.min(6,h[1].length+1));inline(hd,h[2]);parent.append(hd);i++;}
        else if(rule.test(line)){parent.append(element("hr"));i++;}
        else if(blockQuote.test(line)){
          const q=element("blockquote"),qs=[];
          while(i<lines.length&&blockQuote.test(lines[i]))qs.push(lines[i++].replace(blockQuote,""));
          blocks(q,qs,depth+1);parent.append(q);
        } else if(tableAt(i)) {
          const header=cells(lines[i]);i+=2;
          const wrap=element("div","chat-table-scroll"),table=element("table"),head=element("thead"),tbody=element("tbody");
          wrap.tabIndex=0;wrap.setAttribute("role","region");wrap.setAttribute("aria-label","Таблица ответа");
          const addRow=(target,fields,head)=>{const tr=element("tr");for(const value of fields){const cell=element(head?"th":"td");if(head)cell.scope="col";inline(cell,value);tr.append(cell);budget--;}target.append(tr);};
          addRow(head,header,true);
          while(i<lines.length&&budget>0&&lines[i].length<=12000&&lines[i].includes("|")){const fields=cells(lines[i]);if(fields.length!==header.length)break;addRow(tbody,fields,false);i++;}
          table.append(head,tbody);wrap.append(table);parent.append(wrap);
        } else if(listItem.test(line)) {
          const stack=[];
          while(i<lines.length && budget>0){
            const it=listItem.exec(lines[i]);
            if(!it) {
              if(stack.length&&lines[i].trim()&&/^ {2,}\S/.test(lines[i])){const li=stack.at(-1).li;li.append(element("br"));inline(li,lines[i++].trimStart());continue;}
              break;
            }
            const indent=it[1].length,tag=/\d/.test(it[2][0])?"ol":"ul";
            while(stack.length&&stack.at(-1).indent>indent)stack.pop();
            if(stack.at(-1)?.indent===indent&&stack.at(-1).tag!==tag)stack.pop();
            if(!stack.length||stack.at(-1).indent<indent){
              if(stack.length>=8)stack.pop();
              const list=element(tag);if(tag==="ol")list.start=parseInt(it[2],10);
              (stack.at(-1)?.li||parent).append(list);stack.push({indent,tag,list,li:null});
            }
            const top=stack.at(-1);top.li=element("li");top.list.append(top.li);inline(top.li,it[3]);i++;budget--;
          }
        } else {
          const p=element("p"),ls=[line];i++;
          while(i<lines.length&&!starts(i))ls.push(lines[i++]);
          inline(p,ls.join("\n"));if(p.textContent.trim() || p.childElementCount)parent.append(p);
        }
      }
    }
    const raw=String(message.body||""), limit=80000;
    blocks(body,raw.slice(0,limit).replace(/\r\n?/g,"\n").split("\n"));
    if(raw.length>limit)body.append(element("div","chat-md-plain",raw.slice(limit)));
    return {body,details:rows.length?details:null};
  }
  return Object.freeze({render});
})();
