/* Each chapter, full-size PNG, clip and frame transcript also works without JS. */
(() => {
  const section = document.querySelector('#media.tour');
  if (!section) return;
  const list = section.querySelector('.tour-tabs');
  const tabs = Array.from(list.querySelectorAll('a[href^="#"]'));
  const panels = tabs.map(t => document.getElementById(t.hash.substring(1)));
  if (!tabs.length || panels.some(p => !p)) return;

  function select(index, focus) {
    tabs.forEach((tab,i) => {
      const current = i === index;
      tab.setAttribute('aria-selected', String(current));
      tab.tabIndex = current ? 0 : -1;
      if (!current) panels[i].querySelectorAll('video').forEach(v => v.pause());
      panels[i].hidden = !current;
    });
    if (focus) tabs[index].focus();
  }
  list.setAttribute('role','tablist');
  tabs.forEach((t,i) => {
    t.setAttribute('role','tab'); t.setAttribute('aria-controls', panels[i].id);
    panels[i].setAttribute('role','tabpanel'); panels[i].tabIndex = 0;
    t.addEventListener('click', e => {
      if(e.button || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
      e.preventDefault(); select(i, false);
    });
    t.addEventListener('keydown', e => {
      const next = {Home:0,End:tabs.length-1,ArrowLeft:(i+tabs.length-1)%tabs.length,ArrowRight:(i+1)%tabs.length,' ':i}[e.key];
      if(next !== undefined){e.preventDefault();select(next,true);}
    });
  });
  const fromHash = () => panels.findIndex((p,i) => location.hash === '#'+p.id || location.hash === '#'+tabs[i].id);
  select(Math.max(0,fromHash()),false);
  addEventListener('hashchange',()=>{const i=fromHash();if(i>=0)select(i,false);});

  // Cue times are read from the transcript: static frame sequences and real recordings share this player.
  section.querySelectorAll('.tour-film').forEach(figure => {
    const video = figure.querySelector('video');
    const cues = Array.from(figure.querySelectorAll('.tour-cues li'));
    const offsets = cues.map(li => { const [m, s] = li.querySelector('.tour-time').textContent.trim().split(':').map(Number); return m * 60 + s; });
    const hint = document.createElement('p');
    hint.className='tour-seek-hint';hint.hidden=true;hint.setAttribute('role','status');
    figure.append(hint);
    let pending = null;
    function light() {
      const current = Math.max(0, offsets.filter(t => t <= video.currentTime).length - 1);
      cues.forEach((li,i) => {
        if (i===current) li.setAttribute('aria-current','step');
        else li.removeAttribute('aria-current');
      });
    }
    function seek() {
      if (pending === null || !video.readyState) return;
      if (pending < .06 || (video.seekable.length && video.seekable.end(video.seekable.length-1) >= pending)) {
        video.currentTime=pending;pending=null;hint.hidden=true;
      } else if (video.readyState >= 2) {
        const second=Math.floor(pending);
        hint.textContent='Этот сервер не поддерживает перемотку. Нажмите «Воспроизвести»: выбранный кадр появится на отметке '+String(Math.floor(second/60)).padStart(2,'0')+':'+String(second%60).padStart(2,'0')+'.';
        hint.hidden=false;pending=null;
      }
    }
    cues.forEach((li,i) => {
      const time = li.querySelector('.tour-time');
      const b = document.createElement('button');
      b.type='button'; b.className='tour-time tour-seek'; b.textContent=time.textContent;
      b.setAttribute('aria-label','Показать кадр '+(i+1)+' на отметке '+time.textContent);
      b.addEventListener('click',()=>{video.pause();pending=offsets[i]+.04;if(video.readyState)seek();else video.load();});
      time.replaceWith(b);
    });
    video.addEventListener('loadedmetadata',seek);video.addEventListener('canplay',seek);video.addEventListener('progress',seek);
    video.addEventListener('seeked',light);video.addEventListener('timeupdate',light);
    light();
  });

  const dialog = section.querySelector('.tour-dialog');
  if (!dialog || typeof dialog.showModal !== 'function') return;
  const canvas = dialog.querySelector('.tour-canvas');
  const fit = dialog.querySelector('.tour-fit');
  const native = dialog.querySelector('.tour-native');
  const original = dialog.querySelector('.tour-original');
  let active;
  function scale(actual) {
    canvas.classList.toggle('tour-actual',actual);
    native.setAttribute('aria-pressed',String(actual));
    fit.setAttribute('aria-pressed',String(!actual));
    canvas.setAttribute('aria-label',actual ? 'Масштаб один к одному. Для перемещения используйте стрелки или прокрутку.' : 'Изображение целиком.');
    if (actual && active) {
      const x=Number(active.dataset.focusX)/100, y=Number(active.dataset.focusY)/100;
      canvas.scrollLeft=Math.round(canvas.scrollWidth*x-canvas.clientWidth/2);
      canvas.scrollTop=Math.round(canvas.scrollHeight*y-canvas.clientHeight/2);
    } else {canvas.scrollLeft=0;canvas.scrollTop=0;}
  }
  for(const a of section.querySelectorAll('.tour-zoom')){
    a.setAttribute('aria-haspopup','dialog');
    a.addEventListener('click',e=>{
      if(e.button || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
      e.preventDefault(); active=a;
      const shot = a.querySelector('img'), img=new Image();
      img.src=shot.currentSrc || shot.src;img.alt=shot.alt;
      // Use the source's native dimensions even before a lazy-loaded decode.
      img.width=Number(shot.getAttribute('width')); img.height=Number(shot.getAttribute('height'));
      dialog.querySelector('#tour-dialog-title').textContent=a.dataset.shotName;
      dialog.querySelector('#tour-dialog-caption').textContent='1:1 показывает исходные пиксели. Двигайтесь по снимку пальцем, полосами прокрутки или стрелками.';
      canvas.replaceChildren(img); original.href=a.href;
      dialog.showModal();scale(true);canvas.focus({preventScroll:true});
    });
  }
  native.addEventListener('click',()=>scale(true));fit.addEventListener('click',()=>scale(false));
  dialog.addEventListener('close',()=>{canvas.replaceChildren();original.removeAttribute('href');active?.focus({preventScroll:true});active=null;});
  dialog.addEventListener('click',e=>{if(e.target!==dialog)return;const r=dialog.getBoundingClientRect();if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)dialog.close();});
})();
