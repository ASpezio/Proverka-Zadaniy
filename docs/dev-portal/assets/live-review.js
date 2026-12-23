/* Each frame and its native crop refer to the same original screenshot. */
(() => {
  'use strict';
  const review = document.querySelector('#live-review.live-review');
  if (!review) return;
  const find = id => review.querySelector('#lr-' + id);
  const el = selector => review.querySelector(selector);
  const buttons = Array.from(review.querySelectorAll('[data-lr-page]'));
  const motion = matchMedia('(prefers-reduced-motion: reduce)');
  const narrow = matchMedia('(max-width:740px)');
  const cases = [
  {
    "file": "check.png",
    "wh": [
      1480,
      1040
    ],
    "line": "M1047 693 C1135 695 1251 694 1311 692 M1353 695 C1350 681 1416 677 1416 699 C1416 714 1362 718 1353 702",
    "screen": "Экран «Проверка»",
    "title": "Найдите четвёртый вариант",
    "p": "В очереди у файла «Пряничков Тихон Вариант 4.txt» стоит пятёрка и метка «взгляд». Балл уже предложен, но работа требует внимания преподавателя.",
    "hint": "Фильтр «Нужен взгляд» оставит только такие работы.",
    "alt": "Очередь проверенных работ. В строке варианта 4 — пятёрка и метка «взгляд».",
    "next": "К условию"
  },
  {
    "file": "docview.png",
    "wh": [
      1480,
      1040
    ],
    "line": "M646 864Q690 866 719 863 M842 864Q856 866 870 863",
    "screen": "Файл «ПР1 Скидки и проценты.docx»",
    "title": "Сверьте исходную ставку",
    "p": "В таблице варианта 4 набор для черчения стоит 1 500 рублей. Скидка — 5%. Не берите цифры из соседнего варианта.",
    "hint": "Сумма скидки составит 75 ₽. Это наглядная проверка для следующего шага.",
    "alt": "Исходный документ с таблицей варианта 4: набор для черчения, 1 500 руб., 5%.",
    "next": "К разбору"
  },
  {
    "file": "report-dark.png",
    "wh": [
      1460,
      875
    ],
    "line": "M847 551Q947 555 1118 548",
    "screen": "Карточка разбора · вариант 4",
    "title": "Сверьте замечание с файлом",
    "p": "Модель сослалась на скидку 45%. В условии было 5%, а в карточке этот довод отмечен словами «Не подтверждено текстом». Такой довод нельзя принимать за доказанную ошибку.",
    "hint": "Предложение модели — «4». После проверки доводов в карточке указано «5». Окончательный выбор за преподавателем.",
    "alt": "Карточка рубрики. Довод о скидке 45% помечен как не подтверждённый текстом.",
    "next": "К ведомости"
  },
  {
    "file": "report.png",
    "wh": [
      1520,
      1200
    ],
    "line": "M825 850C808 840 820 818 836 820C853 817 858 844 837 851C828 855 820 852 816 844 M680 865Q733 867 785 863",
    "screen": "Экран «Итоговая ведомость»",
    "title": "Проверьте строку в ведомости",
    "p": "У варианта 4 указана оценка «5», но рядом остаётся «нужен ваш взгляд». Чтобы посмотреть основания или поставить свою оценку, откройте строку. Сама метка не означает запись в журнал.",
    "hint": "В этой ведомости восемь проверенных работ группы ИС-21.",
    "alt": "Ведомость: вариант 4, оценка пять, пометки «нужен ваш взгляд» и «Не подтверждено текстом».",
    "next": "Вернуться к очереди"
  }
];
  const targetNames = [
    'Открыть карточку варианта 4', 'Посмотреть расчёт по условию',
    'Открыть исходную карточку целиком', 'Посмотреть разбор этой строки'
  ];
  const surface = find('surface'), frame = find('frame');
  const dialog = find('viewer'), run = find('run');
  const marker = el('.lr-markup'), mode = find('mode'), hot = find('hot');
  if (!surface || !frame || !dialog || !run || !mode || !hot || !marker || buttons.length !== cases.length) return;
  let index = 0, closeup = narrow.matches;
  let playing = !motion.matches, visible = false, timer = null, returnFocus;
  const runtimeAnimations = [], pageMeter = makeStageMeter(), pageMs = 9000;
  const stopCamera = () => {
    while (runtimeAnimations.length) runtimeAnimations.pop().cancel();
  };

  function updateTimer() {
    clearTimeout(timer);
    timer = null;
    pageMeter.clear();
    run.setAttribute('aria-pressed', String(playing));
    run.setAttribute('aria-label', motion.matches ? 'Следующий шаг' : playing ? 'Приостановить показ шагов' : 'Включить показ шагов');
    run.textContent = motion.matches ? 'Следующий шаг' : playing ? 'Пауза' : 'Автопоказ';
    if (playing && visible && !motion.matches && !document.hidden && !dialog.open) {
      timer = setTimeout(() => show(index + 1, false), pageMs);
      pageMeter.wait(buttons[index], pageMs);
    }
  }

  function draw(animateCamera = false) {
    stopCamera();
    const before = animateCamera && visible && !motion.matches ? frame.getBoundingClientRect() : null;
    review.dataset.step = String(index);
    review.dataset.detail = String(closeup);
    hot.title = targetNames[index];
    hot.setAttribute('aria-label', targetNames[index]);
    mode.setAttribute('aria-pressed', String(closeup));
    mode.querySelector('span').textContent = closeup ? 'Обзор' : 'Крупнее';
    surface.classList.remove('lr-draw');
    if (!motion.matches && visible && !document.hidden) {
      void surface.offsetWidth;
      surface.classList.add('lr-draw');
    }
    if (before && typeof frame.animate === 'function') {
      const after = frame.getBoundingClientRect(), k = before.width / after.width;
      const dx = before.left - after.left, dy = before.top - after.top;
      if (Number.isFinite(k) && k > 0) {
        for (const node of [frame, marker]) {
          runtimeAnimations.push(node.animate([
            { transformOrigin: '0 0', transform: 'translate(' + dx + 'px, ' + dy + 'px) scale(' + k + ')' },
            { transformOrigin: '0 0', transform: 'none' }
          ], { duration: 620, easing: 'cubic-bezier(.16,.76,.22,1)' }));
        }
      }
    }
  }

  function show(n, manual = true) {
    if (manual) playing = false;
    index = (n + cases.length) % cases.length;
    const c = cases[index], src = 'assets/media/' + c.file;
    closeup = narrow.matches;
    buttons.forEach((b, i) => b.setAttribute('aria-pressed', String(i === index)));
    for (const image of [frame, find('crop')]) {
      image.src = src;
      image.alt = c.alt;
    }
    find('line').setAttribute('d', c.line);
    marker.setAttribute('viewBox', '0 0 ' + c.wh.join(' '));
    find('current').textContent = '0' + (index + 1);
    find('notetitle').textContent = c.title;
    find('prose').textContent = c.p;
    find('hint').textContent = c.hint;
    find('screentitle').textContent = c.screen;
    find('forward').firstChild.textContent = c.next + ' ';
    find('viewername').textContent = c.screen;
    draw();
    updateTimer();
  }

  function setOriginalSize(on) {
    dialog.classList.toggle('lr-original-size', on);
    find('real').setAttribute('aria-pressed', String(on));
    find('real').textContent = on ? 'По размеру окна' : 'Масштаб 1:1';
  }
  function openOriginal(trigger) {
    playing = false;
    updateTimer();
    const c = cases[index], url = 'assets/media/' + c.file;
    if (typeof dialog.showModal !== 'function') {
      window.location.assign(url);
      return;
    }
    find('full').src = url;
    find('full').alt = c.alt;
    setOriginalSize(false);
    returnFocus = trigger;
    dialog.showModal();
  }
  hot.addEventListener('click', () => {
    playing = false;
    updateTimer();
    if (index === 0 || index === 3) {
      show(2);
      buttons[2].focus({ preventScroll: true });
    } else if (index === 1) {
      find('math').scrollIntoView();
      find('seecondition').focus({ preventScroll: true });
    } else {
      openOriginal(hot);
    }
  });
  buttons.forEach((b, i) => b.addEventListener('click', () => show(i)));
  find('forward').addEventListener('click', () => show(index + 1));
  find('previous').addEventListener('click', () => show(index - 1));
  mode.addEventListener('click', () => {
    playing = false; closeup = !closeup; draw(true); updateTimer();
  });
  run.addEventListener('click', () => { if (motion.matches) { show(index + 1); return; } playing = !playing; updateTimer(); });
  find('real').addEventListener('click', () => setOriginalSize(!dialog.classList.contains('lr-original-size')));
  find('original').addEventListener('click', e => openOriginal(e.currentTarget));
  find('close').addEventListener('click', () => dialog.close());
  dialog.addEventListener('close', () => { returnFocus?.focus({ preventScroll: true }); updateTimer(); });
  find('seecondition').addEventListener('click', () => {
    show(1); review.scrollIntoView(); buttons[1].focus({ preventScroll: true });
  });
  document.addEventListener('visibilitychange', () => { if (document.hidden) stopCamera(); updateTimer(); });
  narrow.addEventListener('change', () => { closeup = narrow.matches; draw(); });
  motion.addEventListener('change', () => {
    if (motion.matches) { playing = false; stopCamera(); surface.classList.remove('lr-draw'); }
    updateTimer();
  });
  review.addEventListener('focusin', e => {
    if (e.target !== run && e.target.matches(':focus-visible') && playing) { playing = false; updateTimer(); }
  });
  if ('IntersectionObserver' in window) {
    new IntersectionObserver(entries => {
      const next = entries[0].isIntersecting;
      const entering = next && !visible;
      visible = next;
      if (!visible) stopCamera();
      else if (entering) draw();
      updateTimer();
    }, { threshold: .2 }).observe(surface);
  } else {
    playing = false;
  }
  review.dataset.enhanced = 'true';
  show(0, false);
})();
