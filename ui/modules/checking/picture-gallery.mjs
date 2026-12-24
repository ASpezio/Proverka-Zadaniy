export function createPictureGallery({ $, $$, trimText, esc, ICON, api, openWorkPhotoEditor, settings, toast }) {
  // Фото, сканы PDF и изображения из документов. В src попадают только данные
  // из ядра, пути остаются для явно запрошенного открытия внешней программой.
  const photoPath = path => /\.(?:png|jpe?g|gif|webp|bmp|avif)$/i.test(path);

  async function loadPicture(w, page, preview = false) {
    const data = w.id
      ? await api("work_image", { id: w.id, page: page.i, preview })
      : await api("doc_view", { path: page.src });
    const image = new Image();
    image.alt = page.name;
    image.draggable = false;
    image.src = data.src;
    try { await image.decode(); }
    catch (_) {
      if (preview && w.id) return loadPicture(w, page);
      throw new Error("Не удалось прочитать изображение");
    }
    return { image, path: data.path || page.src, transcript: data.transcript || "" };
  }

  let thumbObserver;
  function stopThumbnails() {
    thumbObserver?.disconnect();
    thumbObserver = null;
  }
  function workThumbnails(w) {
    const root = $("#drawerBody");
    const edit = $("#prepareWorkPhoto",root);
    if(edit) edit.onclick=()=>openWorkPhotoEditor(w);
    const buttons = $$("[data-thumb]", root);
    if (!buttons.length) return;
    // Не держим десятки полноразмерных декодированных фото в карточке.
    // В экономном режиме откладываем чтение до появления страницы на экране.
    const queue = [];
    let drawing = false;
    async function draw() {
      if (drawing) return;
      drawing = true;
      while (queue.length) {
        const button = queue.shift();
        if (thumbObserver !== observer || !button.isConnected) break;
        const page = w.page_list[+button.dataset.thumb];
        try {
          const { image } = await loadPicture(w, page, true);
          if (thumbObserver !== observer || !button.isConnected) break;
          const scale = Math.min(1, 200 / image.naturalWidth, 260 / image.naturalHeight);
          const canvas = document.createElement("canvas");
          canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
          canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
          const ctx = canvas.getContext("2d");
          ctx.imageSmoothingQuality = "high";
          ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
          image.src = canvas.toDataURL("image/png");
          button.replaceChildren(image);
        } catch (e) {
          button.innerHTML = `<small class="thumb-error">${ICON.file}Нет превью</small>`;
          button.title = `${page.name} · ${e}`;
        }
        const number = document.createElement("span");
        number.textContent = page.i + 1;
        button.appendChild(number);
      }
      drawing = false;
    }
    const observer = new IntersectionObserver(entries => {
      for (const entry of entries) if (entry.isIntersecting) {
        observer.unobserve(entry.target);
        queue.push(entry.target);
      }
      draw();
    }, { root, rootMargin: settings().perf?.thumbs === false ? "0px" : "480px 0px" });
    thumbObserver = observer;
    buttons.forEach((button, index) => {
      button.onclick = () => openPictures(w, index);
      button.setAttribute("aria-label", `Открыть изображение ${index + 1} · ${w.page_list[index].name}`);
      observer.observe(button);
    });
  }

  function openPictures(w, start = 0) {
    const pages = w.page_list;
    if (!pages?.length || $(".iv-veil.on")) return;
    const previous = document.activeElement;
    const modes = [["photo", "Только фото"], ["split", "Фото + текст рядом"], ["text", "Только текст"]];
    const veil = document.createElement("div");
    veil.className = "modal-veil dv-veil iv-veil";
    veil.innerHTML = `<div class="modal dv-modal iv-modal" role="dialog" aria-modal="true" aria-labelledby="ivTitle" tabindex="-1">
    <div class="dv-head">
      <div class="dv-title"><h2 id="ivTitle">${esc(w.name)}</h2><div class="small muted" id="ivPage" aria-live="polite"></div></div>
      <div class="seg" role="group" aria-label="Режим просмотра" title="Пробел — сменить режим">
        ${modes.map(([id,label]) => `<button data-iv-mode="${id}" aria-keyshortcuts="Space">${label}</button>`).join("")}
      </div>
      <button class="btn ghost sm" id="ivExternal" disabled>Открыть во внешней программе</button>
      <button class="btn ghost sm" id="ivClose" aria-label="Закрыть" title="Закрыть (Esc)">${ICON.x}</button>
    </div>
    <div class="iv-area" data-mode="photo">
      <div class="iv-photo">
        <div class="iv-tools">
          <div class="dv-zoom">
            <button class="btn ghost sm" id="ivPrev" title="Назад (←)" aria-label="Назад">←</button>
            <span class="small" id="ivCount"></span>
            <button class="btn ghost sm" id="ivNext" title="Вперёд (→)" aria-label="Вперёд">→</button>
          </div>
          <div class="dv-zoom">
            <button class="btn ghost sm" id="ivLess" aria-label="Уменьшить">−</button>
            <span class="small" id="ivScale">—</span>
            <button class="btn ghost sm" id="ivMore" aria-label="Увеличить">+</button>
          </div>
          <button class="btn ghost sm" id="ivActual">100%</button>
          <button class="btn ghost sm" id="ivFit" title="По размеру окна">Вписать</button>
          <button class="btn ghost sm" id="ivTurn" title="Повернуть на 90°" aria-label="Повернуть на 90°">↻ 90°</button>
        </div>
        <div class="iv-stage" tabindex="0" aria-label="Изображение. Колесо — масштаб, перетаскивание — перемещение">
          <div class="iv-frame"></div>
        </div>
      </div>
      <section class="iv-text" tabindex="0"><h3></h3><div class="iv-copy"></div></section>
    </div>
    <div class="iv-hint small muted">← → &nbsp; листать &nbsp; · &nbsp; Пробел &nbsp; сменить режим &nbsp; · &nbsp; Колесо &nbsp; масштаб &nbsp; · &nbsp; Esc &nbsp; закрыть</div>
  </div>`;
    document.body.appendChild(veil);
    const get = selector => $(selector, veil);
    const area = get(".iv-area"), stage = get(".iv-stage"), frame = get(".iv-frame"), text = get(".iv-text");
    const modal = get(".iv-modal");
    let index = start, mode = "photo", image, rotation = 0, scale = 1, fit = true, transcript = "";
    let serial = 0, drag = null;

    // Размер рамки соответствует повёрнутому снимку. При увеличении остаются
    // доступны все четыре угла, включая верхний левый.
    function layout(target = scale, point = null) {
      if (!image || !stage.clientWidth || !stage.clientHeight) return;
      const swapped = rotation % 180 !== 0;
      const width = swapped ? image.naturalHeight : image.naturalWidth;
      const height = swapped ? image.naturalWidth : image.naturalHeight;
      const k = Math.min((stage.clientWidth - 24) / width, (stage.clientHeight - 24) / height, 1);
      const x = point?.x ?? stage.clientWidth / 2, y = point?.y ?? stage.clientHeight / 2;
      const fx = (stage.scrollLeft + x - frame.offsetWidth / 2) / scale;
      const fy = (stage.scrollTop + y - frame.offsetHeight / 2) / scale;
      scale = fit ? k : Math.max(Math.min(k, 0.1), Math.min(8, target));
      frame.style.width = `${Math.ceil(width * scale) + 24}px`;
      frame.style.height = `${Math.ceil(height * scale) + 24}px`;
      image.style.width = `${image.naturalWidth * scale}px`;
      image.style.height = `${image.naturalHeight * scale}px`;
      image.style.transform = `translate(-50%, -50%) rotate(${rotation}deg)`;
      stage.scrollLeft = frame.offsetWidth / 2 + fx * scale - x;
      stage.scrollTop = frame.offsetHeight / 2 + fy * scale - y;
      stage.classList.toggle("iv-pan", stage.scrollWidth > stage.clientWidth || stage.scrollHeight > stage.clientHeight);
      get("#ivScale").textContent = Math.max(1, Math.round(scale * 100)) + "%";
      get("#ivFit").setAttribute("aria-pressed", String(fit));
    }
    function zoom(value, point) {
      if (!image) return;
      fit = false;
      layout(value, point);
    }
    function showText() {
      const current = mode === "split" && trimText(transcript);
      get(".iv-text h3").textContent = current ? `Текст изображения ${index + 1}` : "Текст работы";
      const content = current || trimText(w.text);
      get(".iv-copy").textContent = content || "Текст пока не распознан. После проверки моделью с поддержкой изображений он появится здесь.";
      text.scrollTop = 0;
    }
    function setMode(next) {
      mode = next;
      area.dataset.mode = mode;
      $$("[data-iv-mode]", veil).forEach(button => {
        button.classList.toggle("on", button.dataset.ivMode === mode);
        button.setAttribute("aria-pressed", String(button.dataset.ivMode === mode));
      });
      if (mode !== "photo") showText();
      if (mode !== "text") layout();
    }
    async function show(next) {
      const ticket = ++serial;
      index = next;
      const page = pages[index];
      image = null; rotation = 0; scale = 1; fit = true; transcript = "";
      get("#ivPage").textContent = page.name === w.name ? `Изображение ${index + 1} из ${pages.length}` : page.name;
      get("#ivCount").textContent = `${index + 1} / ${pages.length}`;
      get("#ivPrev").disabled = index === 0;
      get("#ivNext").disabled = index === pages.length - 1;
      get("#ivExternal").disabled = true;
      get("#ivExternal").onclick = null;
      get("#ivScale").textContent = "—";
      frame.style.cssText = "";
      frame.innerHTML = '<div class="spinner"></div>';
      if (mode === "split") showText();
      try {
        const data = await loadPicture(w, page);
        if (serial !== ticket) return;
        image = data.image;
        transcript = data.transcript;
        frame.replaceChildren(image);
        get("#ivExternal").disabled = false;
        get("#ivExternal").onclick = () => api("open_path", { path: data.path }).catch(e => toast(String(e), "err"));
        if (mode === "split") showText();
        layout();
      } catch (e) {
        if (serial !== ticket) return;
        frame.innerHTML = `<div class="iv-error">${ICON.file}<b>Изображение недоступно</b><span>${esc(String(e))}</span></div>`;
      }
    }
    const resize = new ResizeObserver(() => layout());
    resize.observe(stage);
    function close() {
      serial++;
      resize.disconnect();
      window.removeEventListener("keydown", key, true);
      veil.remove();
      if (previous?.isConnected) previous.focus({preventScroll: true});
    }
    function key(e) {
      if (e.key === "Tab") {
        const focus = $$("button:not(:disabled),[tabindex='0']", modal).filter(b => b.getClientRects().length);
        const n = focus.indexOf(document.activeElement);
        if (n < 0 || (e.shiftKey ? n === 0 : n === focus.length - 1)) {
          e.preventDefault();
          focus[e.shiftKey ? focus.length - 1 : 0]?.focus();
        }
        return;
      }
      // Не передавать сочетания клавиш в редактор документа под галереей.
      e.stopPropagation();
      if (e.altKey || e.ctrlKey || e.metaKey || e.isComposing) return;
      if (e.key === "Escape") close();
      else if (e.key === " ") {
        if (!e.repeat) setMode(modes[(modes.findIndex(([id]) => id === mode) + 1) % modes.length][0]);
      } else if (e.key === "ArrowLeft") { if (index > 0) show(index - 1); }
      else if (e.key === "ArrowRight") { if (index + 1 < pages.length) show(index + 1); }
      else return;
      e.preventDefault();
      e.stopImmediatePropagation();
    }
    window.addEventListener("keydown", key, true);
    get("#ivClose").onclick = close;
    veil.onmousedown = e => { if (e.target === veil) close(); };
    $$("[data-iv-mode]", veil).forEach(button => button.onclick = () => setMode(button.dataset.ivMode));
    get("#ivPrev").onclick = () => show(index - 1);
    get("#ivNext").onclick = () => show(index + 1);
    get("#ivLess").onclick = () => zoom(scale / 1.25);
    get("#ivMore").onclick = () => zoom(scale * 1.25);
    get("#ivActual").onclick = () => zoom(1);
    get("#ivFit").onclick = () => { fit = true; layout(); };
    get("#ivTurn").onclick = () => { rotation = (rotation + 90) % 360; layout(); };
    stage.addEventListener("wheel", e => {
      e.preventDefault();
      const rect = stage.getBoundingClientRect();
      zoom(scale * (e.deltaY < 0 ? 1.15 : 1 / 1.15), { x: e.clientX - rect.left, y: e.clientY - rect.top });
    }, {passive:false});
    stage.onpointerdown = e => {
      if (e.button !== 0 || !stage.classList.contains("iv-pan") || e.target === stage) return;
      drag = { x: e.clientX + stage.scrollLeft, y: e.clientY + stage.scrollTop };
      stage.setPointerCapture(e.pointerId);
    };
    stage.onpointermove = e => {
      if (!drag) return;
      stage.scrollLeft = drag.x - e.clientX;
      stage.scrollTop = drag.y - e.clientY;
    };
    stage.onlostpointercapture = () => { drag = null; };
    setMode(mode);
    show(start);
    veil.classList.add("on");
    modal.focus({preventScroll:true});
  }

  return { photoPath, stopThumbnails, workThumbnails, openPictures };
}
