/* Журнал группы: три опубликованных состояния одного окна. Никаких запросов к API или изменения журнала. */
(() => {
  'use strict';
  const root = document.querySelector('.living-hero');
  if (!root) return;
  const $ = (selector) => root.querySelector(selector);
  const states = [
    { file:'journal-practice-poster.webp', title:'Сдано: четыре работы', copy:'В списке четыре студента. У каждого указана оценка: 5, 3, 4 и 4. Зелёная полоса говорит о сдаче работы, а не только о пятёрках.', alt:'В группе ИС-21 за ПР4 сдали четыре работы; рядом с фамилиями видны оценки 5, 3, 4 и 4.' },
    { file:'journal-practice-missing.webp', title:'Не сдано ≠ двойка', copy:'У этих двоих в карточке ПР4 нет оценки. По одной серой метке нельзя решать, что у студента долг.', alt:'В исходном списке «Не сдано» два студента без оценки: Лесовиков Мирон и Сосновский Тимур.' },
    { file:'journal-practice-review.webp', title:'Оценка есть. Нужен взгляд.', copy:'У обоих студентов в списке стоит «2» и пояснение «оценка ниже 3». Это не тот же случай, что пустая ячейка.', alt:'В исходном списке «Требуют внимания» две оценки ниже трёх: Ручейкова Мила и Горошкин Глеб.' }
  ];
  const segment = Array.from(root.querySelectorAll('[data-lh-state]'));
  const hits = Array.from(root.querySelectorAll('[data-lh-hit]'));
  const image = $('.lh-shot'), original = $('.lh-original'), dialog = $('.lh-dialog');
  function select(index) {
    if (!Number.isInteger(index) || index < 0 || index >= states.length) return;
    if (root.dataset.case === String(index)) return;
    const state = states[index], src = 'assets/media/' + state.file;
    root.dataset.case = String(index);
    segment.forEach((b, i) => b.setAttribute('aria-pressed', String(i === index)));
    hits.forEach((b, i) => b.setAttribute('aria-pressed', String(i === index)));
    image.src = src; image.alt = state.alt;
    original.href = src;
    $('#lh-note-title').textContent = state.title;
    $('.lh-note-copy').textContent = state.copy;
    if (!window.matchMedia('(prefers-reduced-motion: reduce)').matches && image.animate) {
      image.animate([{opacity:.55},{opacity:1}], {duration:230, easing:'ease-out'});
    }
  }
  segment.forEach((button, index) => {
    button.addEventListener('click', () => select(index));
    button.addEventListener('keydown', (event) => {
      if (!['ArrowLeft','ArrowRight','Home','End'].includes(event.key)) return;
      event.preventDefault();
      const next = event.key === 'Home' ? 0 : event.key === 'End' ? 2 : (index + (event.key === 'ArrowRight' ? 1 : -1) + 3) % 3;
      segment[next].focus(); select(next);
    });
  });
  hits.forEach((button,index) => button.addEventListener('click', () => select(index)));
  root.classList.add('lh-interactive');
  original.addEventListener('click', (event) => {
    if (event.ctrlKey || event.shiftKey || event.altKey || event.metaKey || event.button !== 0 || typeof dialog.showModal !== 'function') return;
    event.preventDefault();
    const photo = $('.lh-dialog-photo');
    photo.src = original.href; photo.alt = image.alt;
    dialog.showModal(); $('.lh-close').focus();
  });
  $('.lh-close').addEventListener('click', () => dialog.close());
  dialog.addEventListener('click', event => { if (event.target === dialog) dialog.close(); });
  dialog.addEventListener('close', () => original.focus({preventScroll:true}));
})();
