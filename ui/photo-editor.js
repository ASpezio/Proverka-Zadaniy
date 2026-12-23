// The viewer's rotate button only moves the view. This editor deliberately
// produces a separate, bounded OCR input. No camera, remote URL or upload here.
async function openWorkPhotoEditor(work) {
  const pages=work.page_list.filter(p=>p.editable);
  if(!pages.length)return;
  const md=simpleModal("Подготовить фото для модели",`
    <label class="field"><span>Страница работы</span><select id="pePage" class="input select">${pages.map(p=>'<option value="'+p.i+'">'+(p.i+1)+'. '+esc(p.name)+(p.prepared?' · есть копия':'')+'</option>').join("")}</select></label>
    <p class="small muted">Начните с оригинала. Изменения попадут только в копию для распознавания. Файл студента и оценки в журнале не меняются.</p>
    <figure class="pe-figure"><canvas id="peView" aria-label="Предпросмотр копии для модели"></canvas><figcaption class="small" id="peSize"></figcaption></figure>
    <fieldset id="peTools"><legend>Обрезать от края, %</legend><div class="pe-grid">${[["left","Слева"],["right","Справа"],["top","Сверху"],["bottom","Снизу"]].map(([key,title])=>'<label class="field"><span>'+title+'</span><input class="input" type="number" step="1" min="0" max="95" data-edge="'+key+'" value="0"></label>').join("")}</div></fieldset>
    <div class="section-actions"><button type="button" class="btn" id="peRotate">Поворот ↻ 90°</button><label class="field"><span>Контраст: <output id="peFactor">100%</output></span><input type="range" min="50" max="200" value="100" step="5" id="peContrast"></label></div>
    <p class="small" id="peMessage" role="status"></p>`,{width:720,foot:'<button class="btn ghost" id="peReset">Вернуть оригинал для модели</button><span style="flex:1"></span><button class="btn primary" id="peSave" disabled>Сохранить копию</button>'});
  const q=s=>md.el.querySelector(s), canvas=q("#peView"), save=q("#peSave"),reset=q("#peReset"),page=q("#pePage"),note=q("#peMessage");
  const edges=Array.from(md.el.querySelectorAll("[data-edge]"));let angle=0,source=null,load=0,img=null,busy=false;
  function paint(){
    if(!img||busy)return;
    const rect={};for(const input of edges)rect[input.dataset.edge]=input.valueAsNumber;
    save.disabled=true;const c=q("#peContrast").valueAsNumber;q("#peFactor").textContent=c+"%";
    if(Object.values(rect).some(x=>!Number.isFinite(x)||x<0||x>95)||rect.left+rect.right>=100||rect.top+rect.bottom>=100){
      note.textContent="Оставьте хотя бы часть листа: сумма двух противоположных полей должна быть меньше 100%.";return;
    }
    const sw=img.naturalWidth,sh=img.naturalHeight,x=Math.floor(sw*rect.left/100),y=Math.floor(sh*rect.top/100);
    const cw=Math.max(1,Math.round(sw*(100-rect.left-rect.right)/100)),ch=Math.max(1,Math.round(sh*(100-rect.top-rect.bottom)/100));
    // Match the model's max-side preference without allocating source-sized canvases.
    const maxSide=Math.min(2048,Number(settings().media?.max_side ?? 1600)||2048),k=Math.min(1,maxSide/Math.max(cw,ch));
    const w=Math.max(1,Math.round(cw*k)),h=Math.max(1,Math.round(ch*k));
    canvas.width=angle%2?h:w;canvas.height=angle%2?w:h;
    const ctx=canvas.getContext("2d");ctx.fillStyle="#fff";ctx.fillRect(0,0,canvas.width,canvas.height);ctx.translate(canvas.width/2,canvas.height/2);ctx.rotate(angle*Math.PI/2);
    ctx.imageSmoothingQuality="high";ctx.filter='contrast('+c+'%)';ctx.drawImage(img,x,y,cw,ch,-w/2,-h/2,w,h);
    q("#peSize").textContent="Копия для распознавания · "+canvas.width+" × "+canvas.height+" px · поворот "+angle*90+"°";
    note.textContent=source.prepared?"У этой страницы уже есть копия. Сохранение заменит её; исходное фото останется без изменений.":"Копия ещё не сохранена. Открытие редактора ничего не отправляет.";
    save.disabled=false;
  }
  async function show(){
    const t=++load;img=null;source=null;angle=0;save.disabled=reset.disabled=true;canvas.width=canvas.height=1;q("#peSize").textContent="";
    edges.forEach(e=>e.value="0");q("#peContrast").value=100;note.textContent="Читаю оригинал…";
    try{
      const data=await api("edit_photo_source",{id:work.id,page:Number(page.value)});const im=new Image();im.src=data.src;await im.decode();
      if(t!==load||!md.el.isConnected)return;source={revision:data.revision,page_key:data.page_key,prepared:data.prepared};img=im;reset.disabled=!data.prepared;paint();
    }catch(e){if(t===load)note.textContent=String(e);}
  }
  async function apply(restore){
    if(busy||!source||(!restore&&save.disabled))return;
    try{
      busy=true;save.disabled=reset.disabled=page.disabled=true;
      const data={id:work.id,page:Number(page.value),revision:source.revision,page_key:source.page_key,reset:restore};
      if(!restore){data.b64=canvas.toDataURL("image/jpeg",.92).split(",")[1];if(data.b64.length>(3<<20)*4/3)throw Error("Копия превышает 3 МиБ. Обрежьте ненужные поля.");}
      await api("edit_photo_page",data);md.close();toast(restore?"Для модели возвращён оригинал":"Копия сохранена для распознавания");await refresh();await openWork(work.id);
    }catch(e){note.textContent=String(e);page.disabled=false;save.disabled=false;reset.disabled=!source.prepared;}
    finally{busy=false;}
  }
  q("#peRotate").onclick=()=>{angle=(angle+1)%4;paint();};edges.forEach(e=>e.oninput=paint);q("#peContrast").oninput=paint;page.onchange=show;reset.onclick=()=>apply(true);save.onclick=()=>apply(false);await show();
}
