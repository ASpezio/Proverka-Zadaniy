// Проверенный набор PNG для одного открытого просмотрщика. Нет IPC, путей,
// отправки в модель или постоянного хранения. Расположение объектов не пересчитывается.
const MIB = 1024 * 1024;
const MAX_FILE = 16 * MIB;
const sig = [137,80,78,71,13,10,26,10];

/** @param {Uint8Array} b @param {number} aspect высота / ширина */
function inspectPng(b, aspect) {
  const err = () => new Error("Нужен обычный статический PNG, экспортированный PowerPoint.");
  if (b.length < 45 || b.length > MAX_FILE || sig.some((v,i)=>b[i]!==v)) throw err();
  const view = new DataView(b.buffer,b.byteOffset,b.byteLength);
  const u32 = /** @param {number} n */ n => view.getUint32(n);
  const tag = /** @param {number} n */ n => String.fromCharCode(...b.subarray(n,n+4));
  if (u32(8)!==13 || tag(12)!=="IHDR") throw err();
  const width=u32(16),height=u32(20);
  if (!width || !height || width>8192 || height>8192 || width*height>16_777_216)
    throw Error("Слишком большой PNG: максимум 8192 пикселя по стороне и 16,7 Мп.");
  if (!Number.isFinite(aspect) || aspect<=0 || Math.abs(height-width*aspect)>Math.max(1.1,width*aspect*.002))
    throw Error("Пропорции PNG не совпадают с размером слайда этой презентации.");
  let data=false, end=false, chunks=0;
  for(let i=8;i+12<=b.length;){
    const len=u32(i),t=tag(i+4); if (++chunks>65536 || i+len+12>b.length || t==="acTL" || t==="fcTL" || t==="fdAT") throw err();
    if (t==="IDAT") data=true;
    i+=len+12;
    if(t==="IEND"){if(len || i!==b.length)throw err();end=true;break;}
  }
  if(!data || !end) throw err();
  return {width,height};
}

/** @param {File[]} files @param {number} count */
export function orderExport(files,count) {
  if (!Number.isInteger(count) || count<1 || count>256 || files.length!==count)
    throw Error("Выберите все PNG этой презентации: по одному файлу на каждый слайд, включая скрытые (до 256 слайдов).");
  if (files.some(f=>!f.size || f.size>MAX_FILE) || files.reduce((n,f)=>n+f.size,0)>96*MIB)
    throw Error("Лимит экспорта: 16 МиБ на PNG и 96 МиБ на презентацию.");
  if (count===1 && /\.png$/i.test(files[0].name)) return files.slice();
  /** @type {Map<number,File>} */
  const sorted=new Map();let prefix="";
  for(const f of files){
    const m=/^(.*?)(\d{1,5})\.png$/iu.exec(f.name);
    if(!m || +m[2]<1 || +m[2]>count || sorted.has(+m[2]) || (sorted.size && prefix!==m[1].toLowerCase()))
      throw Error("Не удалось однозначно определить порядок слайдов. Выберите один полный экспорт с номерами от 1 без пропусков и повторов, например Слайд1.png, Слайд2.png.");
    prefix=m[1].toLowerCase();sorted.set(+m[2],f);
  }
  return [...sorted].sort(([a],[b])=>a-b).map(([,f])=>f);
}

/** @param {Blob} file @param {number} ratio */
export async function inspectExport(file,ratio) {
  if(!file.size || file.size>MAX_FILE)throw Error("Некорректный размер PNG.");
  const {width,height}=inspectPng(new Uint8Array(await file.arrayBuffer()),ratio);
  // Сначала проверяем лимиты по заголовку, затем возможности реального декодера.
  const im=await createImageBitmap(file);
  try{if(im.width!==width || im.height!==height)throw Error("Не удалось подтвердить размер PNG.");}
  finally{im.close();}
  return {width,height};
}

/** @param {File[]} input @param {number} count @param {number} ratio @param {()=>boolean} alive */
export async function validateExport(input,count,ratio,alive) {
  const files=orderExport(input,count);
  let pixels=0, w=0,h=0;
  for(const f of files){
    if(!alive())throw Error("Чтение отменено.");
    const {width,height}=await inspectExport(f,ratio);
    if(w && (width!==w || height!==h))throw Error("Размеры слайдов в одном экспорте должны совпадать.");
    w=width;h=height;
    if((pixels+=w*h)>256_000_000) throw Error("Суммарное разрешение превышает 256 Мп. Экспортируйте слайды в меньшем разрешении.");
  }
  return files;
}
