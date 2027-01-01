(() => {
  'use strict';

  const $ = (id) => document.getElementById(id);
  const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
  document.documentElement.classList.add('js');

  const FILLS = [
    'linear-gradient(135deg, #26483d, #8fa863)',
    'linear-gradient(135deg, #f94f94, #6750f2, #47d7c9)',
    'linear-gradient(135deg, #0b0c7f, #4331f0, #6aa8f8)',
    'linear-gradient(135deg, #ff7e5f, #feb47b)',
    'linear-gradient(135deg, #73ace8, #eef7ff)',
    'linear-gradient(135deg, #3b1d7a, #c04de0)',
    'linear-gradient(135deg, #f2edcc, #8fa863)',
  ];

  function swatches(host, target, first) {
    FILLS.forEach((fill, i) => {
      const button = document.createElement('button');
      button.type = 'button';
      button.style.background = fill;
      button.setAttribute('aria-label', `Background ${i + 1}`);
      button.setAttribute('aria-pressed', String(i === first));
      button.addEventListener('click', () => {
        target.style.setProperty('--fill', fill);
        host.querySelectorAll('button').forEach((b) => b.setAttribute('aria-pressed', String(b === button)));
      });
      host.append(button);
    });
    target.style.setProperty('--fill', FILLS[first]);
  }

  /* ---------- hero capture demo ---------- */
  const stage = $('stage');
  const scene = $('scene');
  const marquee = $('marquee');
  const size = $('marquee-size');
  const cursor = $('cursor');
  const result = $('result');
  const card = $('shot-card');
  const tools = $('tools');
  const hint = $('hint');
  const tiltButton = $('demo-tilt');
  let start = null;
  let playing = 0;
  let touched = false;

  swatches($('demo-swatches'), result, 1);

  const point = (event) => {
    const box = stage.getBoundingClientRect();
    return { x: clamp(event.clientX - box.left, 0, box.width), y: clamp(event.clientY - box.top, 0, box.height) };
  };

  function select(a, b) {
    const rect = { x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) };
    Object.assign(marquee.style, { left: `${rect.x}px`, top: `${rect.y}px`, width: `${rect.w}px`, height: `${rect.h}px` });
    size.textContent = `${Math.round(rect.x)}, ${Math.round(rect.y)} · ${Math.round(rect.w)} × ${Math.round(rect.h)}`;
    marquee.hidden = false;
    return rect;
  }

  function reset() {
    playing += 1;
    start = null;
    marquee.hidden = cursor.hidden = result.hidden = tools.hidden = true;
    hint.style.opacity = '1';
  }

  function finish(rect) {
    marquee.hidden = cursor.hidden = true;
    if (rect.w < 40 || rect.h < 30) return reset();

    const copy = scene.cloneNode(true);
    copy.removeAttribute('id');
    Object.assign(copy.style, {
      width: `${stage.clientWidth}px`, height: `${stage.clientHeight}px`,
      inset: 'auto', left: `${-rect.x}px`, top: `${-rect.y}px`,
    });
    card.replaceChildren(copy);
    card.style.width = `${rect.w}px`;
    card.style.height = `${rect.h}px`;
    const fit = Math.min((stage.clientWidth * 0.78) / rect.w, (stage.clientHeight * 0.76) / rect.h, 1.6);
    card.style.setProperty('--s', fit.toFixed(3));

    const flash = $('flash');
    flash.classList.remove('go');
    void flash.offsetWidth;
    flash.classList.add('go');
    result.hidden = tools.hidden = false;
    hint.style.opacity = '0';
    document.dispatchEvent(new CustomEvent('capture'));
  }

  /** Draws a selection by itself, for touch screens and the first visit. */
  function play() {
    reset();
    hint.style.opacity = '0';
    const run = playing;
    const from = { x: stage.clientWidth * 0.05, y: stage.clientHeight * 0.06 };
    const to = { x: stage.clientWidth * 0.69, y: stage.clientHeight * 0.85 };
    if (reduced) return finish(select(from, to));

    const began = performance.now();
    cursor.hidden = false;
    const frame = (now) => {
      if (run !== playing) return;
      const t = clamp((now - began) / 1100, 0, 1);
      const eased = 1 - (1 - t) ** 3;
      const here = { x: from.x + (to.x - from.x) * eased, y: from.y + (to.y - from.y) * eased };
      const rect = select(from, here);
      cursor.style.left = `${here.x}px`;
      cursor.style.top = `${here.y}px`;
      if (t < 1) requestAnimationFrame(frame);
      else setTimeout(() => { if (run === playing) finish(rect); }, 350);
    };
    requestAnimationFrame(frame);
  }

  stage.addEventListener('pointerdown', (event) => {
    touched = true;
    if (!result.hidden || event.button !== 0) return;
    if (event.pointerType === 'touch') return;
    playing += 1;
    cursor.hidden = true;
    start = point(event);
    stage.setPointerCapture(event.pointerId);
    hint.style.opacity = '0';
    select(start, start);
  });
  stage.addEventListener('pointermove', (event) => { if (start) select(start, point(event)); });
  stage.addEventListener('pointerup', (event) => {
    if (start) {
      const rect = select(start, point(event));
      start = null;
      finish(rect);
    } else if (event.pointerType === 'touch' && result.hidden) {
      play();
    }
  });
  stage.addEventListener('pointercancel', reset);
  document.addEventListener('keydown', (event) => { if (event.key === 'Escape') reset(); });

  $('demo-run').addEventListener('click', () => {
    touched = true;
    stage.scrollIntoView({ behavior: reduced ? 'auto' : 'smooth', block: 'center' });
    play();
  });
  $('demo-again').addEventListener('click', reset);
  tiltButton.addEventListener('click', () => {
    const on = card.classList.toggle('tilted');
    tiltButton.setAttribute('aria-pressed', String(on));
  });
  addEventListener('resize', () => { if (!result.hidden) reset(); });
  if (matchMedia('(pointer: coarse)').matches) hint.textContent = 'Tap to capture';
  if (!reduced) {
    const onScreen = new IntersectionObserver((entries) => {
      if (!entries[0].isIntersecting) return;
      onScreen.disconnect();
      setTimeout(() => { if (!touched) play(); }, 1200);
    }, { threshold: 0.6 });
    onScreen.observe(stage);
  }

  /* ---------- shortcuts light up ---------- */
  document.addEventListener('keydown', (event) => {
    if (!event.altKey || !event.shiftKey) return;
    const row = document.querySelector(`.key-row[data-key="${event.code.replace('Digit', '')}"]`);
    if (!row) return;
    row.classList.add('lit');
    setTimeout(() => row.classList.remove('lit'), 700);
    if (event.code === 'Digit3') { event.preventDefault(); scrollTo({ top: 0, behavior: reduced ? 'auto' : 'smooth' }); play(); }
  });

  /* ---------- bento ---------- */
  swatches($('bento-swatches'), $('stagelet'), 1);

  document.querySelectorAll('.tile').forEach((tile) => {
    tile.addEventListener('pointermove', (event) => {
      const box = tile.getBoundingClientRect();
      tile.style.setProperty('--x', `${event.clientX - box.left}px`);
      tile.style.setProperty('--y', `${event.clientY - box.top}px`);
    });
  });

  const tiltTile = $('tilt-tile');
  const tiltCard = $('tilt-card');
  if (!reduced) {
    tiltTile.addEventListener('pointermove', (event) => {
      const box = tiltTile.getBoundingClientRect();
      const dx = (event.clientX - box.left) / box.width - 0.5;
      const dy = (event.clientY - box.top) / box.height - 0.5;
      tiltCard.style.transform = `rotateY(${dx * 40}deg) rotateX(${-dy * 30}deg)`;
    });
    tiltTile.addEventListener('pointerleave', () => { tiltCard.style.transform = ''; });
  }

  /* magnifier */
  const loupe = $('loupe');
  const ink = loupe.getContext('2d');
  const art = document.createElement('canvas');
  art.width = 60;
  art.height = 33;
  const paint = art.getContext('2d', { willReadFrequently: true });
  const sky = paint.createLinearGradient(0, 0, 0, 33);
  sky.addColorStop(0, '#26483d');
  sky.addColorStop(0.6, '#8fa863');
  sky.addColorStop(1, '#f2edcc');
  paint.fillStyle = sky;
  paint.fillRect(0, 0, 60, 33);
  paint.fillStyle = '#ffffff';
  [[20, 7, 7, 2], [20, 7, 2, 7], [33, 7, 7, 2], [38, 7, 2, 7], [20, 24, 7, 2], [20, 19, 2, 7], [33, 24, 7, 2], [38, 19, 2, 7]]
    .forEach((r) => paint.fillRect(...r));

  function lens(x, y) {
    ink.imageSmoothingEnabled = false;
    ink.drawImage(art, 0, 0, loupe.width, loupe.height);
    const px = clamp(Math.floor((x / loupe.width) * art.width), 0, art.width - 1);
    const py = clamp(Math.floor((y / loupe.height) * art.height), 0, art.height - 1);
    ink.save();
    ink.beginPath();
    ink.arc(x, y, 38, 0, Math.PI * 2);
    ink.clip();
    ink.drawImage(art, px - 4, py - 4, 9, 9, x - 40.5, y - 40.5, 81, 81);
    ink.restore();
    ink.lineWidth = 3;
    ink.strokeStyle = '#fff';
    ink.beginPath();
    ink.arc(x, y, 38, 0, Math.PI * 2);
    ink.stroke();
    ink.lineWidth = 1;
    ink.strokeRect(x - 4.5, y - 4.5, 9, 9);
    const [r, g, b] = paint.getImageData(px, py, 1, 1).data;
    $('loupe-hex').textContent = `#${[r, g, b].map((v) => v.toString(16).padStart(2, '0')).join('').toUpperCase()}`;
  }
  loupe.addEventListener('pointermove', (event) => {
    const box = loupe.getBoundingClientRect();
    lens((event.clientX - box.left) * (loupe.width / box.width), (event.clientY - box.top) * (loupe.height / box.height));
  });
  lens(86, 40);

  /* draggable pin */
  const pin = $('pinned');
  const area = $('pin-area');
  let grab = null;
  pin.addEventListener('pointerdown', (event) => {
    grab = { x: event.clientX - pin.offsetLeft, y: event.clientY - pin.offsetTop };
    pin.setPointerCapture(event.pointerId);
  });
  pin.addEventListener('pointermove', (event) => {
    if (!grab) return;
    pin.style.left = `${clamp(event.clientX - grab.x, 0, area.clientWidth - pin.offsetWidth)}px`;
    pin.style.top = `${clamp(event.clientY - grab.y, 0, area.clientHeight - pin.offsetHeight)}px`;
  });
  pin.addEventListener('pointerup', () => { grab = null; });
  pin.addEventListener('pointercancel', () => { grab = null; });

  /* ---------- reveal on scroll ---------- */
  const reveals = document.querySelectorAll('.tile, .versions article, .dl, .key-row, .faq details');
  const watcher = new IntersectionObserver((entries) => {
    entries.forEach((entry) => {
      if (!entry.isIntersecting) return;
      entry.target.classList.add('in');
      watcher.unobserve(entry.target);
    });
  }, { threshold: 0.15 });
  reveals.forEach((element) => { element.classList.add('reveal'); watcher.observe(element); });

  /* ---------- point the download buttons at the latest release ---------- */
  fetch('https://api.github.com/repos/ahmrafi22/Screenstop/releases/latest')
    .then((response) => (response.ok ? response.json() : Promise.reject(response.status)))
    .then((release) => {
      let matched = 0;
      document.querySelectorAll('.dl').forEach((link) => {
        const pattern = new RegExp(link.dataset.asset);
        const asset = release.assets.find((a) => pattern.test(a.name));
        if (!asset) return;
        matched += 1;
        link.href = asset.browser_download_url;
        const note = link.querySelector('small');
        note.textContent = `${note.textContent} · ${(asset.size / 1048576).toFixed(1)} MB`;
      });
      if (matched) $('version').textContent = release.tag_name;
    })
    .catch(() => { /* the buttons already point at the releases page */ });
})();
