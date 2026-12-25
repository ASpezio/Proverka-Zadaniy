// Геометрия DrawingML в координатах фигуры. Числа и имена направляющих
// интерпретируются локально; из файла нельзя передать SVG, CSS или код.
import { presetShapes } from "./ppt-presets.mjs";

/** @typedef {[number,number,string,boolean,string[]]} PathDef */
/** @typedef {[string,string,string,string]} TextRect */
/** @typedef {[string[],string[],PathDef[],(TextRect|null)?]} GeometryDef */
/** @typedef {{geom?:string,geomW?:number,geomH?:number,adjust?:string[],customGeom?:GeometryDef}} Shape */
/** @typedef {{d:string,fill:string,stroke:boolean}} ShapePath */

const DEG = Math.PI / 10800000, TURN = 21600000;
const id = /^[A-Za-z0-9_][\w.-]{0,62}$/;
const decimal = /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/;
const r = (/** @type {number} */ n) => Number(n.toFixed(5));
const flags = new Set(["norm","none","lighten","lightenLess","darken","darkenLess"]);

/** @param {number} w @param {number} h @param {string[]} defaults @param {string[]} overrides @param {string[]} guides */
function guideReader(w,h,defaults,overrides,guides) {
  /** @type {Map<string,number>} */
  const vars = new Map(Object.entries({w,h,l:0,t:0,r:w,b:h,hc:w/2,vc:h/2,ss:Math.min(w,h),ls:Math.max(w,h)}));
  /** @param {string} token */
  const read = token => {
    const stored = vars.get(token);
    if (stored !== undefined) return stored;
    if (decimal.test(token)) {
      const n = Number(token);
      if (Number.isFinite(n) && Math.abs(n) <= 1e16) return n;
    }
    const dim = /^(w|h|ss)d([1-9]\d{0,3})$/.exec(token);
    if (dim) return (dim[1]==="w"? w : dim[1]==="h"? h : Math.min(w,h)) / Number(dim[2]);
    const angle = /^(\d{0,3})cd([1-9]\d{0,3})$/.exec(token);
    if (angle) return (angle[1]?Number(angle[1]):1) * TURN / Number(angle[2]);
    throw Error("Неизвестная координата");
  };
  /** @param {string} line */
  const apply = line => {
    if (typeof line !== "string" || line.length>256) throw Error("Неверная направляющая");
    const [key,op,...args]=line.trim().split(/\s+/);
    if (!id.test(key)) throw Error("Неверное имя направляющей");
    const [x,y,z]=args.map(read);
    let v;
    switch(op) {
      case "val": v=x; break;
      case "*/": v=z===0?0:x*y/z; break;
      case "+-": v=x+y-z; break;
      case "+/": v=z===0?0:(x+y)/z; break;
      case "?:": v=x>0?y:z; break;
      case "abs": v=Math.abs(x); break;
      case "at2": v=Math.atan2(y,x)/DEG; break;
      case "cat2": v=x*Math.cos(Math.atan2(z,y)); break;
      case "sat2": v=x*Math.sin(Math.atan2(z,y)); break;
      case "cos": v=x*Math.cos(y*DEG); break;
      case "sin": v=x*Math.sin(y*DEG); break;
      case "tan": v=x*Math.tan(y*DEG); break;
      case "max": v=Math.max(x,y); break;
      case "min": v=Math.min(x,y); break;
      case "mod": v=Math.hypot(x,y,z); break;
      case "pin": v=Math.max(x,Math.min(y,z)); break;
      case "sqrt": v=Math.sqrt(Math.max(0,x)); break;
      default: throw Error("Неизвестная формула");
    }
    if (!Number.isFinite(v)) throw Error("Нет числового значения");
    vars.set(key,v);
  };
  for (const list of [defaults,overrides,guides]) {
    if (!Array.isArray(list) || list.length>2048) throw Error("Слишком много направляющих");
    list.forEach(apply);
  }
  return read;
}

/** @param {Shape} sh @param {number} width @param {number} height */
function shapeSpace(sh,width,height) {
  const geo=sh.customGeom ?? (Object.hasOwn(presetShapes,sh.geom || "") ? presetShapes[sh.geom || ""] : undefined);
  if (!geo || !Number.isFinite(width) || !Number.isFinite(height) || width<0 || height<0) return null;
  const w=Number.isFinite(sh.geomW) && Number(sh.geomW)>0 ? Number(sh.geomW) : Math.max(width,1)*9525;
  const h=Number.isFinite(sh.geomH) && Number(sh.geomH)>0 ? Number(sh.geomH) : Math.max(height,1)*9525;
  return {geo,w,h};
}

