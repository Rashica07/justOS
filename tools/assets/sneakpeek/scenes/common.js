// Shared by every scene: curves, the stage (wallpaper, caption, url) and text entrances.
// A scene defines window.render(t) and window.subframes(t); nothing animates on its own.
const CFG = window.CFG;
const W = 1080, H = 1920;

function bezier(x1, y1, x2, y2) {               // CSS cubic-bezier
  const cx = 3 * x1, bx = 3 * (x2 - x1) - cx, ax = 1 - cx - bx;
  const cy = 3 * y1, by = 3 * (y2 - y1) - cy, ay = 1 - cy - by;
  const X = s => ((ax * s + bx) * s + cx) * s, Y = s => ((ay * s + by) * s + cy) * s;
  const dX = s => (3 * ax * s + 2 * bx) * s + cx;
  return x => {
    if (x <= 0) return 0; if (x >= 1) return 1;
    let s = x;
    for (let i = 0; i < 10; i++) { const e = X(s) - x; if (Math.abs(e) < 1e-7) break; s -= e / (dX(s) || 1e-6); }
    return Y(Math.min(1, Math.max(0, s)));
  };
}
const EASE = bezier(.25, 1, .5, 1);             // justOS curves (docs/design/dynamic-bar)
const MORPH = bezier(.3, 1.04, .42, 1);
const INOUT = bezier(.65, 0, .35, 1);
const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x));
const lerp = (a, b, t) => a + (b - a) * t;
const expo = t => (t = clamp(t)) >= 1 ? 1 : 1 - Math.pow(2, -10 * t);
const smooth = t => (t = clamp(t), t * t * (3 - 2 * t));

// damped spring from z0 to 1, starting at rest (same feel as the icon video)
function springTo1(u, z0, zeta = .52, period = 1.0) {
  if (u <= 0) return z0;
  const wd = 2 * Math.PI / period, a = zeta * wd / Math.sqrt(1 - zeta * zeta);
  return 1 + (z0 - 1) * Math.exp(-a * u) * (Math.cos(wd * u) + a / wd * Math.sin(wd * u));
}

function el(tag, cls, parent, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  if (parent) parent.appendChild(e);
  return e;
}
function ico(name, size, parent, color) {        // Lucide glyph by code point
  const i = el('i', 'ico', parent, String.fromCodePoint(CFG.lucide[name]));
  i.style.fontSize = size + 'px';
  if (color) i.style.color = color;
  return i;
}
const px = v => v.toFixed(3) + 'px';
function setBlur(e, b) { e.style.filter = b > .02 ? `blur(${b.toFixed(3)}px)` : 'none'; }

// ---------------------------------------------------------------- stage
const stage = {};
function buildStage() {
  el('div', null, document.body).id = 'wall';
  document.getElementById('wall').style.backgroundImage = `url(${CFG.wall})`;
  el('div', null, document.body).id = 'shade';
  const cap = el('div', null, document.body); cap.id = 'caption'; cap.style.top = CFG.captionTop + 'px';
  stage.words = [];
  CFG.caption.forEach(line => {
    const div = el('div', null, cap);
    line.split(' ').forEach((w, i, arr) => {
      stage.words.push(el('span', 'w', div, w));
      if (i < arr.length - 1) div.appendChild(document.createTextNode(' '));
    });
  });
  const url = el('div', null, document.body, CFG.url); url.id = 'url'; url.style.top = CFG.urlTop + 'px';
  stage.url = url;
}
function textIn(e, t, start, dur = .9, rise = 36, blur0 = 14) {
  const p = (t - start) / dur, ee = expo(p);
  e.style.opacity = smooth(p / .45);
  e.style.transform = `translateY(${px(rise * (1 - ee))})`;
  setBlur(e, blur0 * (1 - ee));
}
function renderStage(t) {
  stage.words.forEach((s, i) => textIn(s, t, CFG.t.caption + i * .07));
  textIn(stage.url, t, CFG.t.url, .8, 18, 8);
}
