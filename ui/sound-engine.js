"use strict";
// Один звуковой движок главного окна и отдельных WebView.
// ---------------------------------------------------------------- звуки (синтез WebAudio, без файлов)
const SND = {
  ctx: null,
  last: {},
  enabled() { return settings().sound !== false; },
  volume() { const v = settings().sound_volume; return typeof v === "number" && Number.isFinite(v) ? Math.min(1,Math.max(0,v)) : 0.5; },
  ac() {
    if (!this.ctx) {
      const AC = window.AudioContext || window.webkitAudioContext;
      if (!AC) return null;
      this.ctx = new AC();
    }
    if (this.ctx.state === "suspended") this.ctx.resume().catch(()=>{});
    return this.ctx;
  },
  jit: 1,
  tone(freq, dur, { type = "sine", gain = 0.2, delay = 0, slide = null, attack = 0.006 } = {}) {
    const ac = this.ac(); if (!ac) return;
    const t = ac.currentTime + delay;
    const o = ac.createOscillator(), g = ac.createGain();
    // лёгкий разброс высоты — одинаковые звуки не звучат механически
    freq *= this.jit; if (slide) slide *= this.jit;
    o.type = type; o.frequency.setValueAtTime(freq, t);
    if (slide) o.frequency.exponentialRampToValueAtTime(slide, t + dur);
    const peak = gain * this.volume();
    g.gain.setValueAtTime(0.0001, t);
    g.gain.exponentialRampToValueAtTime(Math.max(peak, 0.0002), t + attack);
    g.gain.exponentialRampToValueAtTime(0.0001, t + dur);
    o.connect(g).connect(ac.destination);
    o.start(t); o.stop(t + dur + 0.02);
  },
  noise(dur, { gain = 0.15, delay = 0, freq = 2500, q = 0.8, type = "bandpass" } = {}) {
    const ac = this.ac(); if (!ac) return;
    const t = ac.currentTime + delay;
    const len = Math.max(1, Math.floor(ac.sampleRate * dur));
    const buf = ac.createBuffer(1, len, ac.sampleRate);
    const d = buf.getChannelData(0);
    for (let i = 0; i < len; i++) d[i] = (Math.random() * 2 - 1) * (1 - i / len);
    const src = ac.createBufferSource(); src.buffer = buf;
    const f = ac.createBiquadFilter(); f.type = type; f.frequency.value = freq; f.Q.value = q;
    const g = ac.createGain(); g.gain.value = gain * this.volume();
    src.connect(f).connect(g).connect(ac.destination);
    src.start(t);
  },
  /** Работа проверена: мягкий «колокольчик» (как у маримбы); высота зависит от оценки. */
  bell(freq, delay = 0, gain = 0.09) {
    this.tone(freq, 0.55, { gain, delay, attack: 0.003 });
    this.tone(freq * 2.76, 0.18, { gain: gain * 0.35, delay, attack: 0.002 }); // обертон «деревянного» удара
    this.tone(freq * 0.5, 0.35, { type: "triangle", gain: gain * 0.4, delay, attack: 0.004 });
  },
  /** Хрустальный звон: основной тон и негармонические обертоны с долгим затуханием. */
  glass(freq, delay = 0, gain = 0.05) {
    this.tone(freq, 0.9, { gain, delay, attack: 0.002 });
    this.tone(freq * 2.01, 0.6, { gain: gain * 0.4, delay, attack: 0.002 });
    this.tone(freq * 3.2, 0.35, { gain: gain * 0.2, delay, attack: 0.002 });
  },
  /** Щипок: калимба и пианино — тон с быстрыми обертонами и долгим хвостом. */
  pluck(freq, delay = 0, gain = 0.06, len = 0.8) {
    this.tone(freq, len, { gain, delay, attack: 0.002 });
    this.tone(freq * 2, len * 0.45, { gain: gain * 0.3, delay, attack: 0.002 });
    this.tone(freq * 3, len * 0.2, { gain: gain * 0.12, delay, attack: 0.002 });
  },
  /** Капля воды: короткий тон, быстро уходящий вверх. */
  drop(freq, delay = 0, gain = 0.06) {
    this.tone(freq, 0.12, { gain, delay, attack: 0.002, slide: freq * 2.2 });
    this.tone(freq * 1.5, 0.08, { gain: gain * 0.3, delay: delay + 0.02, attack: 0.002, slide: freq * 3 });
  },
  /** Мягкий «космический» аккорд: расстроенные пилы через фильтр. */
  pad(freqs, delay = 0, gain = 0.02, dur = 0.9) {
    for (const f of freqs) { this.tone(f, dur, { type: "sawtooth", gain, delay, attack: 0.08 }); this.tone(f * 1.006, dur, { type: "sawtooth", gain: gain * 0.8, delay, attack: 0.08 }); }
  },
  /** Случайный выбор — одинаковые события звучат по-разному. */
  pick(list) { return list[Math.floor(Math.random() * list.length)]; },
  /** Набор звуков: «Тетрадь» (по умолчанию), «Мягкий», «8 бит», «Печатная машинка», «Стекло» и др. */
  packs: {
    kalimba: {
      click: (S) => S.pluck(1568, 0, 0.015, 0.2),
      toggle: (S) => S.pluck(S.pick([1047, 1175, 1319]), 0, 0.04, 0.5),
      pop: (S) => { S.pluck(784, 0, 0.04); S.pluck(1175, 0.08, 0.035); },
      add: (S) => S.pick([[523, 659, 784], [587, 740, 880], [659, 784, 988]]).forEach((f, i) => S.pluck(f, i * 0.08, 0.045)),
      error: (S) => { S.pluck(330, 0, 0.06); S.pluck(311, 0.14, 0.05); },
      delete: (S) => { S.pluck(784, 0, 0.04); S.pluck(523, 0.1, 0.04); },
      start: (S) => [392, 523, 659, 784].forEach((f, i) => S.pluck(f, i * 0.08, 0.04)),
      grade: (S) => S.pluck(S.pick([1760, 1976, 2093]), 0, 0.02, 0.25),
      stamp: (S) => S.pluck(196, 0, 0.1, 1.2),
      success: (S) => [523, 659, 784, 1047, 1319, 1568].forEach((f, i) => S.pluck(f, i * 0.09, 0.04)),
      drawer: (S) => S.pluck(1319, 0, 0.015, 0.3),
      notify: (S) => { S.pluck(1047, 0, 0.05); S.pluck(1568, 0.12, 0.045); },
      checked: (S, g) => (g && g < 3 ? [523, 415] : g >= 4.5 ? S.pick([[784, 1175], [880, 1319], [988, 1480]]) : S.pick([[659, 988], [698, 1047]])).forEach((f, i) => S.pluck(f, i * 0.1, 0.05)),
    },
    piano: {
      click: (S) => S.pluck(2093, 0, 0.01, 0.15),
      toggle: (S) => S.pluck(S.pick([880, 988]), 0, 0.035, 0.6),
      pop: (S) => { S.pluck(659, 0, 0.04, 0.7); S.pluck(988, 0.07, 0.035, 0.7); },
      add: (S) => [523, 659, 784].forEach((f) => S.pluck(f, 0, 0.03, 0.9)),
      error: (S) => { S.pluck(233, 0, 0.05, 0.9); S.pluck(220, 0, 0.05, 0.9); },
      delete: (S) => [784, 659, 523].forEach((f, i) => S.pluck(f, i * 0.07, 0.03, 0.6)),
      start: (S) => [262, 392, 523, 659].forEach((f, i) => S.pluck(f, i * 0.06, 0.035, 1.1)),
      grade: (S) => S.pluck(1568, 0, 0.015, 0.3),
      stamp: (S) => [131, 196, 262].forEach((f) => S.pluck(f, 0, 0.06, 1.4)),
      success: (S) => { [523, 659, 784].forEach((f) => S.pluck(f, 0, 0.03, 1.2)); [659, 784, 1047].forEach((f) => S.pluck(f, 0.35, 0.03, 1.5)); },
      drawer: (S) => S.pluck(1319, 0, 0.012, 0.4),
      notify: (S) => { S.pluck(1319, 0, 0.04, 0.8); S.pluck(1047, 0.15, 0.04, 0.9); },
      checked: (S, g) => (g && g < 3 ? [[440, 523, 659]] : g >= 4.5 ? [[523, 659, 784, 1047]] : [[523, 659, 784]])[0].forEach((f, i) => S.pluck(f, i * 0.035, 0.03, 0.9)),
    },
    drops: {
      click: (S) => S.drop(S.pick([1400, 1600, 1800]), 0, 0.02),
      toggle: (S) => S.drop(S.pick([900, 1000, 1100]), 0, 0.05),
      pop: (S) => { S.drop(700, 0, 0.05); S.drop(1050, 0.09, 0.04); },
      add: (S) => [0, 0.07, 0.15].forEach((d) => S.drop(600 + Math.random() * 700, d, 0.045)),
      error: (S) => { S.drop(300, 0, 0.07); S.drop(240, 0.15, 0.07); },
      delete: (S) => S.drop(500, 0, 0.06),
      start: (S) => [500, 700, 950, 1250].forEach((f, i) => S.drop(f, i * 0.08, 0.045)),
      grade: (S) => S.drop(1900, 0, 0.025),
      stamp: (S) => { S.drop(180, 0, 0.12); S.noise(0.3, { gain: 0.03, freq: 600, q: 0.4, type: "lowpass" }); },
      success: (S) => Array.from({ length: 7 }, (_, i) => S.drop(500 + Math.random() * 1400, i * 0.07, 0.04)),
      drawer: (S) => S.noise(0.25, { gain: 0.025, freq: 700, q: 0.3, type: "lowpass" }),
      notify: (S) => { S.drop(1200, 0, 0.05); S.drop(1600, 0.12, 0.045); },
      checked: (S, g) => (g && g < 3 ? [500, 350] : g >= 4.5 ? [1100, 1600, 2000] : [900, 1300]).forEach((f, i) => S.drop(f, i * 0.09, 0.05)),
    },
    space: {
      click: (S) => S.tone(2400, 0.03, { gain: 0.012, slide: 3200 }),
      toggle: (S) => S.tone(S.pick([520, 660, 780]), 0.18, { type: "triangle", gain: 0.04, slide: 1040 }),
      pop: (S) => S.tone(440, 0.25, { gain: 0.05, slide: 1320 }),
      add: (S) => { S.pad([262, 392], 0, 0.012, 0.6); S.tone(1568, 0.4, { gain: 0.03, delay: 0.1, slide: 2093 }); },
      error: (S) => S.pad([110, 116.5], 0, 0.025, 0.6),
      delete: (S) => S.tone(880, 0.4, { type: "triangle", gain: 0.05, slide: 110 }),
      start: (S) => { S.pad([196, 294, 392], 0, 0.014, 1.2); S.tone(784, 0.6, { gain: 0.03, delay: 0.3, slide: 1568 }); },
      grade: (S) => S.tone(3136, 0.08, { gain: 0.015, slide: 1568 }),
      stamp: (S) => { S.tone(70, 0.6, { gain: 0.25, slide: 35 }); S.pad([131, 196], 0.05, 0.015, 0.8); },
      success: (S) => { S.pad([262, 330, 392, 523], 0, 0.012, 1.6); [1047, 1319, 1568, 2093].forEach((f, i) => S.tone(f, 0.4, { gain: 0.025, delay: 0.2 + i * 0.12 })); },
      drawer: (S) => S.tone(300, 0.25, { type: "triangle", gain: 0.025, slide: 600 }),
      notify: (S) => { S.tone(1047, 0.3, { gain: 0.04, slide: 1568 }); S.tone(1568, 0.3, { gain: 0.03, delay: 0.15, slide: 2093 }); },
      checked: (S, g) => (g && g < 3 ? S.tone(392, 0.4, { type: "triangle", gain: 0.05, slide: 196 }) : S.tone(g >= 4.5 ? 784 : 587, 0.35, { gain: 0.05, slide: g >= 4.5 ? 1568 : 1175 })),
    },
    soft: {
      click: (S) => S.tone(1200, 0.03, { gain: 0.02 }),
      toggle: (S) => S.bell(880, 0, 0.04),
      pop: (S) => { S.bell(587, 0, 0.05); S.bell(880, 0.08, 0.04); },
      add: (S) => { S.bell(523, 0, 0.05); S.bell(659, 0.09, 0.05); S.bell(784, 0.18, 0.05); },
      error: (S) => { S.bell(330, 0, 0.06); S.bell(277, 0.16, 0.06); },
      delete: (S) => { S.bell(659, 0, 0.05); S.bell(440, 0.12, 0.05); },
      start: (S) => [392, 523, 659].forEach((f, i) => S.bell(f, i * 0.1, 0.05)),
      grade: (S) => S.noise(0.08, { gain: 0.04, freq: 4200, q: 1.5 }),
      stamp: (S) => S.bell(196, 0, 0.12),
      success: (S) => [523, 659, 784, 1047, 1319].forEach((f, i) => S.bell(f, i * 0.11, 0.05)),
      drawer: (S) => S.noise(0.2, { gain: 0.03, freq: 1800, q: 0.4 }),
      notify: (S) => { S.bell(784, 0, 0.05); S.bell(1047, 0.14, 0.05); },
    },
    retro: {
      click: (S) => S.tone(1600, 0.02, { type: "square", gain: 0.02 }),
      toggle: (S) => { S.tone(660, 0.05, { type: "square", gain: 0.035 }); S.tone(990, 0.05, { type: "square", gain: 0.035, delay: 0.05 }); },
      pop: (S) => S.tone(880, 0.07, { type: "square", gain: 0.04, slide: 1320 }),
      add: (S) => [523, 659, 784, 1047].forEach((f, i) => S.tone(f, 0.06, { type: "square", gain: 0.035, delay: i * 0.05 })),
      error: (S) => { S.tone(196, 0.12, { type: "square", gain: 0.05 }); S.tone(147, 0.25, { type: "square", gain: 0.05, delay: 0.12 }); },
      delete: (S) => S.tone(880, 0.25, { type: "square", gain: 0.04, slide: 110 }),
      start: (S) => [262, 330, 392, 523, 659, 784].forEach((f, i) => S.tone(f, 0.05, { type: "square", gain: 0.03, delay: i * 0.04 })),
      grade: (S) => S.tone(1760, 0.04, { type: "square", gain: 0.03 }),
      stamp: (S) => S.tone(110, 0.2, { type: "square", gain: 0.08, slide: 55 }),
      success: (S) => [523, 659, 784, 1047, 784, 1047, 1319].forEach((f, i) => S.tone(f, 0.08, { type: "square", gain: 0.035, delay: i * 0.075 })),
      drawer: (S) => S.tone(440, 0.08, { type: "square", gain: 0.025, slide: 880 }),
      notify: (S) => { S.tone(1047, 0.07, { type: "square", gain: 0.035 }); S.tone(1568, 0.1, { type: "square", gain: 0.035, delay: 0.08 }); },
      checked: (S, g) => { const up = !(g && g < 3); [0, 1, 2].forEach((i) => S.tone((up ? [659, 784, 988] : [392, 330, 262])[i] * (g >= 4.5 ? 1.25 : 1), 0.06, { type: "square", gain: 0.035, delay: i * 0.06 })); },
    },
    typewriter: {
      click: (S) => S.noise(0.02, { gain: 0.08, freq: 3800, q: 3 }),
      toggle: (S) => { S.noise(0.03, { gain: 0.12, freq: 2600, q: 2 }); S.noise(0.02, { gain: 0.06, freq: 4200, q: 3, delay: 0.05 }); },
      pop: (S) => S.noise(0.04, { gain: 0.12, freq: 3000, q: 2 }),
      add: (S) => [0, 0.07, 0.13, 0.2].forEach((d) => S.noise(0.03, { gain: 0.11, freq: 2800 + Math.random() * 900, q: 2.5, delay: d })),
      error: (S) => { S.noise(0.06, { gain: 0.16, freq: 900, q: 1 }); S.noise(0.06, { gain: 0.16, freq: 700, q: 1, delay: 0.1 }); },
      delete: (S) => S.noise(0.25, { gain: 0.08, freq: 1500, q: 0.6 }),
      start: (S) => { S.noise(0.3, { gain: 0.06, freq: 1200, q: 0.5 }); S.tone(2093, 0.5, { gain: 0.04, delay: 0.3 }); },
      grade: (S) => [0, 0.06, 0.11].forEach((d) => S.noise(0.025, { gain: 0.1, freq: 3400, q: 3, delay: d })),
      stamp: (S) => { S.noise(0.08, { gain: 0.3, freq: 500, q: 0.7, type: "lowpass" }); S.tone(80, 0.12, { gain: 0.2 }); },
      success: (S) => { [0, 0.06, 0.12, 0.18].forEach((d) => S.noise(0.025, { gain: 0.1, freq: 3200, q: 3, delay: d })); S.tone(2093, 0.7, { gain: 0.05, delay: 0.3 }); S.tone(4186, 0.4, { gain: 0.015, delay: 0.3 }); },
      drawer: (S) => S.noise(0.25, { gain: 0.05, freq: 900, q: 0.5 }),
      notify: (S) => S.tone(2093, 0.6, { gain: 0.04 }),
      checked: (S, g) => { S.noise(0.03, { gain: 0.12, freq: 3000, q: 2.5 }); if (g >= 4.5) S.tone(2093, 0.5, { gain: 0.035, delay: 0.06 }); },
    },
    crystal: {
      click: (S) => S.glass(2637, 0, 0.012),
      toggle: (S) => S.glass(1760, 0, 0.03),
      pop: (S) => { S.glass(1319, 0, 0.035); S.glass(1976, 0.07, 0.03); },
      add: (S) => [1047, 1319, 1568].forEach((f, i) => S.glass(f, i * 0.08, 0.03)),
      error: (S) => { S.glass(466, 0, 0.05); S.glass(440, 0.05, 0.04); },
      delete: (S) => S.glass(784, 0, 0.04),
      start: (S) => [784, 1047, 1319, 1568].forEach((f, i) => S.glass(f, i * 0.07, 0.03)),
      grade: (S) => S.glass(2349, 0, 0.02),
      stamp: (S) => S.glass(262, 0, 0.08),
      success: (S) => [1047, 1319, 1568, 2093, 2637].forEach((f, i) => S.glass(f, i * 0.1, 0.03)),
      drawer: (S) => S.glass(1568, 0, 0.015),
      notify: (S) => { S.glass(1319, 0, 0.04); S.glass(1760, 0.12, 0.04); },
      checked: (S, g) => (g && g < 3 ? [784, 622] : g >= 4.5 ? [1568, 2093] : [1175, 1568]).forEach((f, i) => S.glass(f, i * 0.1, 0.035)),
    },
  },
  /** Какие события звучат (настройка «Звук» → «Когда звучать»). */
  groups: { click: "ui", toggle: "ui", page: "ui", drawer: "ui", pop: "ui", add: "files", delete: "files", grade: "check", checked: "check", batch: "finish", warning: "warning", start: "check", stamp: "finish", success: "finish", error: "errors", notify: "notify", uv: "ui" },
  play(name, arg) {
    if (!this.enabled() || this.volume() <= 0 || settings().sound_scheme === "silent") return;
    const ev = settings().sound_events || {};
    if (ev[this.groups[name]] === false) return;
    const now = performance.now();
    const gap = { warning: 500, error: 500, click: 40, grade: 140, pop: 120, toggle: 60, page: 80, checked: 250, drawer: 150 }[name] || 0;
    if (gap && now - (this.last[name] ?? -Infinity) < gap) return;
    this.last[name] = now;
    /* @edition checking */
    if (["checked", "batch", "warning", "error"].includes(name)) {
      SoundStudio.play(name).catch(() => { /* не прерывать проверку из-за звука */ });
      return;
    }
    /* @end */
    this.jit = 1 + (Math.random() - 0.5) * 0.035;
    try {
      const pack = this.packs[settings().sound_pack || ""];
      if (pack && pack[name]) { pack[name](this, arg); this.jit = 1; return; }
      switch (name) {
        case "drawer": this.noise(0.16, { gain: 0.035, freq: 2200, q: 0.5 }); break;
        case "notify": this.bell(988, 0, 0.06); this.bell(1319, 0.12, 0.05); break;
        case "click": this.tone(1800, 0.025, { type: "triangle", gain: 0.035 }); break;
        case "toggle": this.tone(900, 0.04, { type: "triangle", gain: 0.06 }); this.tone(1350, 0.05, { type: "triangle", gain: 0.05, delay: 0.035 }); break;
        case "page": this.noise(0.12, { gain: 0.05, freq: 3200, q: 0.6 }); break; // шелест страницы
        case "pop": this.tone(660, 0.09, { gain: 0.08 }); this.tone(990, 0.12, { gain: 0.06, delay: 0.06 }); break;
        case "add": this.noise(0.18, { gain: 0.07, freq: 2600 }); this.tone(523, 0.1, { gain: 0.07, delay: 0.05 }); this.tone(784, 0.14, { gain: 0.06, delay: 0.12 }); break;
        case "error": this.tone(220, 0.14, { type: "square", gain: 0.05 }); this.tone(165, 0.2, { type: "square", gain: 0.05, delay: 0.13 }); break;
        case "delete": this.tone(600, 0.16, { type: "triangle", gain: 0.07, slide: 240 }); break;
        case "start": this.tone(330, 0.18, { type: "triangle", gain: 0.07, slide: 660 }); this.tone(880, 0.16, { gain: 0.05, delay: 0.16 }); break;
        case "grade": this.noise(0.09, { gain: 0.09, freq: 5200, q: 2.5 }); this.noise(0.07, { gain: 0.07, freq: 4400, q: 2.5, delay: 0.1 }); break; // росчерк ручки
        case "checked": {
          // две ноты вверх; чем выше оценка, тем выше и светлее; «2» — две ноты вниз
          const g = +arg || 0;
          if (g && g < 3) { this.bell(523, 0, 0.08); this.bell(392, 0.13, 0.07); }
          else if (g >= 4.5) { this.bell(784, 0, 0.08); this.bell(1175, 0.11, 0.08); }
          else if (g >= 3.5) { this.bell(659, 0, 0.08); this.bell(988, 0.11, 0.07); }
          else { this.bell(587, 0, 0.08); this.bell(784, 0.11, 0.07); }
          break;
        }
        case "stamp": this.tone(95, 0.28, { gain: 0.35, slide: 55, attack: 0.002 }); this.noise(0.12, { gain: 0.25, freq: 700, q: 0.5, type: "lowpass" }); break;
        case "success": [523, 659, 784, 1047].forEach((f, i) => this.tone(f, 0.22, { gain: 0.06, delay: i * 0.09 })); break;
        case "uv": this.tone(140, 0.4, { type: "sawtooth", gain: 0.025, slide: 420 }); this.tone(2400, 0.25, { gain: 0.02, delay: 0.25 }); break;
      }
    } catch (e) { /* звук не обязателен */ }
    this.jit = 1;
  },
};