/**
 * DrawingML text rectangle, before bodyPr margins. It is defined in shape,
 * not path viewport coordinates and varies with geometry adjustments.
 * @param {Shape} sh @param {number} width @param {number} height
 * @returns {{x:number,y:number,w:number,h:number} | null}
 */
export function pptTextBounds(sh,width,height) {
  const space=shapeSpace(sh,width,height);
  if (!space || width===0 || height===0) return null;
  try {
    const {geo,w,h}=space;
    const [defaults,guides,,bounds]=geo;
    if (!Array.isArray(bounds) || bounds.length!==4 || !bounds.every(t=>typeof t==="string" && t.length<=63)) return null;
    const read=guideReader(w,h,defaults,sh.adjust || [],guides);
    const [l,t,rr,b]=bounds.map(read);
    const x=l*width/w,y=t*height/h,ww=(rr-l)*width/w,hh=(b-t)*height/h;
    if(![x,y,ww,hh].every(n=>Number.isFinite(n) && Math.abs(n)<=1e8) || ww<=0 || hh<=0) return null;
    return {x:r(x),y:r(y),w:r(ww),h:r(hh)};
  } catch { return null; }
}

/** @param {Shape} sh @param {number} width @param {number} height @returns {ShapePath[] | null} */
export function pptGeometry(sh,width,height) {
  const space=shapeSpace(sh,width,height);
  if (!space) return null;
  try {
    const {geo,w,h}=space;
    const [defaults,guides,paths]=geo;
    if (!paths.length || paths.length>96) return null;
    const read=guideReader(w,h,defaults,sh.adjust || [],guides);
    const result=[];
    let remaining=4096;
    for (const [gridW,gridH,fill,stroke,commands] of paths) {
      if (!Array.isArray(commands) || (remaining-=commands.length)<0) return null;
      const sx=width/(gridW>0?gridW:w), sy=height/(gridH>0?gridH:h);
      /** @param {number} n @param {number} scale */
      const out=(n,scale)=>{
        const x=n*scale;
        if (!Number.isFinite(x) || Math.abs(x)>1e8) throw Error("Координата вне диапазона");
        return r(x);
      };
      /** @param {number} a @param {number} b */
      const pt=(a,b)=>out(a,sx)+" "+out(b,sy);
      let x=0,y=0,mx=0,my=0,d="";
      for (const cmd of commands) {
        if(typeof cmd!=="string" || cmd.length>440) return null;
        const [op,...raw]=cmd.split(" ");
        const args=raw.map(read);
        if ((op==="M" || op==="L") && args.length===2) {
          [x,y]=args; d+=op+pt(x,y); if(op==="M"){mx=x;my=y;}
        } else if ((op==="Q" && args.length===4) || (op==="C" && args.length===6)) {
          d+=op;
          for(let i=0;i<args.length;i+=2){x=args[i];y=args[i+1];d+=(i?" ":"")+pt(x,y);}
        } else if(op==="Z" && !args.length) {d+="Z";x=mx;y=my;}
        else if(op==="A" && args.length===4) {
          const rx=Math.abs(args[0]), ry=Math.abs(args[1]), start=args[2], sweep=Math.max(-TURN,Math.min(TURN,args[3]));
          if (!sweep || !rx || !ry) continue;
          // Углы OOXML отсчитываются от луча через центр эллипса,
          // а не от эксцентрической аномалии. Полный круг разбиваем на две дуги.
          /** @param {number} angle */
          const radial=angle=>{
            const t=angle*DEG, p=Math.atan2(rx*Math.sin(t),ry*Math.cos(t));
            return [rx*Math.cos(p),ry*Math.sin(p)];
          };
          const [dx,dy]=radial(start), cx=x-dx, cy=y-dy;
          const n=Math.ceil(Math.abs(sweep)/(TURN/2));
          for(let k=1;k<=n;k++){
            const [ex,ey]=radial(start+sweep*k/n);
            x=cx+ex;y=cy+ey;
            d+="A"+pt(rx,ry)+" 0 0 "+(sweep>0?"1 ":"0 ")+pt(x,y);
          }
        } else return null;
      }
      if(d) result.push({d,fill:flags.has(fill)?fill:"norm",stroke:stroke!==false});
    }
    return result.length ? result : null;
  } catch { return null; }
}
