/* Effects ported from the Showpiece component library to plain JavaScript. */
(() => {
  'use strict';

  const $ = (id) => document.getElementById(id);
  const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const clamp = (v, lo = 0, hi = 1) => Math.min(hi, Math.max(lo, v));
  const mix = (a, b, t) => a + (b - a) * t;
  const ease = (t) => t * t * (3 - 2 * t);
  const NS = 'http://www.w3.org/2000/svg';
  const svg = (name, attrs = {}) => {
    const node = document.createElementNS(NS, name);
    Object.entries(attrs).forEach(([k, v]) => node.setAttribute(k, v));
    return node;
  };

  /** Runs `step(seconds)` every frame while `el` is on screen. */
  function whileVisible(el, step) {
    let frame = 0;
    let last = 0;
    const tick = (now) => {
      step(Math.min(now - last, 48) / 1000, now / 1000);
      last = now;
      frame = requestAnimationFrame(tick);
    };
    new IntersectionObserver(([entry]) => {
      cancelAnimationFrame(frame);
      if (!entry.isIntersecting) return;
      last = performance.now();
      frame = requestAnimationFrame(tick);
    }).observe(el);
  }

  /** How far a tall section has been scrolled through, 0 to 1. */
  const progress = (section) => {
    const box = section.getBoundingClientRect();
    return clamp(-box.top / Math.max(1, box.height - innerHeight));
  };

  const onScroll = [];
  let queued = false;
  const runScroll = () => { queued = false; onScroll.forEach((fn) => fn()); };
  const queueScroll = () => { if (!queued) { queued = true; requestAnimationFrame(runScroll); } };
  addEventListener('scroll', queueScroll, { passive: true });
  addEventListener('resize', queueScroll);

  /* ================= camera shutter on first visit ================= */
  function shutter() {
    let seen = false;
    try { seen = sessionStorage.getItem('shutter') === '1'; sessionStorage.setItem('shutter', '1'); } catch { /* private mode */ }
    if (calm || seen) return;

    const cover = document.createElement('div');
    cover.className = 'shutter';
    cover.setAttribute('aria-hidden', 'true');
    const art = svg('svg', { width: '100%', height: '100%' });
    const iris = svg('path', { 'fill-rule': 'evenodd', fill: '#0a1511' });
    const blades = svg('path', { fill: 'none', stroke: 'rgba(242,237,204,0.22)', 'stroke-width': '1.5' });
    art.append(iris, blades);
    const mark = document.createElement('img');
    mark.src = 'assets/icon.svg';
    mark.alt = '';
    cover.append(art, mark);
    document.body.append(cover);

    const began = performance.now();
    const draw = (now) => {
      const t = clamp((now - began - 450) / 900);
      const [w, h] = [innerWidth, innerHeight];
      const reach = Math.hypot(w, h);
      const radius = ease(t) * reach * 0.62;
      const turn = ease(t) * 1.1;
      const corners = Array.from({ length: 8 }, (_, i) => {
        const a = turn + (i * Math.PI) / 4;
        return [w / 2 + Math.cos(a) * radius, h / 2 + Math.sin(a) * radius];
      });
      iris.setAttribute('d', `M0 0H${w}V${h}H0Z M${corners.map((p) => p.join(' ')).join('L')}Z`);
      blades.setAttribute('d', corners.map(([x, y], i) => {
        const [nx, ny] = corners[(i + 1) % 8];
        const length = Math.hypot(nx - x, ny - y) || 1;
        const a = turn + (i * Math.PI) / 4 - Math.PI * 0.375;
        const dx = length > 1 ? (x - nx) / length : Math.cos(a);
        const dy = length > 1 ? (y - ny) / length : Math.sin(a);
        return `M${x} ${y}l${dx * reach} ${dy * reach}`;
      }).join(''));
      mark.style.opacity = String(1 - clamp(t * 3));
      mark.style.transform = `scale(${1 + t * 0.4})`;
      if (t < 1) requestAnimationFrame(draw);
      else cover.remove();
    };
    draw(began);
    setTimeout(() => cover.remove(), 2500);
  }

  /* ================= dots that dodge the pointer ================= */
  function repelGrid() {
    const canvas = $('dots');
    const hero = canvas.parentElement;
    const pen = canvas.getContext('2d');
    const SPACING = 28;
    const RADIUS = 150;
    let dots = new Float32Array(0); // home x, home y, offset x, offset y, velocity x, velocity y
    let size = [0, 0];
    let waves = [];
    const pointer = { x: 0, y: 0, on: false };
    let awake = true;

    new ResizeObserver(() => {
      const scale = Math.min(devicePixelRatio, 2);
      size = [canvas.clientWidth, canvas.clientHeight];
      canvas.width = size[0] * scale;
      canvas.height = size[1] * scale;
      pen.setTransform(scale, 0, 0, scale, 0, 0);
      const columns = Math.floor(size[0] / SPACING) + 1;
      const rows = Math.floor(size[1] / SPACING) + 1;
      dots = new Float32Array(columns * rows * 6);
      for (let i = 0; i < columns * rows; i++) {
        dots[i * 6] = (i % columns) * SPACING + (size[0] % SPACING) / 2;
        dots[i * 6 + 1] = Math.floor(i / columns) * SPACING + 8;
      }
      awake = true;
    }).observe(canvas);

    const step = (dt) => {
      if (!awake) return;
      let energy = 0;
      const drag = Math.exp(-dt * 9);
      pen.clearRect(0, 0, size[0], size[1]);
      const rest = new Path2D();
      const hot = new Path2D();
      for (let i = 0; i < dots.length; i += 6) {
        const x = dots[i] + dots[i + 2];
        const y = dots[i + 1] + dots[i + 3];
        let ax = -dots[i + 2] * 90;
        let ay = -dots[i + 3] * 90;
        if (pointer.on) {
          const dx = x - pointer.x;
          const dy = y - pointer.y;
          const d = Math.hypot(dx, dy) || 1;
          if (d < RADIUS) {
            const push = (1 - d / RADIUS) ** 2 * 9000;
            ax += (dx / d) * push;
            ay += (dy / d) * push;
          }
        }
        for (const wave of waves) {
          const dx = dots[i] - wave.x;
          const dy = dots[i + 1] - wave.y;
          const d = Math.hypot(dx, dy) || 1;
          const front = Math.exp(-(((d - wave.age * 900) / 46) ** 2)) * 7000 * Math.exp(-wave.age * 1.6);
          ax += (dx / d) * front;
          ay += (dy / d) * front;
        }
        dots[i + 4] = (dots[i + 4] + ax * dt) * drag;
        dots[i + 5] = (dots[i + 5] + ay * dt) * drag;
        dots[i + 2] += dots[i + 4] * dt;
        dots[i + 3] += dots[i + 5] * dt;
        const moved = Math.hypot(dots[i + 2], dots[i + 3]);
        energy = Math.max(energy, moved, Math.abs(dots[i + 4]) + Math.abs(dots[i + 5]));
        const r = 1.3 * Math.min(1 + moved / SPACING, 2.4);
        const path = moved > 5 ? hot : rest;
        path.moveTo(x + r, y);
        path.arc(x, y, r, 0, Math.PI * 2);
      }
      pen.fillStyle = 'rgba(143, 168, 99, 0.34)';
      pen.fill(rest);
      pen.fillStyle = '#cbe586';
      pen.fill(hot);
      waves = waves.filter((wave) => (wave.age += dt) < 2);
      if (energy < 0.05 && !waves.length && !pointer.on) awake = false;
    };

    const locate = (event) => {
      const box = canvas.getBoundingClientRect();
      return [event.clientX - box.left, event.clientY - box.top];
    };
    const burst = (x, y) => { if (!calm) { waves.push({ x, y, age: 0 }); awake = true; } };
    hero.addEventListener('pointermove', (event) => {
      if (calm) return;
      [pointer.x, pointer.y] = locate(event);
      pointer.on = true;
      awake = true;
    });
    hero.addEventListener('pointerleave', () => { pointer.on = false; });
    hero.addEventListener('pointerdown', (event) => {
      if (!event.target.closest('button, a, .stage')) burst(...locate(event));
    });
    // Each capture in the demo sends a ripple through the grid.
    document.addEventListener('capture', () => {
      const stage = $('stage').getBoundingClientRect();
      const box = canvas.getBoundingClientRect();
      burst(stage.left + stage.width / 2 - box.left, stage.top + stage.height / 2 - box.top);
    });
    whileVisible(canvas, step);
  }

  /* ================= red pen ================= */
  // Strokes of a handwritten alphabet: letters are 10 high and stand on 0.
  const HAND = {
    a: '8,9 5,10 1,7 1,2 4,0 7,3 8,10 8,3 10,0', d: '8,8 5,10 1,7 1,2 4,0 7,3 8,10 8,17 8,6 9,0',
    e: '1,5 8,6 7,10 3,10 1,6 2,1 5,0 9,2', n: '1,10 1,0 1,6 4,10 7,9 8,5 8,0', o: '5,10 1,8 1,3 4,0 8,3 8,8 5,10',
    r: '1,10 1,0 1,6 4,10 7,9', w: '0,10 3,0 6,8 9,0 12,10', s: '7,9 4,10 1,8 3,5 7,3 6,0 1,1',
    t: '4,15 4,4 6,0 9,1|0,10 8,10.5', '!': '2,16 2,5|2,1 2.3,0.4',
  };

  function redPen() {
    const section = $('pen');
    const stage = $('pen-stage');
    const art = $('pen-art');
    let strokes = [];
    let tip = null;

    const chance = (i) => { const v = Math.sin(i * 127.1) * 43758.5453; return v - Math.floor(v) - 0.5; };
    const curve = (points) => points.reduce((d, [x, y], i) => {
      if (!i) return `M${x} ${y}`;
      const [px, py] = points[i - 1];
      return `${d} Q${px} ${py} ${(px + x) / 2} ${(py + y) / 2}`;
    }, '') + ` L${points[points.length - 1].join(' ')}`;

    function add(points, width = 4) {
      const path = svg('path', { d: curve(points), 'stroke-width': width });
      art.append(path);
      const length = path.getTotalLength();
      path.style.strokeDasharray = `${length} ${length}`;
      strokes.push({ path, length });
    }

    function write(text, x, y, unit) {
      let at = x;
      [...text].forEach((letter, n) => {
        if (letter === ' ') { at += 6 * unit; return; }
        const parts = (HAND[letter] || '').split('|').filter(Boolean);
        let wide = 0;
        parts.forEach((part) => {
          const points = part.split(' ').map((pair, i) => {
            const [px, py] = pair.split(',').map(Number);
            wide = Math.max(wide, px);
            return [at + px * unit + chance(n * 9 + i) * 1.6, y - py * unit + chance(n * 7 + i) * 1.6];
          });
          add(points, 2.6);
        });
        at += (wide + 3.4) * unit;
      });
    }

    function build() {
      art.replaceChildren();
      strokes = [];
      const origin = stage.getBoundingClientRect();
      art.setAttribute('viewBox', `0 0 ${origin.width} ${origin.height}`);
      stage.querySelectorAll('[data-pen]').forEach((word, index) => {
        const box = word.getBoundingClientRect();
        const [x, y, w, h] = [box.left - origin.left, box.top - origin.top, box.width, box.height];
        const kind = word.dataset.pen;
        if (kind === 'circle') {
          add(Array.from({ length: 30 }, (_, i) => {
            const a = -2.4 + (i / 29) * Math.PI * 2.25;
            const grow = 1 + chance(index + i) * 0.07 + (i / 29) * 0.07;
            return [x + w / 2 + Math.cos(a) * (w * 0.6) * grow, y + h / 2 + Math.sin(a) * (h * 0.54) * grow];
          }));
        } else if (kind === 'underline') {
          [0, 7].forEach((drop, n) => add(Array.from({ length: 9 }, (_, i) =>
            [x + (n ? 8 : -4) + (i / 8) * (w - (n ? 10 : -6)), y + h * 0.92 + drop + chance(index + i + n * 11) * 5])));
        } else if (kind === 'strike') {
          add(Array.from({ length: 12 }, (_, i) =>
            [x - 6 + (i / 11) * (w + 12), y + h * 0.56 + chance(index + i) * 8 - (i / 11) * 5]), 5);
        } else if (kind === 'note') {
          const unit = Math.max(1.5, Math.min(2.4, h / 30));
          const note = word.dataset.note;
          const noteX = clamp(x - 40, 4, origin.width - note.length * 13 * unit);
          const noteY = y + h + 30 + 16 * unit;
          write(note, noteX, noteY, unit);
          const end = [x + w * 0.5, y + h * 0.98];
          const start = [noteX + note.length * 11.5 * unit, noteY - 6 * unit];
          add([start, [(start[0] + end[0]) / 2 + 28, start[1] - 2], [end[0] + 10, end[1] + 18], end], 3);
          add([[end[0] - 2, end[1] + 16], end, [end[0] + 15, end[1] + 9]], 3);
        }
      });
      tip = svg('g', { class: 'nib' });
      tip.append(svg('path', { d: 'M0 0l6-16 34-34a6 6 0 0 1 9 0l5 5a6 6 0 0 1 0 9l-34 34z' }));
      art.append(tip);
      draw();
    }

    function draw() {
      const box = section.getBoundingClientRect();
      const done = calm ? 1 : clamp((innerHeight * 0.82 - box.top) / (innerHeight * 0.75));
      const total = strokes.reduce((sum, s) => sum + s.length, 0);
      let left = done * total;
      let point = null;
      strokes.forEach(({ path, length }) => {
        const part = clamp(left, 0, length);
        path.style.strokeDashoffset = length - part;
        path.style.visibility = part > 0 ? 'visible' : 'hidden';
        if (part > 0 && part < length) point = path.getPointAtLength(part);
        left -= length;
      });
      if (!tip) return;
      tip.style.display = point ? '' : 'none';
      if (point) tip.setAttribute('transform', `translate(${point.x} ${point.y})`);
    }

    new ResizeObserver(build).observe(stage);
    document.fonts.ready.then(build);
    onScroll.push(draw);
  }

  /* ================= exploded view ================= */
  function exploded() {
    const section = $('inside');
    const iso = $('iso');
    const layers = [...iso.children];
    const items = [...section.querySelectorAll('.layer-list li')];
    if (calm) section.classList.add('flat');

    const draw = () => {
      const p = progress(section);
      // Assembled, pulled apart, visited one by one, then put back together.
      const apart = calm ? 1 : ease(clamp(p / 0.22)) * (1 - ease(clamp((p - 0.9) / 0.1)));
      const at = Math.floor(clamp((p - 0.18) / 0.7, 0, 0.999) * layers.length);
      const active = apart > 0.6 ? at : -1;
      const narrow = innerWidth < 860;
      const gap = (narrow ? 38 : 62) * apart;
      iso.style.transform = `translateY(${apart * (narrow ? -6 : 22)}px) scale(${1 - apart * 0.2}) rotateX(${54 * apart}deg) rotateZ(${-38 * apart}deg)`;
      layers.forEach((layer, i) => {
        const lifted = i === active ? 22 : 0;
        layer.style.transform = `translateZ(${(i - 2.5) * gap + lifted}px)`;
        layer.classList.toggle('dim', active >= 0 && i > active);
        layer.classList.toggle('on', i === active);
      });
      items.forEach((item, i) => item.classList.toggle('on', i === active));
    };
    onScroll.push(draw);
    draw();
  }

  /* ================= shots that snap into the brackets ================= */
  function brackets() {
    const section = $('showcase');
    const track = $('reel');
    const frame = $('frame');
    const shots = [...track.querySelectorAll('img')];
    const label = $('reel-name');
    const number = $('reel-number');
    const caption = $('reel-caption');
    let shown = -1;
    if (calm) { section.classList.add('flat'); return; }

    const draw = () => {
      const p = progress(section) * (shots.length - 1);
      const from = Math.floor(p);
      const to = Math.min(shots.length - 1, from + 1);
      // Rest on each picture for a while, then move on.
      const t = ease(clamp((p - from - 0.3) / 0.4));
      const view = track.parentElement;
      const centre = (img) => img.offsetTop + img.offsetHeight / 2;
      const y = mix(centre(shots[from]), centre(shots[to]), t);
      track.style.transform = `translateY(${view.clientHeight / 2 - y}px)`;
      const pad = innerWidth < 700 ? 20 : 40;
      frame.style.width = `${mix(shots[from].offsetWidth, shots[to].offsetWidth, t) + pad}px`;
      frame.style.height = `${mix(shots[from].offsetHeight, shots[to].offsetHeight, t) + pad}px`;
      const now = t < 0.5 ? from : to;
      shots.forEach((img, i) => img.classList.toggle('on', i === now));
      if (now !== shown) {
        shown = now;
        label.textContent = shots[now].dataset.name;
        number.textContent = `${String(now + 1).padStart(2, '0')} / ${String(shots.length).padStart(2, '0')}`;
        caption.textContent = shots[now].dataset.caption;
      }
    };
    shots.forEach((img) => img.addEventListener('load', queueScroll));
    onScroll.push(draw);
    draw();
  }

  /* ================= every background on a waving strip ================= */
  // The 18 gradient presets that ship with the app.
  const T = [0.5, 0], B = [0.5, 1], TL = [0, 0], TR = [1, 0], BL = [0, 1], BR = [1, 1];
  const PRESETS = [
    ['Serene Skies', '#73ade0', '#a8d6f7', '#ebf5fc', T, B], ['Frosted Glass', '#edf7fa', '#b8e0ed', '#85b5e0', TL, BR],
    ['Aurora', '#fa4f94', '#6652f2', '#4ad6cc', TL, BR], ['Cobalt', '#0a0d80', '#4230ed', '#6babfa', T, BR],
    ['Peach', '#fa615c', '#fcb55c', '#e654a6', TL, BR], ['Glass', '#def2f0', '#75c4db', '#4087ed', TL, BR],
    ['Plasma', '#140538', '#591fd6', '#f2426b', TR, BL], ['Mango', '#fcbf33', '#f55436', '#ab30e3', TL, BR],
    ['Mist', '#f0f0eb', '#cce0f0', '#f2c2b3', TL, BR], ['Lagoon', '#144d8a', '#40a3b8', '#b3ebc7', BL, TR],
    ['Ember', '#2e0814', '#db2b2e', '#ffab40', TL, BR], ['Violet', '#3d1482', '#9638f0', '#f56bbd', T, BR],
    ['Sea Glass', '#6edbbf', '#409ecc', '#3859bf', TL, BR], ['Citrus', '#fce84d', '#70c74a', '#1f946b', TR, BL],
    ['Amethyst', '#1a1447', '#5926a6', '#c263f2', BL, TR], ['Sorbet', '#ff7d82', '#ffbd7a', '#8fc7fa', TL, BR],
    ['Mineral', '#edf5f2', '#a3b8d1', '#546b8c', TL, BR], ['Dawn', '#fa9ec4', '#fad178', '#6bb5f5', BL, TR],
  ];

  function card([name, a, b, c, from, to]) {
    const canvas = Object.assign(document.createElement('canvas'), { width: 384, height: 264 });
    const pen = canvas.getContext('2d');
    const round = (x, y, w, h, r) => { pen.beginPath(); pen.roundRect(x, y, w, h, r); };
    const fill = pen.createLinearGradient(from[0] * 384, from[1] * 264, to[0] * 384, to[1] * 264);
    fill.addColorStop(0, a);
    fill.addColorStop(0.5, b);
    fill.addColorStop(1, c);
    round(0, 0, 384, 264, 26);
    pen.fillStyle = fill;
    pen.fill();
    pen.shadowColor = 'rgba(0,0,0,0.35)';
    pen.shadowBlur = 26;
    pen.shadowOffsetY = 14;
    round(58, 46, 268, 150, 12);
    pen.fillStyle = '#f6f7f9';
    pen.fill();
    pen.shadowColor = 'transparent';
    round(58, 46, 268, 30, [12, 12, 0, 0]);
    pen.fillStyle = '#222834';
    pen.fill();
    ['#ff5f57', '#febc2e', '#28c840'].forEach((colour, i) => {
      pen.beginPath();
      pen.arc(76 + i * 15, 61, 4.5, 0, 7);
      pen.fillStyle = colour;
      pen.fill();
    });
    pen.fillStyle = '#cfd5dd';
    [[92, 130], [110, 96], [128, 112]].forEach(([y, w]) => { round(78, y, w, 9, 4.5); pen.fill(); });
    pen.fillStyle = '#5aa9ff';
    [34, 58, 44, 76].forEach((h, i) => { round(222 + i * 23, 180 - h, 15, h, 4); pen.fill(); });
    pen.font = '600 20px "Segoe UI", system-ui, sans-serif';
    const wide = pen.measureText(name).width + 28;
    round((384 - wide) / 2, 214, wide, 34, 17);
    pen.fillStyle = 'rgba(10, 21, 17, 0.72)';
    pen.fill();
    pen.fillStyle = '#fff';
    pen.textAlign = 'center';
    pen.textBaseline = 'middle';
    pen.fillText(name, 192, 232);
    return canvas;
  }

  function waveStrip() {
    const canvas = $('wave');
    if (!HTMLCanvasElement.prototype.getContext || !CanvasRenderingContext2D.prototype.roundRect) return;
    const gl = canvas.getContext('webgl', { premultipliedAlpha: true, antialias: true });
    if (!gl) return;

    const compile = (type, source) => {
      const shader = gl.createShader(type);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      return shader;
    };
    const program = gl.createProgram();
    gl.attachShader(program, compile(gl.VERTEX_SHADER, `
      attribute vec2 uv;
      uniform vec2 view, card;
      uniform float left, time, surge;
      varying vec2 at;
      varying float shade;
      void main() {
        vec3 p = vec3(left + uv.x * card.x, (view.y - card.y) * 0.5 + uv.y * card.y, 0.0);
        float ride = p.x * 0.0068 - time * 1.4 + p.y * 0.0022;
        p.z = (sin(ride) * 46.0 + sin(ride * 2.3 + 1.0) * 12.0) * surge;
        p.y += sin(ride * 0.8 + 0.6) * 16.0 * surge;
        shade = 1.0 + cos(ride) * 0.17 * surge;
        float s = 900.0 / (900.0 - p.z);
        vec2 q = (p.xy - view * 0.5) * s + view * 0.5;
        gl_Position = vec4(q.x / view.x * 2.0 - 1.0, 1.0 - q.y / view.y * 2.0, 0.0, 1.0);
        at = uv;
      }`));
    gl.attachShader(program, compile(gl.FRAGMENT_SHADER, `
      precision mediump float;
      uniform sampler2D picture;
      varying vec2 at;
      varying float shade;
      void main() {
        vec4 c = texture2D(picture, at);
        gl_FragColor = vec4(c.rgb * shade, c.a);
      }`));
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return;
    gl.useProgram(program);

    // One strip of narrow columns, so the card can bend.
    const COLUMNS = 28;
    const mesh = [];
    for (let i = 0; i <= COLUMNS; i++) mesh.push(i / COLUMNS, 0, i / COLUMNS, 1);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(mesh), gl.STATIC_DRAW);
    const uv = gl.getAttribLocation(program, 'uv');
    gl.enableVertexAttribArray(uv);
    gl.vertexAttribPointer(uv, 2, gl.FLOAT, false, 0, 0);

    const textures = PRESETS.map((preset) => {
      const texture = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, texture);
      gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, card(preset));
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      return texture;
    });
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    const u = (name) => gl.getUniformLocation(program, name);
    const [uView, uCard, uLeft, uTime, uSurge] = ['view', 'card', 'left', 'time', 'surge'].map(u);

    let offset = 0;
    let speed = 0;
    let held = null;
    let lastScroll = scrollY;

    const draw = (dt, time) => {
      const scale = Math.min(devicePixelRatio, 2);
      const [w, h] = [canvas.clientWidth, canvas.clientHeight];
      if (canvas.width !== Math.round(w * scale) || canvas.height !== Math.round(h * scale)) {
        canvas.width = Math.round(w * scale);
        canvas.height = Math.round(h * scale);
        gl.viewport(0, 0, canvas.width, canvas.height);
      }
      const scrolled = scrollY - lastScroll;
      lastScroll = scrollY;
      if (held === null) {
        speed += (scrolled * 14 - speed) * 0.06;
        offset += (calm ? 0 : 46 + speed) * dt;
      }
      const cardH = h * 0.66;
      const cardW = (cardH * 384) / 264;
      const pitch = cardW + 22;
      const span = pitch * textures.length;
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.uniform2f(uView, w, h);
      gl.uniform2f(uCard, cardW, cardH);
      gl.uniform1f(uTime, calm ? 0 : time);
      gl.uniform1f(uSurge, calm ? 0.35 : 1 + Math.min(Math.abs(speed) / 900, 1));
      textures.forEach((texture, i) => {
        const left = ((((i * pitch - offset) % span) + span) % span) - pitch;
        if (left > w + cardW) return;
        gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.uniform1f(uLeft, left);
        gl.drawArrays(gl.TRIANGLE_STRIP, 0, mesh.length / 2);
      });
    };

    canvas.addEventListener('pointerdown', (event) => { held = event.clientX; canvas.setPointerCapture(event.pointerId); });
    canvas.addEventListener('pointermove', (event) => {
      if (held === null) return;
      offset -= event.clientX - held;
      speed = (held - event.clientX) * 40;
      held = event.clientX;
    });
    const release = () => { held = null; };
    canvas.addEventListener('pointerup', release);
    canvas.addEventListener('pointercancel', release);
    canvas.parentElement.classList.add('live');
    whileVisible(canvas, draw);
  }

  /* ================= editor tools you can throw ================= */
  function toybox() {
    const box = $('toybox');
    const chips = [...box.querySelectorAll('.chip-body')];
    if (calm) { box.classList.add('flat'); return; }
    const bodies = chips.map((el) => ({ el, x: 0, y: 0, vx: 0, vy: 0, r: 40, spin: 0, held: false }));
    let width = 0;
    let height = 0;
    let dropped = false;

    const fit = () => {
      width = box.clientWidth;
      height = box.clientHeight;
      bodies.forEach((b) => { b.r = b.el.offsetWidth / 2; b.x = clamp(b.x, b.r, width - b.r); });
    };
    const drop = () => {
      fit();
      bodies.forEach((b, i) => {
        b.x = b.r + ((i * 0.618) % 1) * (width - b.r * 2);
        b.y = -b.r - i * 55;
        b.vx = (i % 2 ? 1 : -1) * 40;
        b.vy = 0;
      });
    };
    new ResizeObserver(fit).observe(box);

    const step = (dt) => {
      if (!dropped) { dropped = true; drop(); }
      const h = dt / 3;
      for (let pass = 0; pass < 3; pass++) {
        bodies.forEach((b) => {
          if (b.held) return;
          b.vy += 1900 * h;
          b.x += b.vx * h;
          b.y += b.vy * h;
          if (b.x < b.r) { b.x = b.r; b.vx = Math.abs(b.vx) * 0.55; }
          if (b.x > width - b.r) { b.x = width - b.r; b.vx = -Math.abs(b.vx) * 0.55; }
          if (b.y > height - b.r) {
            b.y = height - b.r;
            b.vy = b.vy > 90 ? -b.vy * 0.42 : 0;
            b.vx *= 0.985;
          }
        });
        for (let i = 0; i < bodies.length; i++) {
          for (let j = i + 1; j < bodies.length; j++) {
            const a = bodies[i];
            const b = bodies[j];
            const dx = b.x - a.x;
            const dy = b.y - a.y;
            const d = Math.hypot(dx, dy) || 0.01;
            const overlap = a.r + b.r - d;
            if (overlap <= 0) continue;
            const nx = dx / d;
            const ny = dy / d;
            const share = a.held ? 0 : b.held ? 1 : 0.5;
            a.x -= nx * overlap * share;
            a.y -= ny * overlap * share;
            b.x += nx * overlap * (1 - share);
            b.y += ny * overlap * (1 - share);
            const closing = (b.vx - a.vx) * nx + (b.vy - a.vy) * ny;
            if (closing < 0) {
              const hit = closing * 0.68;
              a.vx += hit * nx; a.vy += hit * ny;
              b.vx -= hit * nx; b.vy -= hit * ny;
            }
          }
        }
      }
      bodies.forEach((b) => {
        b.spin += (b.vx * dt) / b.r;
        // Settle upright when nearly at rest, so the labels stay readable.
        if (Math.abs(b.vx) < 30) b.spin += (Math.round(b.spin / (Math.PI * 2)) * Math.PI * 2 - b.spin) * 0.06;
        b.el.style.transform = `translate(${b.x - b.r}px, ${b.y - b.r}px) rotate(${b.spin}rad)`;
      });
    };

    bodies.forEach((b) => {
      let grab = null;
      b.el.addEventListener('pointerdown', (event) => {
        b.el.setPointerCapture(event.pointerId);
        b.held = true;
        grab = { x: event.clientX - b.x, y: event.clientY - b.y, at: performance.now() };
        b.vx = b.vy = 0;
      });
      b.el.addEventListener('pointermove', (event) => {
        if (!grab) return;
        const now = performance.now();
        const passed = Math.max(0.008, (now - grab.at) / 1000);
        const x = clamp(event.clientX - grab.x, b.r, width - b.r);
        const y = clamp(event.clientY - grab.y, b.r, height - b.r);
        b.vx = clamp((x - b.x) / passed, -2600, 2600);
        b.vy = clamp((y - b.y) / passed, -2600, 2600);
        b.x = x;
        b.y = y;
        grab.at = now;
      });
      const release = () => { grab = null; b.held = false; };
      b.el.addEventListener('pointerup', release);
      b.el.addEventListener('pointercancel', release);
    });
    $('shake').addEventListener('click', () => bodies.forEach((b, i) => {
      b.vy = -700 - ((i * 137) % 600);
      b.vx = ((i * 271) % 900) - 450;
    }));
    whileVisible(box, step);
  }

  /* ================= numbers that count up ================= */
  function counters() {
    const watch = new IntersectionObserver((entries) => entries.forEach((entry) => {
      if (!entry.isIntersecting) return;
      watch.unobserve(entry.target);
      const el = entry.target;
      const goal = Number(el.dataset.count);
      const places = Number(el.dataset.places || 0);
      const began = performance.now();
      const tick = (now) => {
        const t = calm ? 1 : clamp((now - began) / 1100);
        el.textContent = (goal * (1 - (1 - t) ** 3)).toFixed(places);
        if (t < 1) requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    }), { threshold: 0.6 });
    document.querySelectorAll('[data-count]').forEach((el) => watch.observe(el));
  }

  const bar = $('progress');
  onScroll.push(() => {
    const most = document.documentElement.scrollHeight - innerHeight;
    bar.style.transform = `scaleX(${most > 0 ? clamp(scrollY / most) : 0})`;
  });

  // One effect failing must not take the rest of the page with it.
  [shutter, repelGrid, redPen, exploded, brackets, waveStrip, toybox, counters].forEach((start) => {
    try { start(); } catch (error) { console.error(start.name, error); }
  });
  runScroll();
})();
