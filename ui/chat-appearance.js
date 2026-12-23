/* A second webview has its own DOM and font registry. Share semantic tokens, not
   the parent document, its stylesheet text, font paths or arbitrary CSS rules. */
const ChatAppearance = (() => {
  const tokens = ("paper paper-2 grid margin ink ink-2 ink-3 line line-2 cover cover-2 cover-ink cover-dim ribbon pen uv uv-glow fluo g5 g4 g3 g2 card card-shadow theme-shadow focus r-s r-m r-l font-ui font-head font-mono fs action action-on").split(" ").map(k => "--"+k);
  const skins = new Set("notebook liquid glass fluent swiss soft brutal news terminal neon archive orbit draft".split(" "));
  const shape = o => o ? ({
    radius: Math.max(0, Math.min(30, Number(o.radius ?? 14)||0)),
    border: Math.max(0, Math.min(4, Number(o.border ?? 1)||0)),
    blur: Math.max(0, Math.min(24, Number(o.blur)||0)),
    caps: o.caps === true, btn:["pill","square"].includes(o.btn)?o.btn:"base",
    shadow:["none","soft","strong","hard"].includes(o.shadow)?o.shadow:"base",
    density:["compact","roomy"].includes(o.density)?o.density:"normal",
    pattern:["grid","lines","dots","none"].includes(o.pattern)?o.pattern:"base",
    margin:["on","off"].includes(o.margin)?o.margin:"base"
  }) : null;
  function collect(custom, fonts) {
    const root=document.documentElement, body=document.body, css=getComputedStyle(document.getElementById("app") || root);
    const vars={};
    for (const k of tokens) { const v=css.getPropertyValue(k).trim(); if(v) vars[k]=v; }
    return { vars,skin:root.dataset.skin||"notebook",dark:root.hasAttribute("data-dark"),
      lightAccents:root.hasAttribute("data-light-accents"),glass:root.hasAttribute("data-glass"),
      solid:root.hasAttribute("data-solid-glass"),noAnim:body.classList.contains("no-anim"),
      noFx:body.classList.contains("no-fx"),clear:Number(body.style.getPropertyValue("--glass-clear"))||0,
      custom:custom ? shape(custom.opts || {}) : null,fonts };
  }
  function apply(t) {
    if(!t?.vars) return;
    const root=document.documentElement, body=document.body, app=document.getElementById("chatApp");
    const skin=skins.has(t.skin)?t.skin:"notebook"; root.dataset.skin=app.dataset.style=skin;
    for(const [attr,v] of [["dark",t.dark],["light-accents",t.lightAccents],["solid-glass",t.solid],["glass",t.glass]]) root.toggleAttribute("data-"+attr,v===true);
    body.classList.toggle("no-anim",t.noAnim===true);body.classList.toggle("no-fx",t.noFx===true);
    body.style.setProperty("--glass-clear",String(Math.max(0,Math.min(30,Number(t.clear)||0))));
    for(const k of tokens) {
      const v=t.vars[k];
      if(typeof v==="string" && v.length<500 && !/[;{}\\]|url\s*\(/i.test(v))root.style.setProperty(k,v);
      else root.style.removeProperty(k);
    }
    const opts=shape(t.custom);
    let st=document.querySelector("#chatCustomShape");
    if(opts) {
      root.dataset.cstyle="chat-local";
      if(!st){st=document.createElement("style");st.id="chatCustomShape";document.head.append(st);}
      st.textContent=customStyleCss({id:"chat-local",opts});
    } else {delete root.dataset.cstyle;st?.remove();}
  }
  return {collect,apply};
})();
