// What a page's scripts see: the document, its events, requests, storage.
// Point (tab.rs) evaluates it in the JavaScript sandbox, then talks to it
// through `__page`, always with text.
'use strict';
(function (global) {
  const AGENT_NAME = 'AGENT';
  const words = s => s.split(' ');
  const VOID = new Set(words('area base br col embed hr img input link meta source track wbr'));
  const RAW = new Set(words('script style textarea title noscript iframe xmp'));
  const has = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
  // Old libraries (Prototype) put their own in place of these, and theirs
  // know nothing of a Map or a Set: Point keeps the language's.
  const { from } = Array, { keys: keysOf, values: valuesOf } = Object;
  const listOf = (...a) => from.apply(Array, a);
  // Nor does the text for Point go through a toJSON of theirs, which would
  // write a list as a string.
  const { stringify } = JSON, ROOTS = [Array.prototype, String.prototype, Number.prototype, Object.prototype];
  const toText = v => {
    const theirs = ROOTS.map(p => Object.getOwnPropertyDescriptor(p, 'toJSON'));
    if (!theirs.some(Boolean)) return stringify(v);
    ROOTS.forEach((p, i) => { if (theirs[i]) delete p.toJSON; });
    try { return stringify(v); } finally {
      ROOTS.forEach((p, i) => { if (theirs[i]) Object.defineProperty(p, 'toJSON', theirs[i]); });
    }
  };
  const errors = [];
  let dirty = false;
  let nodeCount = 0;
  const byId = new Map();          // ids given to Point -> elements
  let go = null;                   // where the page asked to navigate
  let post = null;                 // the form it asked to send: [address, data]
  let pageURL = 'about:blank';
  let baseURL = '';
  let view = { width: 1000, height: 700 };
  const scrolls = [];              // where the page asked to be scrolled: [element, x, y]
  let above = null;                // the page this one is in
  let windows = [];                // addresses to open in tabs of their own
  let said = [];                   // what alert() said
  const tops = new Map();          // element id -> [left, top], when scrolled
  let measured = false;            // whether the page ever asked for a place
  const started = Date.now();
  const now = () => Date.now() - started;

  function report(e) {
    if (errors.length < 20) errors.push(String(e && e.message !== undefined ? (e.name || 'Error') + ': ' + e.message : e).slice(0, 500));
  }
  // An exception nobody caught: the page may want to know.
  function uncaught(e) {
    if (atWork) { atWork.failed(e); return; }
    report(e);
    try {
      const event = new ErrorEvent('error', { message: String(e && e.message || e), error: e, cancelable: true });
      window.dispatchEvent(event);
    } catch (_) { }
  }

  // ---- Events ----

  class Event {
    constructor(type, init) {
      init = init || {};
      this.type = String(type);
      this.bubbles = !!init.bubbles; this.cancelable = !!init.cancelable; this.composed = !!init.composed;
      this.defaultPrevented = false; this.target = null; this.currentTarget = null; this.eventPhase = 0;
      this.timeStamp = now(); this.isTrusted = !!init.isTrusted;
      this._stop = false; this._halt = false; this._path = [];
      const own = this.constructor._fields;
      for (const k in own) this[k] = has(init, k) ? init[k] : own[k];
    }
    get srcElement() { return this.target; }
    get returnValue() { return !this.defaultPrevented; }
    set returnValue(v) { if (!v) this.preventDefault(); }
    get cancelBubble() { return this._stop; }
    set cancelBubble(v) { if (v) this._stop = true; }
    composedPath() { return this._path.map(p => p.node); }
    preventDefault() { if (this.cancelable && !this._passive) this.defaultPrevented = true; }
    stopPropagation() { this._stop = true; }
    stopImmediatePropagation() { this._stop = true; this._halt = true; }
    initEvent(type, bubbles, cancelable) { this.type = type; this.bubbles = !!bubbles; this.cancelable = !!cancelable; }
    initCustomEvent(type, bubbles, cancelable, detail) { this.initEvent(type, bubbles, cancelable); this.detail = detail; }
    getModifierState() { return false; }
  }
  Event._fields = {};
  Object.assign(Event, { NONE: 0, CAPTURING_PHASE: 1, AT_TARGET: 2, BUBBLING_PHASE: 3 });
  Object.assign(Event.prototype, { NONE: 0, CAPTURING_PHASE: 1, AT_TARGET: 2, BUBBLING_PHASE: 3 });
  const kinds = { Event };
  const kind = (name, parent, fields) => {
    const c = { [name]: class extends parent {} }[name];
    c._fields = Object.assign({}, parent._fields, fields);
    return (kinds[name] = c);
  };
  const keysHeld = { ctrlKey: false, shiftKey: false, altKey: false, metaKey: false };
  const CustomEvent = kind('CustomEvent', Event, { detail: null });
  const UIEvent = kind('UIEvent', Event, { detail: 0, view: null, which: 0 });
  const MouseEvent = kind('MouseEvent', UIEvent, Object.assign({ button: 0, buttons: 0, clientX: 0, clientY: 0, pageX: 0, pageY: 0, screenX: 0, screenY: 0, offsetX: 0, offsetY: 0, movementX: 0, movementY: 0, relatedTarget: null }, keysHeld));
  const PointerEvent = kind('PointerEvent', MouseEvent, { pointerId: 1, pointerType: 'mouse', isPrimary: true, width: 1, height: 1, pressure: 0 });
  const FocusEvent = kind('FocusEvent', UIEvent, { relatedTarget: null });
  const InputEvent = kind('InputEvent', UIEvent, { data: null, inputType: '', isComposing: false });
  const KeyboardEvent = kind('KeyboardEvent', UIEvent, Object.assign({ key: '', code: '', keyCode: 0, charCode: 0, location: 0, repeat: false, isComposing: false }, keysHeld));
  const ErrorEvent = kind('ErrorEvent', Event, { message: '', filename: '', lineno: 0, colno: 0, error: null });
  const MessageEvent = kind('MessageEvent', Event, { data: null, origin: '', lastEventId: '', source: null, ports: [] });
  const SubmitEvent = kind('SubmitEvent', Event, { submitter: null });
  const ProgressEvent = kind('ProgressEvent', Event, { lengthComputable: false, loaded: 0, total: 0 });
  const PopStateEvent = kind('PopStateEvent', Event, { state: null });
  const HashChangeEvent = kind('HashChangeEvent', Event, { oldURL: '', newURL: '' });
  kind('WheelEvent', MouseEvent, { deltaX: 0, deltaY: 0, deltaZ: 0, deltaMode: 0 });
  kind('DragEvent', MouseEvent, { dataTransfer: null });
  kind('TouchEvent', UIEvent, Object.assign({ touches: [], targetTouches: [], changedTouches: [] }, keysHeld));
  kind('ClipboardEvent', Event, { clipboardData: null });
  kind('CompositionEvent', UIEvent, { data: '' });
  kind('TransitionEvent', Event, { propertyName: '', elapsedTime: 0, pseudoElement: '' });
  kind('AnimationEvent', Event, { animationName: '', elapsedTime: 0, pseudoElement: '' });
  kind('CloseEvent', Event, { wasClean: false, code: 1006, reason: '' });
  kind('StorageEvent', Event, { key: null, oldValue: null, newValue: null, url: '', storageArea: null });
  kind('PageTransitionEvent', Event, { persisted: false });
  kind('PromiseRejectionEvent', Event, { promise: null, reason: null });
  kind('BeforeUnloadEvent', Event, {});
  kind('ToggleEvent', Event, { oldState: '', newState: '' });
  kind('FormDataEvent', Event, { formData: null });

  // Runs the listeners of one step of an event's way.
  function invoke(node, event, capture) {
    Reflect.set(event, "currentTarget", node);
    if (!capture) {
      let handler = node['on' + event.type];
      if (handler === undefined || handler === null) {
        handler = node instanceof Element ? node.getAttribute('on' + event.type) : null;
        if (handler !== null) {
          try { handler = new Function('event', handler); } catch (e) { report(e); handler = null; }
        }
      }
      if (typeof handler === 'function') {
        const wrong = event.type === 'error';
        try {
          // The window's own hears of errors in pieces.
          if (wrong && node === window && event instanceof ErrorEvent) { if (handler.call(node, event.message, event.filename || pageURL, event.lineno || 0, event.colno || 0, event.error) === true) event.preventDefault(); }
          else if (handler.call(node, event) === false) event.preventDefault();
        } catch (e) { if (wrong) report(e); else uncaught(e); }
      }
    }
    const list = node._on && node._on[event.type];
    if (!list) return;
    for (const l of list.slice()) {
      if (event._halt) return;
      if (l.capture !== capture || l.gone) continue;
      if (l.once) node.removeEventListener(event.type, l.fn, l.capture);
      event._passive = l.passive;
      try {
        if (typeof l.fn === 'function') l.fn.call(node, event); else l.fn.handleEvent(event);
      } catch (e) { if (event.type !== 'error') uncaught(e); else report(e); }
      event._passive = false;
    }
  }

  class EventTarget {
    addEventListener(type, fn, options) {
      if (!fn) return;
      const o = typeof options === 'object' && options ? options : { capture: !!options };
      if (o.signal && o.signal.aborted) return;
      if (!has(this, '_on')) Object.defineProperty(this, '_on', { value: Object.create(null), configurable: true });
      const list = this._on[type] || (this._on[type] = []);
      const capture = !!o.capture;
      if (list.some(l => l.fn === fn && l.capture === capture)) return;
      list.push({ fn, capture, once: !!o.once, passive: !!o.passive });
      if (o.signal) o.signal.addEventListener('abort', () => this.removeEventListener(type, fn, capture));
      if (CLICKS.has(type) && this instanceof Node) touch(this);
    }
    removeEventListener(type, fn, options) {
      const list = this._on && this._on[type];
      const capture = !!(typeof options === 'object' && options ? options.capture : options);
      if (list) this._on[type] = list.filter(l => !(l.fn === fn && l.capture === capture && (l.gone = true)));
    }
    dispatchEvent(event) {
      event._stop = event._halt = false;
      // From the target up to the window; who listens outside a shadow root
      // sees its host as the target.
      const path = [];
      let target = this;
      for (let n = this; n;) {
        path.push({ node: n, target });
        if (n instanceof ShadowRoot) {
          if (!event.composed) break;
          n = target = n.host;
        } else if (n === document) n = event.type === 'load' ? null : window;
        else n = n instanceof Node ? n.assignedRoot || n.parentNode : n._up || null;
      }
      event._path = path;
      event.target = this;
      for (let i = path.length - 1; i >= 0 && !event._stop; i--) {
        event.target = path[i].target; event.eventPhase = i ? 1 : 2;
        invoke(path[i].node, event, true);
      }
      for (let i = 0; i < path.length && !event._stop; i++) {
        if (i && !event.bubbles && path[i].target !== path[i].node) continue;
        event.target = path[i].target; event.eventPhase = path[i].target === path[i].node ? 2 : 3;
        invoke(path[i].node, event, false);
      }
      event.target = path[path.length - 1].target;
      event.eventPhase = 0; Reflect.set(event, "currentTarget", null);
      return !event.defaultPrevented;
    }
  }
  const CLICKS = new Set(words('click mousedown mouseup pointerdown pointerup touchstart touchend'));

  // ---- Observers of changes ----

  const watchers = new Set();
  let delivering = false;
  function record(node, type, more) {
    if (!watchers.size) return;
    for (const w of watchers) {
      for (const [target, o] of w.targets) {
        if (target !== node && !(o.subtree && target.contains(node))) continue;
        if (type === 'childList' ? !o.childList : type === 'attributes'
          ? !(o.attributes || (o.attributes === undefined && (o.attributeFilter || o.attributeOldValue))) || (o.attributeFilter && !o.attributeFilter.includes(more.attributeName))
          : !(o.characterData || o.characterDataOldValue)) continue;
        w.records.push(Object.assign({ type, target: node, addedNodes: [], removedNodes: [], previousSibling: null, nextSibling: null, attributeName: null, attributeNamespace: null, oldValue: null }, more));
        break;
      }
    }
    if (!delivering) {
      delivering = true;
      Promise.resolve().then(() => {
        delivering = false;
        for (const w of [...watchers]) {
          if (!w.records.length) continue;
          try { w.fn(w.takeRecords(), w); } catch (e) { uncaught(e); }
        }
      });
    }
  }
  class MutationObserver {
    constructor(fn) { this.fn = fn; this.targets = new Map(); this.records = []; }
    observe(node, options) { this.targets.set(node, options || {}); watchers.add(this); }
    disconnect() { this.targets.clear(); this.records = []; watchers.delete(this); }
    takeRecords() { return this.records.splice(0); }
  }

  // ---- Nodes ----

  // What changed since Point last had the page.
  let changed = new Set();
  // Of these the look of an element hangs, not what is in it: they are told alone.
  const LIGHT = /^(style|class|hidden|aria-.*|data-(?!jc|film|full|shadow|scope|action).*)$/;
  // The shadow roots whose slots may now show something else: these are told.
  let shadows = false, slotting = null;
  function slotted(root) {
    if (!slotting) {
      slotting = new Set();
      Promise.resolve().then(() => {
        const roots = slotting;
        slotting = null;
        for (const r of roots) for (const s of gather(r, e => e.localName === 'slot')) {
          const has = s.assignedNodes(), had = s._had || NONE;
          if (has.length === had.length && has.every((n, i) => n === had[i])) continue;
          s._had = has;
          s.dispatchEvent(new Event('slotchange', { bubbles: true }));
        }
      });
    }
    slotting.add(root);
  }
  // Nodes came into this one or left it.
  function reslot(node, nodes) {
    if (node.shadow) slotted(node.shadow);
    if (!nodes.some(n => n instanceof Element && (n.localName === 'slot' || gather(n, e => e.localName === 'slot', true).length))) return;
    const root = node.getRootNode();
    if (root instanceof ShadowRoot) slotted(root);
  }
  let tints = new Map();           // element -> the names of its new attributes
  function tint(node, name) {
    if (name === 'slot' && node.parentNode) {
      if (node.parentNode.shadow) slotted(node.parentNode.shadow);
      return touch(node.parentNode);
    }
    if (name === 'name' && shadows && node.localName === 'slot') {
      const root = node.getRootNode();
      if (root instanceof ShadowRoot) slotted(root);
    }
    if (!LIGHT.test(name) || node._ns || !sent.has(node._id) || changed.size >= 400) return touch(node);
    dirty = true;
    const names = tints.get(node);
    if (names) names.add(name); else tints.set(node, new Set([name]));
  }
  function touch(node) { dirty = true; if (changed.size < 400) changed.add(node); }

  const list = a => { a.item = i => a[i] || null; return a; };
  const named = a => { a.namedItem = n => a.find(e => e.id === n || e.getAttribute('name') === n) || null; return list(a); };

  class Node extends EventTarget {
    constructor() {
      super();
      this.parentNode = null; this.childNodes = NONE;
    }
    get parentElement() { return this.parentNode instanceof Element ? this.parentNode : null; }
    get firstChild() { return this.childNodes[0] || null; }
    get lastChild() { return this.childNodes[this.childNodes.length - 1] || null; }
    get nextSibling() { return this._sibling(1); }
    get previousSibling() { return this._sibling(-1); }
    get nextElementSibling() { let n = this.nextSibling; while (n && !(n instanceof Element)) n = n.nextSibling; return n; }
    get previousElementSibling() { let n = this.previousSibling; while (n && !(n instanceof Element)) n = n.previousSibling; return n; }
    // Where it is among its siblings: near where it was the last time.
    get _index() {
      const all = this.parentNode.childNodes;
      const at = this._at;
      if (all[at] === this) return at;
      if (all[at + 1] === this) return (this._at = at + 1);
      return (this._at = all.indexOf(this));
    }
    _sibling(d) {
      if (!this.parentNode) return null;
      const n = this.parentNode.childNodes[this._index + d];
      if (n) n._at = this._at + d;
      return n || null;
    }
    get children() { return named(this.childNodes.filter(n => n instanceof Element)); }
    get childElementCount() { return this.children.length; }
    get firstElementChild() { return this.childNodes.find(n => n instanceof Element) || null; }
    get lastElementChild() { const c = this.children; return c[c.length - 1] || null; }
    get ownerDocument() { return this instanceof Document ? null : this._doc || document; }
    get isConnected() { return this.getRootNode({ composed: true }) === document; }
    get baseURI() { return baseURL || pageURL; }
    get namespaceURI() { return this._ns || (this instanceof Element ? HTML_NS : null); }
    getRootNode(o) {
      let n = this;
      for (;;) {
        if (n.parentNode) n = n.parentNode;
        else if (o && o.composed && n instanceof ShadowRoot) n = n.host;
        else return n;
      }
    }
    _adopt(nodes) {
      const out = [];
      for (let n of nodes) {
        if (!(n instanceof Node)) n = new Text(String(n));
        if (n === this || n.contains(this)) throw new DOMException('The new child contains the parent', 'HierarchyRequestError');
        if (n instanceof Fragment && !(n instanceof ShadowRoot)) {
          const kids = n.childNodes;
          n.childNodes = NONE;
          for (const k of kids) { k.parentNode = this; out.push(k); }
          continue;
        }
        if (n.parentNode) n.parentNode.removeChild(n);
        n.parentNode = this;
        out.push(n);
      }
      return out;
    }
    _insert(ref, nodes) {
      const fresh = this._adopt(nodes);
      if (!fresh.length) return;
      if (this.childNodes === NONE) this.childNodes = list([]);
      const at = ref && ref.parentNode === this ? ref._index : this.childNodes.length;
      if (at === this.childNodes.length && fresh.length < 1000) this.childNodes.push(...fresh);
      else this.childNodes.splice(at, 0, ...fresh);
      for (let i = 0; i < fresh.length; i++) fresh[i]._at = at + i;
      const sel = selection._r;
      if (sel) { if (sel._sc === this && sel._so > at) sel._so += fresh.length; if (sel._ec === this && sel._eo > at) sel._eo += fresh.length; }
      touch(this);
      if (shadows) reslot(this, fresh);
      record(this, 'childList', { addedNodes: fresh, previousSibling: this.childNodes[at - 1] || null, nextSibling: ref || null });
      if ((definitions.size || this._scripts || fresh.some(n => n instanceof Element)) && this.isConnected) for (const n of fresh) arrived(n);
    }
    appendChild(n) { this._insert(null, [n]); return n; }
    append(...nodes) { this._insert(null, nodes); }
    prepend(...nodes) { this._insert(this.firstChild, nodes); }
    insertBefore(n, ref) {
      if (ref && ref.parentNode !== this) throw new DOMException('The node before which the new node is to be inserted is not a child of this node', 'NotFoundError');
      if (ref === n) return n;
      this._insert(ref, [n]);
      return n;
    }
    removeChild(n) {
      if (!n || n.parentNode !== this) throw new DOMException('The node to be removed is not a child of this node', 'NotFoundError');
      const i = n._index;
      const live = definitions.size && n.isConnected;
      const sel = selection._r;
      if (sel) {
        if (n.contains(sel._sc)) { sel._sc = this; sel._so = i; } else if (sel._sc === this && sel._so > i) sel._so--;
        if (n.contains(sel._ec)) { sel._ec = this; sel._eo = i; } else if (sel._ec === this && sel._eo > i) sel._eo--;
      }
      this.childNodes.splice(i, 1);
      n.parentNode = null;
      touch(this);
      if (shadows) reslot(this, [n]);
      record(this, 'childList', { removedNodes: [n], previousSibling: this.childNodes[i - 1] || null, nextSibling: this.childNodes[i] || null });
      if (live) departed(n);
      return n;
    }
    replaceChild(fresh, old) { if (fresh !== old) { this.insertBefore(fresh, old); this.removeChild(old); } return old; }
    replaceChildren(...nodes) {
      const old = this.childNodes;
      const live = definitions.size && this.isConnected;
      this.childNodes = NONE;
      const sel = selection._r;
      if (sel && this.contains(sel._sc) && (this !== sel._sc || this !== sel._ec)) { sel._sc = sel._ec = this; sel._so = sel._eo = 0; }
      for (const n of old) n.parentNode = null;
      if (old.length) { touch(this); if (shadows) reslot(this, old); record(this, 'childList', { removedNodes: old.slice() }); }
      if (live) old.forEach(departed);
      this._insert(null, nodes);
    }
    remove() { if (this.parentNode) this.parentNode.removeChild(this); }
    before(...nodes) { if (this.parentNode) this.parentNode._insert(this, nodes); }
    after(...nodes) { if (this.parentNode) this.parentNode._insert(this.nextSibling, nodes); }
    replaceWith(...nodes) {
      const up = this.parentNode;
      if (!up) return;
      const next = this.nextSibling;
      this.remove();
      up._insert(next, nodes);
    }
    contains(n) { while (n) { if (n === this) return true; n = n.parentNode; } return false; }
    hasChildNodes() { return this.childNodes.length > 0; }
    isSameNode(n) { return n === this; }
    isEqualNode(n) { return !!n && serialize(this) === serialize(n); }
    compareDocumentPosition(other) {
      if (other === this) return 0;
      const up = n => { const l = []; for (; n; n = n.parentNode) l.unshift(n); return l; };
      const a = up(this), b = up(other);
      if (a[0] !== b[0]) return 1 | 32 | 2;
      let i = 0;
      while (a[i] && a[i] === b[i]) i++;
      if (!a[i]) return 16 | 4;
      if (!b[i]) return 8 | 2;
      return a[i]._index < b[i]._index ? 4 : 2;
    }
    normalize() {
      for (const n of this.childNodes.slice()) {
        if (!(n instanceof Text)) { n.normalize(); continue; }
        const before = n.previousSibling;
        if (n.data === '') n.remove();
        else if (before instanceof Text) { before.data += n.data; n.remove(); }
      }
    }
    get textContent() { let s = ''; for (const n of this.childNodes) if (!(n instanceof Comment)) s += n.textContent; return s; }
    set textContent(v) {
      const text = v === null || v === undefined ? '' : String(v);
      this.replaceChildren(...(text === '' ? [] : [new Text(text)]));
    }
    get nodeValue() { return null; }
    set nodeValue(v) { }
    querySelector(s) { return select(this, s, true)[0] || null; }
    querySelectorAll(s) { return select(this, s, false); }
    getElementsByTagName(t) { return t === '*' ? select(this, '*', false) : gather(this, e => e.localName === t.toLowerCase()); }
    getElementsByTagNameNS(_, t) { return this.getElementsByTagName(t); }
    getElementsByClassName(c) { const all = c.trim().split(/\s+/); return gather(this, e => { const l = classes(e); return all.every(x => l.includes(x)); }); }
    cloneNode(deep) {
      const copy = this._copy();
      if (deep && this.childNodes.length) {
        copy.childNodes = list(this.childNodes.map((n, i) => { const c = n.cloneNode(true); c.parentNode = copy; c._at = i; return c; }));
      }
      return copy;
    }
    _copy() { return new Fragment(); }
  }
  // The children of a node without any: most of them.
  const NONE = Object.freeze(list([]));
  const TYPES = { ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, CDATA_SECTION_NODE: 4, PROCESSING_INSTRUCTION_NODE: 7, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_TYPE_NODE: 10, DOCUMENT_FRAGMENT_NODE: 11, DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4, DOCUMENT_POSITION_CONTAINS: 8, DOCUMENT_POSITION_CONTAINED_BY: 16 };
  Object.assign(Node, TYPES); Object.assign(Node.prototype, TYPES);

  class CharacterData extends Node {
    constructor(data) { super(); this._data = data === undefined ? '' : String(data); }
    get data() { return this._data; }
    set data(v) {
      v = v === null ? '' : String(v);
      if (v === this._data) return;
      const oldValue = this._data;
      this._data = v;
      if (this.nodeType === 3) touch(this.parentNode || this);
      record(this, 'characterData', { oldValue });
    }
    get length() { return this._data.length; }
    get textContent() { return this._data; }
    set textContent(v) { this.data = v; }
    get nodeValue() { return this._data; }
    set nodeValue(v) { this.data = v; }
    appendData(s) { this.data += s; }
    deleteData(at, n) { this.replaceData(at, n, ''); }
    insertData(at, s) { this.replaceData(at, 0, s); }
    replaceData(at, n, s) { this.data = this._data.slice(0, at) + s + this._data.slice(at + n); }
    substringData(at, n) { return this._data.slice(at, at + n); }
  }
  class Text extends CharacterData {
    get nodeType() { return 3; }
    get nodeName() { return '#text'; }
    get wholeText() { return this._data; }
    splitText(at) { const rest = new Text(this._data.slice(at)); this.data = this._data.slice(0, at); if (this.parentNode) this.after(rest); return rest; }
    _copy() { return new Text(this._data); }
  }
  class Comment extends CharacterData {
    get nodeType() { return 8; }
    get nodeName() { return '#comment'; }
    _copy() { return new Comment(this._data); }
  }
  class Fragment extends Node {
    get nodeType() { return 11; }
    get nodeName() { return '#document-fragment'; }
    getElementById(id) { return gather(this, e => e.attrs.id === id, true)[0] || null; }
  }
  class ShadowRoot extends Fragment {
    get innerHTML() { return this.childNodes.map(serialize).join(''); }
    set innerHTML(html) { this.replaceChildren(...parseHTML(String(html))); }
    get activeElement() { return document._focus && this.contains(document._focus) ? document._focus : null; }
    get styleSheets() { return list([]); }
    get adoptedStyleSheets() { return this._sheets || (this._sheets = []); }
    set adoptedStyleSheets(v) { this._sheets = [...v]; touch(this.host); }
  }

  // ---- Styles in script ----

  const camel = s => s.replace(/-([a-z])/g, (_, c) => c.toUpperCase());
  const dashed = s => s.startsWith('--') ? s : s === 'cssFloat' ? 'float' : s.replace(/[A-Z]/g, c => '-' + c.toLowerCase()).replace(/^(webkit|moz|ms)-/, '-$1-');

  class CSSStyleDeclaration {}
  function declarations(text) {
    const map = new Map();
    for (const part of splitTop(text || '', ';')) {
      const i = part.indexOf(':');
      if (i > 0) { const k = part.slice(0, i).trim(); map.set(k.startsWith('--') ? k : k.toLowerCase(), part.slice(i + 1).trim()); }
    }
    return map;
  }
  function styleOf(get, set) {
    let text = null, map = null;
    const read = () => { const t = get() || ''; if (t !== text) { text = t; map = declarations(t); } return map; };
    const write = () => { text = [...map].map(([k, v]) => k + ': ' + v + ';').join(' '); set(text); };
    const put = (k, v) => {
      read();
      v = v === null || v === undefined ? '' : String(v).trim();
      if (v === '' ? map.delete(k) : map.get(k) !== v && map.set(k, v)) write();
    };
    const api = {
      setProperty(k, v, important) { put(k, v === null || v === '' ? '' : v + (important === 'important' ? ' !important' : '')); },
      removeProperty(k) { const old = this.getPropertyValue(k); put(k, ''); return old; },
      getPropertyValue(k) { const v = (read().get(k) || '').replace(/\s*!important$/, ''); return k.startsWith('--') || !v.includes('.') || v.includes('url(') ? v : v.replace(/(^|[\s,(+-])\.(?=\d)/g, '$10.'); },
      getPropertyPriority(k) { return /!important$/.test(read().get(k) || '') ? 'important' : ''; },
      item: i => [...read().keys()][i] || '',
      parentRule: null,
      [Symbol.iterator]: () => read().keys(),
    };
    return new Proxy(Object.setPrototypeOf(api, CSSStyleDeclaration.prototype), {
      get(t, k) {
        if (k in t || typeof k === 'symbol') return t[k];
        if (k === 'cssText') return get() || '';
        if (k === 'length') return read().size;
        if (/^\d+$/.test(k)) return api.item(+k);
        return api.getPropertyValue(dashed(k));
      },
      set(t, k, v) { if (k === 'cssText') set(String(v)); else put(dashed(String(k)), v); return true; },
      has: (t, k) => k in t || (typeof k === 'string' && /^[a-zA-Z-]+$/.test(k)),
    });
  }
  class CSSRule {}
  class CSSStyleRule extends CSSRule {}
  class CSSGroupingRule extends CSSRule {}
  class CSSMediaRule extends CSSGroupingRule {}
  class CSSSupportsRule extends CSSGroupingRule {}
  class CSSKeyframesRule extends CSSRule {}
  class CSSFontFaceRule extends CSSRule {}
  class CSSImportRule extends CSSRule {}
  class CSSStyleSheet {
    constructor() { this.cssRules = []; this.disabled = false; this.media = list([]); this._owner = null; }
    get rules() { return this.cssRules; }
    get ownerNode() { return this._owner; }
    _set(text) { this.cssRules = splitRules(text).map(cssText => rule(cssText, this)); this._changed(); }
    _changed() { this._text = null; dirty = true; changed.add(document); }
    get text() { return this._text === null || this._text === undefined ? (this._text = this.cssRules.map(r => r.cssText).join('\n')) : this._text; }
    insertRule(text, at) { this.cssRules.splice(at === undefined ? 0 : at, 0, rule(String(text), this)); this._changed(); return at || 0; }
    addRule(selector, style, at) { return this.insertRule(selector + '{' + style + '}', at === undefined ? this.cssRules.length : at); }
    deleteRule(at) { this.cssRules.splice(at, 1); this._changed(); }
    removeRule(at) { this.deleteRule(at); }
    replaceSync(text) { this._set(String(text)); }
    replace(text) { this._set(String(text)); return Promise.resolve(this); }
  }
  function rule(cssText, parentStyleSheet) {
    const at = cssText.indexOf('{');
    const r = ({ cssText, parentStyleSheet, parentRule: null, type: cssText[0] === '@' ? (/^@media/.test(cssText) ? 4 : /^@(-webkit-)?keyframes/.test(cssText) ? 7 : 5) : 1, selectorText: at < 0 ? '' : cssText.slice(0, at).trim() });
    Object.setPrototypeOf(r, (r.type === 1 ? CSSStyleRule : r.type === 4 ? CSSMediaRule : r.type === 7 ? CSSKeyframesRule : CSSRule).prototype);
    if (r.type === 1) {
      let body = cssText.slice(at + 1, cssText.lastIndexOf('}'));
      r.style = styleOf(() => body, v => { body = v; r.cssText = r.selectorText + '{' + v + '}'; parentStyleSheet._changed(); });
    } else r.cssRules = at < 0 ? [] : splitRules(cssText.slice(at + 1, cssText.lastIndexOf('}'))).map(t => rule(t, parentStyleSheet));
    return r;
  }
  function splitRules(text) {
    const out = [];
    text = text.replace(/\/\*[\s\S]*?\*\//g, '');
    let depth = 0, last = 0, quote = '';
    for (let i = 0; i < text.length; i++) {
      const c = text[i];
      if (c === '\\') { i++; continue; }
      if (quote) { if (c === quote) quote = ''; continue; }
      if (c === '"' || c === "'") quote = c;
      else if (c === '{') depth++;
      else if ((c === '}' && --depth <= 0) || (c === ';' && depth === 0)) {
        depth = 0;
        const one = text.slice(last, i + 1).trim();
        if (one) out.push(one);
        last = i + 1;
      }
    }
    return out;
  }

  // ---- Elements ----

  const HTML_NS = 'http://www.w3.org/1999/xhtml', SVG_NS = 'http://www.w3.org/2000/svg';
  const classes = e => { const c = e.attrs.class; return c ? c.split(/\s+/).filter(Boolean) : []; };
  // A custom element taking its class: its constructor returns the element
  // that is already in the page.
  let upgrading = null;
  const definitions = new Map();   // tag -> { ctor, observed }
  const tagOf = new Map();         // its class -> tag

  class Element extends Node {
    constructor(tag) {
      super();
      if (upgrading && typeof tag !== 'string') { const e = upgrading; upgrading = null; return e; }
      if (typeof tag !== 'string') tag = tagOf.get(new.target);
      if (tag === undefined) throw new TypeError('Illegal constructor');
      this.localName = tag; this.attrs = {}; this._id = ++nodeCount;
    }
    get nodeType() { return 1; }
    get tagName() { return this._ns ? this.localName : this.localName.toUpperCase(); }
    get nodeName() { return this.tagName; }
    get prefix() { return null; }
    _name(n) { n = String(n); return this._ns ? n : n.toLowerCase(); }
    getAttribute(n) { n = this._name(n); return has(this.attrs, n) ? this.attrs[n] : null; }
    getAttributeNS(_, n) { return this.getAttribute(n); }
    setAttribute(n, v) {
      n = this._name(n); v = String(v);
      if (!n || /[\s>\/=]/.test(n)) throw new DOMException("'" + n + "' is not a valid attribute name", 'InvalidCharacterError');
      const oldValue = has(this.attrs, n) ? this.attrs[n] : null;
      if (oldValue !== v) { this.attrs[n] = v; tint(this, n); }
      this._changed(n, oldValue, v);
    }
    _changed(n, oldValue, v) {
      record(this, 'attributes', { attributeName: n, oldValue });
      const d = this._def;
      if (d && d.observed.includes(n) && this.attributeChangedCallback) {
        try { this.attributeChangedCallback(n, oldValue, v, null); } catch (e) { uncaught(e); }
      }
    }
    setAttributeNS(_, n, v) { this.setAttribute(n, v); }
    hasAttribute(n) { return has(this.attrs, this._name(n)); }
    hasAttributeNS(_, n) { return this.hasAttribute(n); }
    hasAttributes() { return keysOf(this.attrs).length > 0; }
    removeAttribute(n) {
      n = this._name(n);
      if (!has(this.attrs, n)) return;
      const oldValue = this.attrs[n];
      delete this.attrs[n]; tint(this, n);
      this._changed(n, oldValue, null);
    }
    removeAttributeNS(_, n) { this.removeAttribute(n); }
    toggleAttribute(n, force) {
      const on = force === undefined ? !this.hasAttribute(n) : !!force;
      if (on) { if (!this.hasAttribute(n)) this.setAttribute(n, ''); } else this.removeAttribute(n);
      return on;
    }
    getAttributeNames() { return keysOf(this.attrs); }
    getAttributeNode(n) { n = this._name(n); return has(this.attrs, n) ? this.attributes.find(a => a.name === n) : null; }
    setAttributeNode(a) { this.setAttribute(a.name, a.value); return null; }
    get attributes() {
      const el = this;
      const a = keysOf(this.attrs).map(name => ({
        name, localName: name, nodeName: name, nodeType: 2, namespaceURI: null, specified: true, ownerElement: el,
        get value() { return el.attrs[name]; }, set value(v) { el.setAttribute(name, v); },
        get nodeValue() { return el.attrs[name]; }, set nodeValue(v) { el.setAttribute(name, v); },
      }));
      a.getNamedItem = n => a.find(x => x.name === n) || null;
      a.removeNamedItem = n => el.removeAttribute(n);
      a.setNamedItem = x => el.setAttribute(x.name, x.value);
      return list(a);
    }
    get id() { return this.attrs.id || ''; }
    set id(v) { this.setAttribute('id', v); }
    get className() { return this.attrs.class || ''; }
    set className(v) { this.setAttribute('class', v); }
    get classList() { return this._classes || (this._classes = new DOMTokenList(this, 'class')); }
    set classList(v) { this.className = v; }
    get slot() { return this.attrs.slot || ''; }
    set slot(v) { this.setAttribute('slot', v); }
    get part() { return new DOMTokenList(this, 'part'); }
    matches(s) { return matchesList(this, parseSelector(s), this); }
    closest(s) {
      const l = parseSelector(s);
      for (let n = this; n instanceof Element; n = n.parentNode) if (matchesList(n, l, this)) return n;
      return null;
    }
    get innerHTML() { const from = this.localName === 'template' ? this.content : this; return from.childNodes.map(n => RAW.has(this.localName) && n instanceof Text ? n.data : serialize(n)).join(''); }
    set innerHTML(html) {
      const to = this.localName === 'template' ? this.content : this;
      if (RAW.has(this.localName)) to.textContent = html;
      else to.replaceChildren(...parseHTML(String(html === null ? '' : html), this));
    }
    get outerHTML() { return serialize(this); }
    set outerHTML(html) { this.replaceWith(...parseHTML(String(html), this.parentNode)); }
    getHTML() { return this.innerHTML; }
    setHTMLUnsafe(html) { this.innerHTML = html; }
    insertAdjacentHTML(where, html) { this._adjacent(where, parseHTML(String(html), this)); }
    insertAdjacentElement(where, el) { this._adjacent(where, [el]); return el; }
    insertAdjacentText(where, text) { this._adjacent(where, [new Text(String(text))]); }
    _adjacent(where, nodes) {
      where = where.toLowerCase();
      if (where === 'beforebegin') this.before(...nodes);
      else if (where === 'afterbegin') this.prepend(...nodes);
      else if (where === 'beforeend') this.append(...nodes);
      else this.after(...nodes);
    }
    attachShadow(o) {
      if (this.shadow) throw new DOMException('Shadow root cannot be created on a host which already hosts a shadow tree', 'NotSupportedError');
      const root = new ShadowRoot();
      root.host = this; root.mode = o && o.mode || 'open';
      this.shadow = root;
      shadows = true;
      touch(this);
      return root;
    }
    get shadowRoot() { return this.shadow && this.shadow.mode === 'open' ? this.shadow : null; }
    get assignedSlot() { const r = this.parentNode && this.parentNode.shadow; return r && r.mode === 'open' ? slotOf(this) : null; }
    // Where it is in the page: x, y, width, height.
    _box() {
      const got = this.isConnected ? ask(5, this._id) : '';
      if (got) return got.split(',').map(Number);
      if (got === '') return [0, 0, 0, 0];
      const tag = this.localName;
      if (tag === 'html' || tag === 'body') return [0, 0, view.width, view.height];
      const w = parseFloat(this.attrs.width), h = parseFloat(this.attrs.height);
      return (tag === 'canvas' || tag === 'img') && w >= 0 && h >= 0 ? [0, 0, w, h] : [0, 0, 0, 0];
    }
    // Its borders from the top, how large what is in it is, how much it
    // scrolled, what it hangs from.
    _inner() { const got = this.isConnected && ask(7, this._id); return got ? got.split(',').map(Number) : [0, 0, 0, 0, 0, 0, 0, 0, 0]; }
    getBoundingClientRect() { const [x, y, w, h] = this._box(); return new DOMRect(x - (view.left || 0), y - (view.scroll || 0), w, h); }
    getClientRects() { const r = this.getBoundingClientRect(); return list(r.width || r.height ? [r] : []); }
    checkVisibility() { return this.isConnected; }
    scrollIntoView(how) {
      if (!this.isConnected) return;
      const o = how === false ? { block: 'end' } : how && typeof how === 'object' ? how : {}, block = o.block || 'start', inline = o.inline || 'nearest';
      // How far to go so that a-b is seen in c-d.
      const by = (k, a, b, c, d) => k === 'start' ? a - c : k === 'end' ? b - d : k === 'center' ? (a + b - c - d) / 2 : a < c && b > d ? 0 : a < c === b - a < d - c ? a - c : b > d || a < c ? b - d : 0;
      for (let p = this.parentElement; p; p = p.parentElement) {
        if (rootOf(p)) continue;
        const k = p._inner(), wide = k[4] > within(p, 0) + 0.5, tall = k[5] > within(p, 1) + 0.5;
        if (!wide && !tall || !/auto|scroll|hidden/.test(getComputedStyle(p).overflow)) continue;
        const r = this.getBoundingClientRect(), q = p.getBoundingClientRect(), x = q.left + k[3], y = q.top + k[0];
        scrollElement(p, p.scrollLeft + (wide ? by(inline, r.left, r.right, x, x + within(p, 0)) : 0), p.scrollTop + (tall ? by(block, r.top, r.bottom, y, y + within(p, 1)) : 0));
      }
      const r = this.getBoundingClientRect(), m = k => parseFloat(getComputedStyle(this).getPropertyValue(k)) || 0;
      window.scrollTo((view.left || 0) + by(inline, r.left, r.right, 0, view.width), (view.scroll || 0) + by(block, r.top - m('scroll-margin-top'), r.bottom + m('scroll-margin-bottom'), 0, view.height));
    }
    scrollTo(x, y) { const o = typeof x === 'object' && x ? x : { left: x, top: y }; scrollElement(this, o.left, o.top); }
    scroll(x, y) { this.scrollTo(x, y); }
    scrollBy(x, y) { const o = typeof x === 'object' && x ? x : { left: x, top: y }; scrollElement(this, this.scrollLeft + (+o.left || 0), this.scrollTop + (+o.top || 0)); }
    setPointerCapture() { }
    releasePointerCapture() { }
    hasPointerCapture() { return false; }
    requestFullscreen() { return enterFull(this); }
    webkitRequestFullscreen() { enterFull(this); }
    animate(frames, options) {
      const a = new Animation(new KeyframeEffect(this, frames, options));
      if (options && typeof options === 'object' && options.id) a.id = options.id;
      a.play();
      return a;
    }
    getAnimations(o) { return [...moving].filter(a => { const t = a.effect && a.effect.target; return t === this || (o && o.subtree && t && this.contains(t)); }); }
    _copy() {
      const copy = make(this.localName, this._ns);
      Object.assign(copy.attrs, this.attrs);
      if (this._content) { copy._content = this._content.cloneNode(true); }
      if (this._value !== undefined) copy._value = this._value;
      if (this._checked !== undefined) copy._checked = this._checked;
      return copy;
    }
  }
  // Animations made by scripts: here is their time, the page shows them.
  const moving = new Set(), acting = [];
  let animated = 0;
  const WAYS = ['normal', 'reverse', 'alternate', 'alternate-reverse'], FILLS = ['none', 'backwards', 'forwards', 'both'];
  function keyframes(all) {
    if (!all) return [];
    if (typeof all[Symbol.iterator] !== 'function') {
      const { offset, easing, composite, ...rest } = all, out = [];
      for (const [name, v] of Object.entries(rest)) {
        const vs = Array.isArray(v) ? v : [v];
        vs.forEach((x, i) => {
          const at = Array.isArray(offset) && offset[i] !== undefined ? offset[i] : vs.length === 1 ? 1 : i / (vs.length - 1);
          let f = out.find(f => f.offset === at);
          if (!f) out.push(f = { offset: at, easing: 'linear', composite: 'auto' });
          f[name] = x;
          if (easing) f.easing = Array.isArray(easing) ? easing[i % easing.length] : easing;
        });
      }
      all = out.sort((a, b) => a.offset - b.offset);
    }
    const out = [...all].map(f => Object.assign({ offset: null, easing: 'linear', composite: 'auto' }, f)), n = out.length;
    const at = out.map(f => f.offset === null || f.offset === undefined ? null : +f.offset);
    if (n && at[n - 1] === null) at[n - 1] = 1;
    if (n > 1 && at[0] === null) at[0] = 0;
    for (let i = 1; i < n; i++) if (at[i] === null) {
      let j = i;
      while (at[j] === null) j++;
      const from = at[i - 1], step = (at[j] - from) / (j - i + 1);
      for (let k = i; k < j; k++) at[k] = from + step * (k - i + 1);
    }
    return out.map((f, i) => Object.assign(f, { computedOffset: at[i] }));
  }
  class KeyframeEffect {
    constructor(target, frames, options) {
      if (target instanceof KeyframeEffect) { frames = target._frames; options = target._timing; target = target.target; }
      this.target = target || null; this.pseudoElement = (options && options.pseudoElement) || null; this.composite = (options && options.composite) || 'replace';
      this._timing = { delay: 0, endDelay: 0, fill: 'auto', iterationStart: 0, iterations: 1, duration: 'auto', direction: 'normal', easing: 'linear' };
      this._time(typeof options === 'number' ? { duration: options } : options);
      this._frames = keyframes(frames);
    }
    _time(o) { for (const k in this._timing) if (o && o[k] !== undefined) this._timing[k] = o[k]; if (!(+this._timing.iterations >= 0)) throw new TypeError('iterations must not be negative'); }
    get _last() { return +this._timing.duration || 0; }
    get _end() { const t = this._timing; return Math.max(0, +t.delay + (this._last ? this._last * t.iterations : 0) + +t.endDelay); }
    getKeyframes() { return this._frames.map(f => Object.assign({}, f)); }
    setKeyframes(f) { this._frames = keyframes(f); if (this._of) this._of._show(); }
    getTiming() { return Object.assign({}, this._timing); }
    updateTiming(o) { this._time(o); if (this._of) this._of._show(); }
    getComputedTiming() {
      const t = this.getTiming(), at = this._of ? this._of.currentTime : null, last = this._last;
      if (t.fill === 'auto') t.fill = 'none';
      t.duration = last; t.activeDuration = last ? last * t.iterations : 0; t.endTime = this._end; t.localTime = at;
      const on = at === null ? -1 : at - t.delay, over = on >= t.activeDuration;
      if (at === null || (on < 0 && !/backwards|both/.test(t.fill)) || (over && !/forwards|both/.test(t.fill))) { t.progress = t.currentIteration = null; return t; }
      const turns = last ? Math.min(Math.max(on, 0) / last, t.iterations) : t.iterations;
      let n = Math.floor(turns), p = turns === Infinity ? 1 : turns - n;
      if (over && p === 0 && n > 0) { n--; p = 1; }
      const w = WAYS.indexOf(t.direction), back = w === 1 || (w > 1 && (n % 2 === 1) === (w === 2));
      t.currentIteration = n; t.progress = back ? 1 - p : p;
      return t;
    }
  }
  class Animation extends EventTarget {
    constructor(effect, timeline) {
      super();
      this._n = ++animated; this.id = ''; this._rate = 1; this._start = null; this._held = null; this._over = false; this.replaceState = 'active'; this.onfinish = this.oncancel = this.onremove = null;
      this.timeline = timeline === undefined ? document.timeline : timeline; this._effect = effect || null; if (effect) effect._of = this;
      this.ready = Promise.resolve(this); this._promise();
    }
    get effect() { return this._effect; }
    set effect(e) { this._drop(); this._effect = e; if (e) e._of = this; this._show(); }
    get pending() { return false; }
    _promise() { this.finished = new Promise((yes, no) => { this._yes = yes; this._no = no; }); this.finished.catch(() => { }); this._over = false; }
    get _end() { return this._effect ? this._effect._end : 0; }
    get currentTime() {
      if (this._held !== null) return this._held;
      if (this._start === null) return null;
      const t = (now() - this._start) * this._rate;
      return this._rate > 0 ? Math.min(t, this._end) : Math.max(t, 0);
    }
    set currentTime(t) {
      if (t === null) return;
      t = +t;
      if (this._start === null) this._held = t; else this._start = now() - t / (this._rate || 1);
      if (this._over && t < this._end) this._promise();
      this._show();
    }
    get startTime() { return this._start; }
    set startTime(t) { this._start = t === null ? null : +t; if (t !== null) this._held = null; this._show(); }
    get playbackRate() { return this._rate; }
    set playbackRate(r) { const t = this.currentTime; this._rate = +r; if (this._start !== null && t !== null) this._start = now() - t / (this._rate || 1); this._show(); }
    updatePlaybackRate(r) { this.playbackRate = r; }
    get playState() {
      const t = this.currentTime;
      if (t === null) return 'idle';
      if (this._start === null) return this._over ? 'finished' : 'paused';
      return (this._rate > 0 && t >= this._end) || (this._rate < 0 && t <= 0) ? 'finished' : 'running';
    }
    play() {
      let t = this.currentTime;
      if (this._rate >= 0 && (t === null || t < 0 || t >= this._end)) t = 0;
      else if (this._rate < 0 && (t === null || t <= 0 || t > this._end)) { if (this._end === Infinity) throw new DOMException('It never ends', 'InvalidStateError'); t = this._end; }
      if (this._over) this._promise();
      this._held = null; this._start = now() - t / (this._rate || 1);
      this._show();
    }
    pause() { const t = this.currentTime; this._held = t === null ? 0 : t; this._start = null; this._show(); }
    reverse() { this._rate = -this._rate; const t = this.currentTime; if (this._start !== null && t !== null) this._start = now() - t / this._rate; this.play(); }
    finish() {
      if (!this._rate || (this._rate > 0 && this._end === Infinity)) throw new DOMException('It never ends', 'InvalidStateError');
      const t = this._rate > 0 ? this._end : 0;
      this._held = null; this._start = now() - t / this._rate; this._show();
    }
    cancel() {
      if (this.playState !== 'idle') { this._no(new DOMException('The animation was cancelled', 'AbortError')); this._promise(); timer(() => this._say('cancel'), 0, false, []); }
      this._held = this._start = null; this._drop();
    }
    persist() { this.replaceState = 'persisted'; }
    commitStyles() {
      const e = this._effect, f = e && e.target && e._frames[(this._rate < 0) !== (e._timing.direction === 'reverse') ? 0 : e._frames.length - 1];
      if (f) for (const [k, v] of this._css(f)) e.target.style.setProperty(k, v);
    }
    _css(f) { return Object.entries(f).filter(([k]) => !['offset', 'computedOffset', 'easing', 'composite'].includes(k)).map(([k, v]) => [k === 'cssOffset' ? 'offset' : dashed(k), String(v)]); }
    _say(type) { const e = new Event(type); e.currentTime = this.currentTime; e.timelineTime = now(); this.dispatchEvent(e); }
    _drop() { clearTimer(this._timer); this._timer = 0; moving.delete(this); const e = this._effect; if (this._shown && e && e.target) acting.push({ id: e.target._id, n: this._n, stop: true }); this._shown = false; }
    _show() {
      clearTimer(this._timer); this._timer = 0;
      const e = this._effect, t = this.currentTime;
      if (t === null) return this._drop();
      if (!e) return;
      const o = e._timing, back = this._rate < 0, rate = Math.abs(this._rate) || 1, state = this.playState, held = state === 'paused' || !this._rate;
      const fill = Math.max(0, FILLS.indexOf(o.fill)), done = state === 'finished';
      const keeps = !done || (back ? fill & 1 : fill & 2);
      if (!keeps) this._drop();
      else {
        moving.add(this);
        if (e.target && !e.pseudoElement) {
          let way = Math.max(0, WAYS.indexOf(o.direction)), at = t, delay = +o.delay, f = fill;
          if (back) {
            // Backwards is the same from its other end.
            const even = way > 1 && o.iterations % 2 === 0;
            way = even ? way : way ^ 1; at = e._end - t; delay = +o.endDelay; f = (fill & 1) << 1 | fill >> 1;
          }
          acting.push({ id: e.target._id, n: this._n, frames: e._frames.map(k => [k.computedOffset, this._css(k).map(([k, v]) => k + ':' + v).join(';'), k.easing || 'linear']), last: e._last / rate, delay: delay / rate, count: o.iterations === Infinity ? -1 : +o.iterations, way, fill: f, ease: o.easing || 'linear', at: at / rate, held });
          this._shown = true;
        }
      }
      if (done) { if (!this._over) this._finish(); }
      else if (!held) { const left = (back ? t : this._end - t) / rate; if (left < 2e9) this._timer = timer(() => { this._timer = 0; this._show(); }, Math.max(0, left) + 1, false, []); }
    }
    _finish() { this._over = true; this._yes(this); timer(() => this._say('finish'), 0, false, []); }
  }
  const offset = (e, i) => { const b = e._box(), p = e.offsetParent; if (!p) return b[i]; const q = p._box(); return p.localName === 'body' ? b[i] : b[i] - q[i] - p._inner()[i ? 0 : 3]; };
  const within = (e, i) => { if (rootOf(e)) return e.localName === 'html' ? (i ? view.height : view.width) : e._box()[2 + i]; const b = e._box(), k = e._inner(); return b[2 + i] - (i ? k[0] + k[2] : k[1] + k[3]); };
  for (const [n, get] of [['offsetWidth', e => e._box()[2]], ['offsetHeight', e => e._box()[3]], ['clientWidth', e => within(e, 0)], ['clientHeight', e => within(e, 1)], ['offsetTop', e => offset(e, 1)], ['offsetLeft', e => offset(e, 0)],
    ['scrollWidth', e => Math.max(within(e, 0), e._inner()[4])], ['scrollHeight', e => rootOf(e) ? Math.max(view.height, document.documentElement._box()[3]) : Math.max(within(e, 1), e._inner()[5])], ['clientTop', e => e._inner()[0]], ['clientLeft', e => e._inner()[3]]])
    Object.defineProperty(Element.prototype, n, { get() { return Math.round(get(this)); }, set() { }, configurable: true, enumerable: true });
  const rootOf = el => el.localName === 'html' || el.localName === 'body';
  function scrollElement(el, x, y) {
    if (rootOf(el)) return window.scrollTo(x, y);
    const at = tops.get(el._id) || [0, 0];
    const k = (+x > 0 || +y > 0) && el.isConnected ? el._inner() : null, most = i => k && k[4 + i] ? Math.max(0, k[4 + i] - within(el, i)) : Infinity;
    const to = [x === undefined ? at[0] : Math.min(most(0), Math.max(0, +x || 0)), y === undefined ? at[1] : Math.min(most(1), Math.max(0, +y || 0))];
    if (to[0] === at[0] && to[1] === at[1]) return;
    tops.set(el._id, to);
    goes(el._id, to[0], to[1], 1);
  }
  // The page, or an element, is scrolled now; Point shows it and the page
  // hears of it later.
  const goers = new Set();
  function goes(id, x, y, plain) {
    const i = scrolls.findIndex(s => s[0] === id && s.length > 3 === !!plain);
    if (i >= 0) scrolls.splice(i, 1);
    scrolls.push(plain ? [id, x, y, 1] : [id, x, y]);
    if (id && !plain) return;
    ask(22, id + ' ' + x + ' ' + y);
    if (!goers.size) timer(() => { const all = [...goers]; goers.clear(); all.forEach(tellScroll); }, 0, false, []);
    goers.add(id);
  }
  function tellScroll(id) {
    const el = id ? byId.get(id) : document;
    if (el) el.dispatchEvent(new Event('scroll', { bubbles: !id }));
    watch();
    clearTimer(ended);
    ended = timer(() => { if (el) el.dispatchEvent(new Event('scrollend', { bubbles: !id })); }, 120, false, []);
  }
  let ended = 0;
  for (const [n, i] of [['scrollLeft', 0], ['scrollTop', 1]])
    Object.defineProperty(Element.prototype, n, {
      get() { return rootOf(this) ? (i ? view.scroll : view.left) || 0 : (tops.get(this._id) || [0, 0])[i]; },
      set(v) { if (i) scrollElement(this, undefined, v); else scrollElement(this, v, undefined); }, configurable: true,
    });
  Object.defineProperty(Element.prototype, 'offsetParent', { get() { return this.localName === 'body' || !this.isConnected ? null : byId.get(this._inner()[8]) || null; }, configurable: true });

  class DOMTokenList {
    constructor(el, attr) { this._el = el; this._attr = attr; }
    get _all() { return (this._el.attrs[this._attr] || '').split(/\s+/).filter(Boolean); }
    _save(l) { const v = l.join(' '); if (v !== (this._el.attrs[this._attr] || '') ) this._el.setAttribute(this._attr, v); }
    get length() { return this._all.length; }
    get value() { return this._el.attrs[this._attr] || ''; }
    set value(v) { this._el.setAttribute(this._attr, v); }
    item(i) { return this._all[i] || null; }
    contains(c) { return this._all.includes(String(c)); }
    add(...cs) { const l = this._all, n = l.length; for (const c of cs) { bad(c); if (!l.includes(String(c))) l.push(String(c)); } if (l.length !== n) this._save(l); }
    remove(...cs) { const l = this._all, k = l.filter(c => !cs.includes(c)); if (k.length !== l.length) this._save(k); }
    toggle(c, force) {
      const on = force === undefined ? !this.contains(c) : !!force;
      if (on) this.add(c); else this.remove(c);
      return on;
    }
    replace(a, b) { const l = this._all, i = l.indexOf(a); if (i < 0) return false; l[i] = b; this._save([...new Set(l)]); return true; }
    supports(t) { return ['stylesheet', 'preload', 'modulepreload', 'preconnect', 'dns-prefetch'].includes(t); }
    forEach(f, self) { this._all.forEach((c, i) => f.call(self, c, i, this)); }
    keys() { return this._all.keys(); }
    entries() { return this._all.entries(); }
    values() { return this._all.values(); }
    [Symbol.iterator]() { return this._all.values(); }
    toString() { return this.value; }
  }
  const bad = c => { if (c === '' || /\s/.test(c)) throw new DOMException('The token provided is not valid', 'InvalidCharacterError'); };

  class HTMLElement extends Element {
    get style() { return this._style || (this._style = styleOf(() => this.attrs.style, v => (v ? this.setAttribute('style', v) : this.removeAttribute('style')))); }
    set style(v) { this.setAttribute('style', v); }
    get dataset() {
      if (this._data) return this._data;
      const el = this, name = k => 'data-' + String(k).replace(/[A-Z]/g, c => '-' + c.toLowerCase());
      return (this._data = new Proxy({}, {
        get: (t, k) => typeof k === 'symbol' ? t[k] : has(el.attrs, name(k)) ? el.attrs[name(k)] : t[k],
        set: (_, k, v) => { el.setAttribute(name(k), v); return true; },
        has: (_, k) => has(el.attrs, name(k)),
        deleteProperty: (_, k) => { el.removeAttribute(name(k)); return true; },
        ownKeys: () => keysOf(el.attrs).filter(n => n.startsWith('data-')).map(n => camel(n.slice(5))),
        getOwnPropertyDescriptor: (_, k) => has(el.attrs, name(k)) ? { value: el.attrs[name(k)], enumerable: true, configurable: true, writable: true } : undefined,
      }));
    }
    get innerText() { const got = this.isConnected ? ask(9, this._id) : null; return got === null ? this.textContent : got; }
    set innerText(v) { this.textContent = v; }
    get outerText() { return this.textContent; }
    get isContentEditable() { return !!hostOf(this); }
    get hidden() { return this.hasAttribute('hidden'); }
    set hidden(v) { this.toggleAttribute('hidden', !!v); }
    get tabIndex() { const t = this.attrs.tabindex; return t !== undefined ? parseInt(t) || 0 : /^(a|button|input|select|textarea)$/.test(this.localName) ? 0 : -1; }
    set tabIndex(v) { this.setAttribute('tabindex', v); }
    click() { activate(this); }
    focus() { focus(this); }
    blur() { if (document._focus === this) focus(null); }
    showPopover() { this.setAttribute('data-popover-open', ''); }
    hidePopover() { this.removeAttribute('data-popover-open'); }
    togglePopover() { this.toggleAttribute('data-popover-open'); }
    attachInternals() { return { setFormValue() { }, setValidity() { }, checkValidity: () => true, reportValidity: () => true, states: new Set(), shadowRoot: this.shadow, form: null, labels: [] }; }
  }
  class SVGElement extends Element {
    get className() { return { baseVal: this.attrs.class || '', animVal: this.attrs.class || '' }; }
    set className(v) { this.setAttribute('class', v); }
    get ownerSVGElement() { let n = this.parentNode; while (n && n.localName !== 'svg') n = n.parentNode; return n; }
    get viewBox() { const v = (this.attrs.viewBox || '0 0 0 0').split(/[\s,]+/).map(Number); return { baseVal: { x: v[0], y: v[1], width: v[2], height: v[3] } }; }
    getBBox() { const b = this._box(); return new DOMRect(b[0], b[1], b[2], b[3]); }
    getTotalLength() { return 100; }
    getPointAtLength() { return { x: 0, y: 0 }; }
    getComputedTextLength() { return this.textContent.length * 7; }
    getScreenCTM() { return { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0, inverse() { return this; } }; }
    createSVGPoint() { return { x: 0, y: 0, matrixTransform() { return this; } }; }
  }
  for (const n of ['style', 'dataset', 'tabIndex', 'focus', 'blur', 'click']) Object.defineProperty(SVGElement.prototype, n, Object.getOwnPropertyDescriptor(HTMLElement.prototype, n));

  // Properties that show an attribute: as text, as an address, as a flag, as
  // a number.
  const text = (p, attr, fallback) => ({ [p]: { get() { const v = this.attrs[attr]; return v === undefined ? fallback || '' : v; }, set(v) { this.setAttribute(attr, v); }, configurable: true, enumerable: true } });
  const link = p => ({ [p]: { get() { const v = this.attrs[p]; return v === undefined ? '' : resolve(v.trim()); }, set(v) { this.setAttribute(p, v); }, configurable: true, enumerable: true } });
  const flag = (p, attr) => ({ [p]: { get() { return this.hasAttribute(attr || p); }, set(v) { this.toggleAttribute(attr || p, !!v); }, configurable: true, enumerable: true } });
  const number = (p, fallback) => ({ [p]: { get() { const v = parseInt(this.attrs[p.toLowerCase()]); return isNaN(v) ? fallback || 0 : v; }, set(v) { this.setAttribute(p, v); }, configurable: true, enumerable: true } });
  const props = (c, ...all) => { for (const p of all) Object.defineProperties(c.prototype, p); };
  props(HTMLElement, text('title', 'title'), text('lang', 'lang'), text('dir', 'dir'), text('accessKey', 'accesskey'), text('contentEditable', 'contenteditable', 'inherit'), text('role', 'role'), flag('draggable'), flag('inert'), flag('autofocus'), text('nonce', 'nonce'), text('ariaLabel', 'aria-label'), text('ariaHidden', 'aria-hidden'), text('ariaExpanded', 'aria-expanded'));

  const CLASS = {};                // tag -> class
  const interfaces = {};
  function tag(name, tags, parent, body) {
    const c = body || { [name]: class extends (parent || HTMLElement) { } }[name];
    interfaces[name] = c;
    for (const t of words(tags)) CLASS[t] = c;
    return c;
  }
  const names = { Div: 'div', Span: 'span', Paragraph: 'p', Heading: 'h1 h2 h3 h4 h5 h6', UList: 'ul', OList: 'ol', LI: 'li', DList: 'dl', BR: 'br', HR: 'hr', Pre: 'pre', Quote: 'blockquote q', Body: 'body', Html: 'html', Head: 'head', Title: 'title', Meta: 'meta', Base: 'base', Table: 'table', TableRow: 'tr', TableCell: 'td th', TableSection: 'thead tbody tfoot', TableCaption: 'caption', TableCol: 'col colgroup', Legend: 'legend', Data: 'data', Time: 'time', Picture: 'picture', Map: 'map', Area: 'area', Param: 'param', Object: 'object', Menu: 'menu', Mod: 'ins del', Directory: 'dir', Font: 'font', Unknown: '' };
  for (const n in names) tag('HTML' + n + 'Element', names[n]);
  const C = n => interfaces['HTML' + n + 'Element'];
  props(C('Meta'), text('name', 'name'), text('content', 'content'), text('httpEquiv', 'http-equiv'));
  props(C('Base'), link('href'));
  props(C('TableCell'), number('colSpan', 1), number('rowSpan', 1));
  props(C('LI'), number('value'));
  props(C('Time'), text('dateTime', 'datetime'));
  props(C('Data'), text('value', 'value'));
  Object.defineProperties(C('Title').prototype, { text: { get() { return this.textContent; }, set(v) { this.textContent = v; }, configurable: true } });
  Object.defineProperties(C('Table').prototype, {
    tBodies: { get() { return named(this.childNodes.filter(n => n.localName === 'tbody')); } }, rows: { get() { return gather(this, e => e.localName === 'tr'); } },
    tHead: { get() { return this.childNodes.find(n => n.localName === 'thead') || null; } },
    insertRow: { value(i) { const r = make('tr'), b = this.tBodies[0] || this.appendChild(make('tbody')); b.insertBefore(r, i >= 0 ? b.children[i] || null : null); return r; } },
  });
  Object.defineProperties(C('TableRow').prototype, {
    cells: { get() { return named(this.childNodes.filter(n => n.localName === 'td' || n.localName === 'th')); } },
    insertCell: { value(i) { const c = make('td'); this.insertBefore(c, i >= 0 ? this.cells[i] || null : null); return c; } },
  });

  class HTMLAnchorElement extends HTMLElement {
    get href() { const v = this.attrs.href; return v === undefined ? '' : resolve(v.trim()); }
    set href(v) { this.setAttribute('href', v); }
    get relList() { return new DOMTokenList(this, 'rel'); }
    get text() { return this.textContent; }
    toString() { return this.href; }
  }
  for (const p of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin'])
    Object.defineProperty(HTMLAnchorElement.prototype, p, { get() { return this.attrs.href === undefined ? '' : parseURL(this.href)[p]; }, set(v) { try { const u = new URL(this.href); u[p] = v; this.href = u.href; } catch (_) { } }, configurable: true });
  tag('HTMLAnchorElement', 'a', null, HTMLAnchorElement);
  props(HTMLAnchorElement, text('target', 'target'), text('rel', 'rel'), text('download', 'download'), text('hreflang', 'hreflang'), text('type', 'type'));

  // ---- Pictures: which one an `img` shows, and when it has come ----

  const pictures = new Map();      // address -> [width, height, whether its pixels may be read]; 0 wide when there is none
  const awaited = new Map();       // address -> the elements that wait for it
  // The address of `srcset` that suits, with how many pixels it has for one.
  function ofSet(set, sizes) {
    const all = [...String(set).matchAll(/([^\s,]\S*[^\s,]|[^\s,])(?:\s+(\d*\.?\d+)([wx]))?\s*(?:,|$)/g)].map(m => ({ url: m[1], n: m[2] ? +m[2] : 1, w: m[3] === 'w' }));
    if (!all.length) return null;
    if (all.some(c => c.w)) {
      let room = view.width;
      for (const one of String(sizes || '').split(/,(?![^(]*\))/)) {
        const m = /^\s*(.*?)\s*((?:calc|min|max|clamp)\(.*\)|\S+)\s*$/.exec(one);
        if (!m || m[1] && !mediaMatches(m[1])) continue;
        const v = roomOf(m[2]);
        if (v > 0) { room = v; break; }
      }
      for (const c of all) if (c.w) c.n /= room;
    }
    all.sort((a, b) => a.n - b.n);
    const dense = window.devicePixelRatio || 1;
    return all.find(c => c.n >= dense) || all[all.length - 1];
  }
  // A length of `sizes`, in pixels.
  function roomOf(s) {
    const sum = s.replace(/calc/g, '').replace(/(\d*\.?\d+)([a-z%]+)/gi, (_, n, u) => pixels(n + u)).replace(/\b(min|max)\(/g, 'Math.$1(').replace(/clamp\(([^,]+),([^,]+),([^)]+)\)/g, 'Math.max($1,Math.min($2,$3))');
    if (!/^(?:[\d\s.+\-*\/(),]|Math\.(?:min|max))+$/.test(sum)) return 0;
    try { return +Function('return ' + sum)() || 0; } catch (_) { return 0; }
  }
  const SHOWN = /^image\/(png|jpe?g|gif|webp|svg\+xml|bmp|x-icon)$/i;

  class HTMLImageElement extends HTMLElement {
    // The address it shows, with its density.
    _pick() {
      const up = this.parentNode;
      let c = null;
      if (up instanceof Element && up.localName === 'picture') {
        for (const s of up.childNodes) {
          if (s === this) break;
          if (!(s instanceof Element) || s.localName !== 'source' || !s.attrs.srcset || s.attrs.media && !mediaMatches(s.attrs.media) || s.attrs.type && !SHOWN.test(s.attrs.type.trim())) continue;
          if (c = ofSet(s.attrs.srcset, s.attrs.sizes)) break;
        }
      }
      if (!c && this.attrs.srcset) c = ofSet(this.attrs.srcset, this.attrs.sizes);
      const src = c ? c.url : (this.attrs.src || '').trim();
      return [src && resolve(src), c && c.n || 1];
    }
    // Its address is another, or was given again.
    _load(again) {
      const [url, dense] = this._pick(), had = this._pic;
      if (had && !again && had.url === url) { had.dense = dense; return; }
      if (had && had.url && awaited.has(had.url)) awaited.get(had.url).delete(this);
      const pic = this._pic = { url, dense, done: !url, ok: false };
      if (!url) { if (this.attrs.src !== undefined) later(this, 'error'); return; }
      if (!pictures.has(url) && blobs.has(url)) blobPicture(url);
      if (pictures.has(url)) { timer(() => { if (this._pic === pic) this._come(); }, 0, false, []); return; }
      if (awaited.has(url)) awaited.get(url).add(this); else awaited.set(url, new Set([this]));
      errands.push({ img: url, lazy: this.attrs.loading === 'lazy' && this.isConnected });
    }
    _come() {
      const p = this._pic, got = pictures.get(p.url);
      p.done = true; p.ok = !!got[0] && (this.attrs.crossorigin === undefined || got[2]);
      const all = this._decoding; this._decoding = null;
      if (all) for (const [yes, no] of all) p.ok ? yes() : no(new DOMException('The source image cannot be decoded.', 'EncodingError'));
      this.dispatchEvent(new Event(p.ok ? 'load' : 'error'));
    }
    _changed(n, a, b) {
      super._changed(n, a, b);
      if (n === 'src') this._load(true); else if (n === 'srcset' || n === 'sizes') this._load();
    }
    _natural(i) {
      const p = this._pic, got = p && p.ok && pictures.get(p.url);
      return got ? Math.round(got[i] / p.dense) : 0;
    }
    get complete() { if (!this._pic) this._load(); return this._pic.done; }
    get naturalWidth() { return this._natural(0); }
    get naturalHeight() { return this._natural(1); }
    get currentSrc() { return this._pic ? this._pic.url : ''; }
    get src() { const v = this.attrs.src; return v === undefined ? '' : resolve(v.trim()); }
    set src(v) { this.setAttribute('src', v); }
    get width() { return this.isConnected && Math.round(this._box()[2]) || parseInt(this.attrs.width) || this._natural(0); }
    set width(v) { this.setAttribute('width', v); }
    get height() { return this.isConnected && Math.round(this._box()[3]) || parseInt(this.attrs.height) || this._natural(1); }
    set height(v) { this.setAttribute('height', v); }
    get x() { return Math.round(this._box()[0]); }
    get y() { return Math.round(this._box()[1]); }
    decode() {
      if (!this._pic) this._load();
      return new Promise((yes, no) => {
        if (!this._pic.done) (this._decoding = this._decoding || []).push([yes, no]);
        else if (this._pic.ok) yes(); else no(new DOMException('The source image cannot be decoded.', 'EncodingError'));
      });
    }
    _copy() { const c = super._copy(); if (c.attrs.src || c.attrs.srcset) c._load(); return c; }
    _dump(attrs) {
      this._load();
      const p = this._pic;
      if (p.url) attrs.src = p.url;
      if (p.dense !== 1) attrs['data-density'] = String(p.dense);
      delete attrs.srcset; delete attrs.sizes;
    }
  }
  tag('HTMLImageElement', 'img', null, HTMLImageElement);
  props(HTMLImageElement, text('alt', 'alt'), text('srcset', 'srcset'), text('sizes', 'sizes'), text('loading', 'loading', 'eager'), text('decoding', 'decoding', 'auto'), text('fetchPriority', 'fetchpriority', 'auto'), text('referrerPolicy', 'referrerpolicy'), text('name', 'name'), text('useMap', 'usemap'), flag('isMap', 'ismap'));
  Object.defineProperty(HTMLImageElement.prototype, 'crossOrigin', { get() { const v = this.attrs.crossorigin; return v === undefined ? null : /^use-credentials$/i.test(v) ? 'use-credentials' : 'anonymous'; }, set(v) { if (v === null) this.removeAttribute('crossorigin'); else this.setAttribute('crossorigin', v); }, configurable: true, enumerable: true });
  function pictured(url, w, h, open) {
    pictures.set(url, [w, h, open]);
    const all = awaited.get(url);
    awaited.delete(url);
    if (all) for (const e of all) if (e._pic && e._pic.url === url) e._come();
  }
  function blobPicture(url) {
    const b = blobs.get(url), got = b instanceof Blob && host(21, url, b._held.bytes);
    pictures.set(url, got ? [...plainText(got).split(' ').map(Number), true] : [0, 0, true]);
  }
  const later = (el, type) => timer(() => el.dispatchEvent(new Event(type)), 1, false, []);

  class HTMLScriptElement extends HTMLElement {
    get text() { return this.textContent; }
    set text(v) { this.textContent = v; }
    get async() { return this.hasAttribute('async') || !this._parsed; }
    set async(v) { this.toggleAttribute('async', !!v); }
    static supports(t) { return t === 'classic' || t === 'module' || t === 'importmap'; }
  }
  tag('HTMLScriptElement', 'script', null, HTMLScriptElement);
  props(HTMLScriptElement, link('src'), text('type', 'type'), flag('defer'), flag('noModule', 'nomodule'), text('charset', 'charset'), text('crossOrigin', 'crossorigin'), text('integrity', 'integrity'), text('referrerPolicy', 'referrerpolicy'));

  class HTMLLinkElement extends HTMLElement {
    get relList() { return new DOMTokenList(this, 'rel'); }
    get sheet() { return this.rel === 'stylesheet' ? this._sheet || (this._sheet = new CSSStyleSheet()) : null; }
  }
  tag('HTMLLinkElement', 'link', null, HTMLLinkElement);
  props(HTMLLinkElement, link('href'), text('rel', 'rel'), text('as', 'as'), text('media', 'media'), text('type', 'type'), text('crossOrigin', 'crossorigin'), text('integrity', 'integrity'), flag('disabled'), text('referrerPolicy', 'referrerpolicy'), text('sizes', 'sizes'));

  class HTMLStyleElement extends HTMLElement {
    get sheet() {
      if (!(this.getRootNode({ composed: true }) instanceof Document)) return null;
      const source = this.textContent;
      if (!this._sheet) { this._sheet = new CSSStyleSheet(); this._sheet._owner = this; this._source = null; }
      if (this._source !== source) { this._source = source; this._sheet.cssRules = splitRules(source).map(t => rule(t, this._sheet)); this._sheet._text = source; }
      return this._sheet;
    }
    get styleSheet() { return undefined; }
  }
  tag('HTMLStyleElement', 'style', null, HTMLStyleElement);
  props(HTMLStyleElement, text('media', 'media'), text('type', 'type'));

  class HTMLTemplateElement extends HTMLElement {
    get content() { return this._content || (this._content = new Fragment()); }
  }
  tag('HTMLTemplateElement', 'template', null, HTMLTemplateElement);
  // The slot that shows a child of an element with a shadow root.
  const slotOf = n => { const name = n.attrs && n.attrs.slot || ''; return gather(n.parentNode.shadow, e => e.localName === 'slot' && (e.attrs.name || '') === name, true)[0] || null; };
  class HTMLSlotElement extends HTMLElement {
    assignedNodes() {
      const root = this.getRootNode();
      if (!(root instanceof ShadowRoot)) return [];
      const name = this.attrs.name || '';
      return root.host.childNodes.filter(n => (n instanceof Element ? n.attrs.slot || '' : n instanceof Text ? '' : null) === name);
    }
    assignedElements() { return this.assignedNodes().filter(n => n instanceof Element); }
  }
  tag('HTMLSlotElement', 'slot', null, HTMLSlotElement);
  props(HTMLSlotElement, text('name', 'name'));
  class HTMLDetailsElement extends HTMLElement {}
  tag('HTMLDetailsElement', 'details', null, HTMLDetailsElement);
  props(HTMLDetailsElement, flag('open'));
  class HTMLDialogElement extends HTMLElement {
    show() { this.open = true; }
    showModal() { this.open = true; }
    close(v) { if (!this.open) return; if (v !== undefined) this.returnValue = v; this.open = false; later(this, 'close'); }
  }
  tag('HTMLDialogElement', 'dialog', null, HTMLDialogElement);
  props(HTMLDialogElement, flag('open'));

  // ---- Forms ----

  const isControl = e => /^(input|select|textarea|button|output|fieldset)$/.test(e.localName);
  class Control extends HTMLElement {
    get form() { const id = this.attrs.form; return id ? document.getElementById(id) : this.closest('form'); }
    get labels() { return gather(document, e => e.localName === 'label' && e.control === this); }
    get willValidate() { return !this.disabled; }
    get validity() {
      const v = this._error ? { customError: true } : {};
      const s = this.value;
      if (this.required && (this.type === 'checkbox' ? !this.checked : s === '')) v.valueMissing = true;
      if (s && this.type === 'email' && !/^[^\s@]+@[^\s@]+$/.test(s)) v.typeMismatch = true;
      if (s && this.attrs.pattern) { try { if (!new RegExp('^(?:' + this.attrs.pattern + ')$', 'u').test(s)) v.patternMismatch = true; } catch (_) { } }
      v.valid = !keysOf(v).length;
      return Object.assign({ badInput: false, customError: false, patternMismatch: false, rangeOverflow: false, rangeUnderflow: false, stepMismatch: false, tooLong: false, tooShort: false, typeMismatch: false, valueMissing: false }, v);
    }
    get validationMessage() { return this._error || (this.validity.valid ? '' : 'Please check this field.'); }
    setCustomValidity(s) { this._error = String(s); }
    checkValidity() { const ok = this.validity.valid; if (!ok) this.dispatchEvent(new Event('invalid', { cancelable: true })); return ok; }
    reportValidity() { return this.checkValidity(); }
    select() { }
    setSelectionRange(a, b) { this._range = [a, b]; }
    setRangeText(s) { this.value += s; }
    get selectionStart() { return this._range ? this._range[0] : this.value.length; }
    set selectionStart(v) { this._range = [v, this.selectionEnd]; }
    get selectionEnd() { return this._range ? this._range[1] : this.value.length; }
    set selectionEnd(v) { this._range = [this.selectionStart, v]; }
  }
  props(Control, text('name', 'name'), flag('disabled'), flag('required'), flag('readOnly', 'readonly'), text('placeholder', 'placeholder'), text('autocomplete', 'autocomplete'), text('pattern', 'pattern'), text('min', 'min'), text('max', 'max'), text('step', 'step'), text('inputMode', 'inputmode'), text('formAction', 'formaction'), text('formMethod', 'formmethod'), text('enterKeyHint', 'enterkeyhint'), number('maxLength', -1), number('minLength', -1), number('size', 20));
  let choosing = null, chooser = null; // the field a file is wanted for, and being chosen for
  let chosen = [];
  class HTMLInputElement extends Control {
    get type() { return (this.attrs.type || 'text').toLowerCase(); }
    set type(v) { this.setAttribute('type', v); }
    get value() {
      if (this.type === 'file') return this._files && this._files[0] ? 'C:\\fakepath\\' + this._files[0].name : '';
      if (this._value !== undefined) return this._value;
      const v = this.attrs.value;
      if (v !== undefined) return v;
      switch (this.type) {
        case 'checkbox': case 'radio': return 'on';
        case 'color': return '#000000';
        case 'range': { const a = parseFloat(this.attrs.min) || 0, b = parseFloat(this.attrs.max); return String((a + (b >= a ? b : 100)) / 2); }
      }
      return '';
    }
    set value(v) {
      v = v === null || v === undefined ? '' : String(v);
      if (this.type === 'file') { if (v === '') { this._files = null; touch(this); } return; }
      if (/^(checkbox|radio|submit|button|reset|hidden|image)$/.test(this.type)) { this.setAttribute('value', v); return; }
      if (this._value !== v) { this._value = v; touch(this); }
    }
    get checked() { return this._checked !== undefined ? this._checked : this.hasAttribute('checked'); }
    set checked(v) {
      v = !!v;
      if (v && this.type === 'radio') for (const r of siblingsOf(this)) if (r !== this && r.checked) { r._checked = false; touch(r); }
      if (this.checked !== v || this._checked === undefined) { this._checked = v; touch(this); }
    }
    get valueAsNumber() { return parseFloat(this.value); }
    set valueAsNumber(v) { this.value = v; }
    get valueAsDate() { return this.value ? new Date(this.value) : null; }
    get files() { return this.type === 'file' ? this._files || (this._files = list([])) : null; }
    set files(v) { this._files = list([...v]); this._value = undefined; touch(this); }
    get list() { return this.attrs.list ? document.getElementById(this.attrs.list) : null; }
    showPicker() { if (this.type === 'file') choosing = this; }
    stepUp(n) { this.value = (parseFloat(this.value) || 0) + (n || 1); }
    stepDown(n) { this.value = (parseFloat(this.value) || 0) - (n || 1); }
  }
  tag('HTMLInputElement', 'input', null, HTMLInputElement);
  props(HTMLInputElement, text('defaultValue', 'value'), flag('defaultChecked', 'checked'), flag('multiple'), text('accept', 'accept'), text('alt', 'alt'), link('src'));
  const siblingsOf = r => gather(r.form || document, e => e instanceof HTMLInputElement && e.type === 'radio' && e.name === r.name);
  class HTMLTextAreaElement extends Control {
    get type() { return 'textarea'; }
    get value() { return this._value !== undefined ? this._value : this.textContent; }
    set value(v) { v = v === null || v === undefined ? '' : String(v); if (this._value !== v) { this._value = v; touch(this); } }
    get defaultValue() { return this.textContent; }
    set defaultValue(v) { this.textContent = v; }
    get textLength() { return this.value.length; }
  }
  tag('HTMLTextAreaElement', 'textarea', null, HTMLTextAreaElement);
  props(HTMLTextAreaElement, number('rows', 2), number('cols', 20));
  class HTMLSelectElement extends Control {
    get type() { return this.multiple ? 'select-multiple' : 'select-one'; }
    get options() { const o = gather(this, e => e.localName === 'option'); o.add = x => this.add(x); return o; }
    get length() { return this.options.length; }
    get selectedOptions() { return named(this.options.filter(o => o.selected)); }
    get selectedIndex() { return this.options.findIndex(o => o.selected); }
    set selectedIndex(i) { this.options.forEach((o, n) => { o._selected = n === i; }); touch(this); }
    get value() { const o = this.options.find(x => x.selected); return o ? o.value : ''; }
    set value(v) { const o = this.options; this.selectedIndex = o.findIndex(x => x.value === String(v)); }
    add(o, before) { this.insertBefore(o, before instanceof Node ? before : this.options[before] || null); }
    item(i) { return this.options[i] || null; }
  }
  tag('HTMLSelectElement', 'select', null, HTMLSelectElement);
  props(HTMLSelectElement, flag('multiple'));
  class HTMLOptionElement extends HTMLElement {
    get select() { return this.closest('select'); }
    get value() { return this.attrs.value !== undefined ? this.attrs.value : this.text; }
    set value(v) { this.setAttribute('value', v); }
    get text() { return this.textContent.trim().replace(/\s+/g, ' '); }
    set text(v) { this.textContent = v; }
    get label() { return this.attrs.label || this.text; }
    get index() { const s = this.select; return s ? s.options.indexOf(this) : 0; }
    get selected() {
      if (this._selected !== undefined) return this._selected;
      const s = this.select;
      if (!s || s.multiple) return this.hasAttribute('selected');
      const all = s.options;
      if (all.some(o => o._selected)) return false;
      const marked = all.filter(o => o.hasAttribute('selected'));
      return (marked.length ? marked[marked.length - 1] : all.find(o => !o.disabled)) === this;
    }
    set selected(v) {
      const s = this.select;
      if (v && s && !s.multiple) for (const o of s.options) o._selected = false;
      this._selected = !!v;
      touch(s || this);
    }
  }
  tag('HTMLOptionElement', 'option', null, HTMLOptionElement);
  props(HTMLOptionElement, flag('disabled'), flag('defaultSelected', 'selected'));
  tag('HTMLOptGroupElement', 'optgroup'); tag('HTMLDataListElement', 'datalist');
  class HTMLButtonElement extends Control {
    get type() { const t = (this.attrs.type || '').toLowerCase(); return t === 'button' || t === 'reset' ? t : 'submit'; }
    set type(v) { this.setAttribute('type', v); }
  }
  tag('HTMLButtonElement', 'button', null, HTMLButtonElement);
  props(HTMLButtonElement, text('value', 'value'));
  tag('HTMLFieldSetElement', 'fieldset', Control);
  tag('HTMLOutputElement', 'output', Control);
  Object.defineProperty(interfaces.HTMLOutputElement.prototype, 'value', { get() { return this.textContent; }, set(v) { this.textContent = v; }, configurable: true });
  class HTMLLabelElement extends HTMLElement {
    get control() { return this.attrs.for ? document.getElementById(this.attrs.for) : gather(this, isControl, true)[0] || null; }
    get form() { return this.closest('form'); }
  }
  tag('HTMLLabelElement', 'label', null, HTMLLabelElement);
  props(HTMLLabelElement, text('htmlFor', 'for'));
  class HTMLFormElement extends HTMLElement {
    get elements() { return named(gather(document.contains(this) ? document : this, e => isControl(e) && e.form === this)); }
    get length() { return this.elements.length; }
    get action() { return resolve(this.attrs.action || ''); }
    set action(v) { this.setAttribute('action', v); }
    get method() { return (this.attrs.method || 'get').toLowerCase(); }
    set method(v) { this.setAttribute('method', v); }
    checkValidity() { return this.elements.every(e => e.checkValidity()); }
    reportValidity() { return this.checkValidity(); }
    reset() {
      if (!this.dispatchEvent(new Event('reset', { bubbles: true, cancelable: true }))) return;
      for (const e of this.elements) { e._value = e._checked = undefined; if (e.options) for (const o of e.options) o._selected = undefined; touch(e); }
    }
    requestSubmit(by) {
      if (!this.hasAttribute('novalidate') && !this.checkValidity()) return;
      if (this.dispatchEvent(new SubmitEvent('submit', { bubbles: true, cancelable: true, submitter: by || null }))) this._send(by);
    }
    submit() { this._send(null); }
    _send(by) {
      const full = new FormData(this, by);
      const data = new URLSearchParams([...full].map(([k, v]) => [k, typeof v === 'string' ? v : v.name || ''])).toString();
      const how = String(by && by.attrs.formenctype || this.attrs.enctype || '').toLowerCase();
      const to = by && by.attrs.formaction ? resolve(by.attrs.formaction) : this.action;
      if (this.method === 'dialog') { const d = this.closest('dialog'); if (d) d.close(by && by.value); }
      else if ((by && by.attrs.formmethod || this.method).toLowerCase() === 'post') {
        if (how === 'multipart/form-data') { const [h, type] = bodyOf(full); bodies.set(0, h.bytes); post = [to, null, type]; } else post = [to, data];
      }
      else aim(to.split('#')[0].split('?')[0] + '?' + data, by && by.attrs.formtarget || this.target);
    }
  }
  tag('HTMLFormElement', 'form', null, HTMLFormElement);
  props(HTMLFormElement, text('name', 'name'), text('target', 'target'), text('enctype', 'enctype'), flag('noValidate', 'novalidate'), text('autocomplete', 'autocomplete'), text('acceptCharset', 'accept-charset'));
  tag('HTMLProgressElement', 'progress'); tag('HTMLMeterElement', 'meter');
  for (const n of ['Progress', 'Meter']) Object.defineProperties(C(n).prototype, { value: { get() { return parseFloat(this.attrs.value) || 0; }, set(v) { this.setAttribute('value', v); }, configurable: true }, max: { get() { return parseFloat(this.attrs.max) || 1; }, set(v) { this.setAttribute('max', v); }, configurable: true } });

  // ---- Pages inside the page: each is one of its own, that Point runs ----

  const framesAll = new Set(), frameDo = [], mails = []; // what Point is to do, and the letters
  const aimed = new Map();         // the frames in the page, by number
  const ups = [];                  // addresses for the page above
  let letterNo = 0;
  const ports = new Map();         // the ends of channels whose other end is in another page
  const denied = () => { throw new DOMException('Blocked a frame from accessing a page of another site', 'SecurityError'); };
  // A value as text, and back: what JSON has no word for is marked with $.
  const bin = b => { let s = ''; for (let i = 0; i < b.length; i += 8192) s += String.fromCharCode(...b.subarray(i, i + 8192)); return btoa(s); };
  const unbin = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
  const VIEWS = { Uint8Array, Int8Array, Uint8ClampedArray, Uint16Array, Int16Array, Uint32Array, Int32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array, DataView };
  function packed(v, to, deep) {
    deep = deep || 0;
    const no = () => { throw new DOMException('The object could not be cloned', 'DataCloneError'); };
    const go = x => packed(x, to, deep + 1);
    if (deep > 200) no();
    switch (typeof v) {
      case 'undefined': return { $: 'u' };
      case 'bigint': return { $: 'n', v: String(v) };
      case 'number': return Number.isFinite(v) ? v : { $: 'f', v: String(v) };
      case 'string': case 'boolean': return v;
      case 'function': case 'symbol': return no();
    }
    if (v === null) return v;
    if (Array.isArray(v)) return listOf(v, go);
    if (v instanceof Date) return { $: 'd', v: +v };
    if (v instanceof RegExp) return { $: 'r', v: v.source, f: v.flags };
    if (v instanceof ArrayBuffer) return { $: 'b', v: bin(new Uint8Array(v)) };
    if (ArrayBuffer.isView(v)) return { $: 'v', k: v.constructor.name, v: bin(new Uint8Array(v.buffer, v.byteOffset, v.byteLength)) };
    if (v instanceof Map) return { $: 'm', v: [...v].map(([a, b]) => [go(a), go(b)]) };
    if (v instanceof Set) return { $: 's', v: [...v].map(go) };
    if (v instanceof Error) return { $: 'e', k: v.name, v: v.message };
    if (v instanceof Blob) return { $: 'B', k: v.type, n: v.name, v: bin(v._held.bytes) };
    if (v instanceof MessagePort) {
      if (to === undefined) return no();
      if (!v._pass) { v._pass = Math.random().toString(36).slice(2) + ++letterNo; const o = v._other; if (o) { o._far = [to, v._pass]; ports.set(v._pass, o); } }
      return { $: 'p', v: v._pass };
    }
    if (v instanceof Node || v === window) return no();
    const o = Object.fromEntries(keysOf(v).map(k => [k, go(v[k])]));
    return '$' in o ? { $: 'o', v: Object.entries(o) } : o;
  }
  function unpacked(v, from, got) {
    if (v === null || typeof v !== 'object') return v;
    const go = x => unpacked(x, from, got);
    if (Array.isArray(v)) return v.map(go);
    switch (v.$) {
      case undefined: for (const k in v) v[k] = go(v[k]); return v;
      case 'u': return undefined;
      case 'n': return BigInt(v.v);
      case 'f': return Number(v.v);
      case 'd': return new Date(v.v);
      case 'r': return new RegExp(v.v, v.f);
      case 'b': return unbin(v.v).buffer;
      case 'v': return new (VIEWS[v.k] || Uint8Array)(unbin(v.v).buffer);
      case 'm': return new Map(v.v.map(([a, b]) => [go(a), go(b)]));
      case 's': return new Set(v.v.map(go));
      case 'e': return Object.assign(new (window[v.k] && window[v.k].prototype instanceof Error ? window[v.k] : Error)(v.v), {});
      case 'B': return v.n === undefined ? new Blob([unbin(v.v)], { type: v.k }) : new File([unbin(v.v)], v.n, { type: v.k });
      case 'p': { let p = ports.get(v.v); if (!p) { p = new MessagePort(); p._far = [from, v.v]; ports.set(v.v, p); } if (got) got.push(p); return p; }
      default: return Object.fromEntries(v.v.map(([k, x]) => [k, go(x)]));
    }
  }
  const mailTo = (to, data, where, port, passed) => mails.push({ to, at: where, port, data: toText([packed(data, to), (passed || []).filter(p => p instanceof MessagePort).map(p => packed(p, to))]) });
  // The window of a page Point runs elsewhere.
  function farWindow(to, more) {
    const w = {
      postMessage(data, where, passed) {
        if (where && typeof where === 'object' && !Array.isArray(where)) { passed = where.transfer; where = where.targetOrigin; }
        where = where === undefined || where === '/' ? pageOrigin() : String(where);
        mailTo(to, data, where === '*' ? where : parseURL(resolve(where)).origin, undefined, passed);
      },
      closed: false, length: 0, focus() { }, blur() { }, close() { }, toString: () => '[object Window]', then: undefined,
    };
    w.window = w.self = w.frames = w;
    return Object.defineProperties(w, Object.assign({ document: { get: denied, configurable: true }, localStorage: { get: denied }, sessionStorage: { get: denied } }, more));
  }
  const pageOrigin = () => window.origin;
  class HTMLIFrameElement extends HTMLElement {
    constructor(tag) { super(tag); framesAll.add(this); }
    get _blank() { return this.attrs.srcdoc === undefined && /^(about:blank|javascript:.*)?$/i.test((this.attrs.src || '').trim()); }
    get contentWindow() {
      if (!this.isConnected) return null;
      if (this._win && this._was === this._blank) return this._win;
      const el = this, loc = { configurable: true, enumerable: true, get: () => el._blank ? Object.assign(new URL('about:blank'), { replace(v) { el.src = resolve(String(v)); }, assign(v) { el.src = resolve(String(v)); } }) : { replace(v) { el.src = resolve(String(v)); }, get href() { return denied(); }, set href(v) { el.src = resolve(String(v)); }, toString: denied }, set(v) { el.src = resolve(String(v)); } };
      this._was = this._blank;
      if (!this._blank) return this._win = farWindow(this._id, { location: loc, parent: { value: window }, top: { get: () => window.top } });
      // An empty one is written by the page around it: it is made here, and
      // shown as it then is.
      const w = this._win = Object.create(window), d = this._doc = parseDocument('');
      let text = null;
      Object.defineProperties(d, {
        open: { value() { text = ''; return d; } },
        write: { value(...h) { if (text === null) text = ''; text += h.join(''); parseInto(d, text); } },
        writeln: { value(...h) { d.write(...h, '\n'); } },
        close: { value() { text = null; } },
        defaultView: { value: w },
      });
      const far = farWindow(this._id);
      return Object.defineProperties(w, {
        document: { value: d }, window: { value: w }, self: { value: w }, frames: { value: w }, parent: { value: window }, top: { value: window.top }, frameElement: { value: this },
        location: loc, postMessage: { value: far.postMessage }, length: { value: 0 }, name: { value: this.name, writable: true },
      });
    }
    get contentDocument() { return this._blank && this.contentWindow ? this._doc : null; }
    getSVGDocument() { return null; }
    // Tells Point what is to be shown in it.
    _sync() {
      const id = this._id;
      if (!this.isConnected) {
        if (this._went !== undefined) { frameDo.push({ id, do: 'drop' }); this._went = this._win = this._doc = this._said = undefined; aimed.delete(id); framesAll.delete(this); }
        return;
      }
      const blank = this._blank, went = this.attrs.srcdoc !== undefined ? 'd' + this.attrs.srcdoc : 'u' + (blank ? '' : this.src);
      const name = this.attrs.name || '';
      if (went !== this._went) {
        if (!aimed.has(id)) {
          const n = aimed.size;
          if (!(n in window)) Object.defineProperty(window, n, { get: () => { const e = [...aimed.values()][n]; return e && e.contentWindow || undefined; }, configurable: true });
          if (name && !(name in window)) Object.defineProperty(window, name, { get: () => { const e = [...aimed.values()].find(e => e.attrs.name === name); return e && e.contentWindow || undefined; }, configurable: true });
        }
        this._went = went; this._said = '';
        aimed.set(id, this); window.length = aimed.size;
        if (blank) timer(() => this.dispatchEvent(new Event('load')), 0, false, []);
        else {
          const box = this.attrs.sandbox;
          frameDo.push({ id, do: 'go', url: went[0] === 'd' ? undefined : went.slice(1), html: went[0] === 'd' ? went.slice(1) : undefined, name, quiet: box !== undefined && !/allow-scripts/i.test(box), lazy: this.attrs.loading === 'lazy' });
        }
      }
      if (blank && this._doc) {
        const d = this._doc, now = (d.head && d.head.childNodes.length) || (d.body && (d.body.childNodes.length || keysOf(d.body.attrs).length)) ? d.documentElement.outerHTML : '';
        if (now !== this._said) { this._said = now; frameDo.push({ id, do: 'go', html: now, name }); }
      }
    }
  }
  tag('HTMLIFrameElement', 'iframe', null, HTMLIFrameElement);
  props(HTMLIFrameElement, link('src'), text('name', 'name'), text('width', 'width'), text('height', 'height'), text('allow', 'allow'), text('srcdoc', 'srcdoc'), text('loading', 'loading'), text('referrerPolicy', 'referrerpolicy'), flag('allowFullscreen', 'allowfullscreen'));
  Object.defineProperty(HTMLIFrameElement.prototype, 'sandbox', { get() { return new DOMTokenList(this, 'sandbox'); }, set(v) { this.setAttribute('sandbox', v); }, configurable: true });
  // Goes to an address in the window that a link or a form names.
  function aim(url, target) {
    if (!target) { const b = document.querySelector('base[target]'); target = b ? b.attrs.target : ''; }
    const t = target.toLowerCase();
    if (!t || t === '_self' || ((t === '_top' || t === '_parent') && window.parent === window)) go = url;
    else if (t === '_top' || t === '_parent') { if (touched) ups.push(url); }
    else if (t[0] !== '_') { const f = [...aimed.values()].find(e => e.attrs.name === target); if (f) f.src = url; else if (t === String(window.name).toLowerCase()) go = url; else windows.push(url); }
    else windows.push(url);
  }

  // ---- Sound and video: Point plays them, and is told what to do ----

  // An element over the whole window.
  let fullTurn = null;
  const setFull = el => {
    const old = document.fullscreenElement;
    document.fullscreenElement = document.webkitFullscreenElement = el;
    for (const e of [old, el]) if (e) touch(e);
    fullTurn = !!el;
    timer(() => { for (const t of ['fullscreenchange', 'webkitfullscreenchange']) (el || old).dispatchEvent(new Event(t, { bubbles: true, composed: true })); }, 0, false, []);
  };
  function enterFull(el) {
    if (!touched || !el.isConnected) return Promise.reject(new TypeError('Fullscreen needs a click'));
    setFull(el);
    return Promise.resolve();
  }
  function leaveFull() { if (document.fullscreenElement) setFull(null); return Promise.resolve(); }
  const medias = new Set(), films = []; // the commands, until Point takes them
  let touched = false, packets = 0; // whether the user did something here
  const film = (el, what, more) => films.push(Object.assign({ id: el._id, do: what }, more));
  const parcel = b => { const id = -(++packets); bodies.set(id, b); return id; };
  const ranges = all => ({ length: all.length, start(i) { if (!(i in all)) throw new DOMException('No such range', 'IndexSizeError'); return all[i][0]; }, end(i) { if (!(i in all)) throw new DOMException('No such range', 'IndexSizeError'); return all[i][1]; } });
  // Which files Point can play: "" for those it cannot.
  function plays(type) {
    const [, kind, rest] = /^\s*([\w./+-]+)\s*(.*)$/.exec(String(type).toLowerCase()) || [];
    const codecs = (/codecs\s*=\s*"?([^";]*)/.exec(rest || '') || [])[1];
    if (/^audio\/(mpeg|mp3|wav|x-wav|wave|flac|x-flac)$/.test(kind)) return codecs && !/^(mp3|flac|1)$/.test(codecs.trim()) ? '' : 'probably';
    if (!/^(video|audio)\/(mp4|x-m4a|x-m4v|quicktime)$/.test(kind)) return '';
    if (!codecs) return 'maybe';
    return codecs.split(',').every(c => /^(avc[13]\.(42|4d|58|64)|avc[13]$|mp4a\.40\.(2|5|29)$|mp4a\.67$|mp4a$)/.test(c.trim())) ? 'probably' : '';
  }
  class MediaError { constructor(code) { this.code = code; this.message = ''; } }
  Object.assign(MediaError, { MEDIA_ERR_ABORTED: 1, MEDIA_ERR_NETWORK: 2, MEDIA_ERR_DECODE: 3, MEDIA_ERR_SRC_NOT_SUPPORTED: 4 });
  class TextTrack extends EventTarget {
    constructor(kind, label, language) { super(); Object.assign(this, { kind: kind || 'subtitles', label: label || '', language: language || '', id: '', mode: 'disabled', cues: [], activeCues: [] }); }
    addCue(c) { this.cues.push(c); }
    removeCue(c) { this.cues = this.cues.filter(x => x !== c); }
  }
  const state0 = { url: '', known: false, ready: 0, length: NaN, time: 0, at: 0, runs: false, width: 0, height: 0, have: [], net: 0, seeking: false, ended: false, first: true };
  class HTMLMediaElement extends HTMLElement {
    constructor(tag) { super(tag); this._m = Object.assign({}, state0, { paused: true, volume: 1, muted: null, rate: 1, waits: [], tracks: [] }); this._bad = new Set(); medias.add(this); }
    get src() { const v = this.attrs.src; return v === undefined ? '' : resolve(v.trim()); }
    set src(v) { this.setAttribute('src', v); this._m.url = ''; this._bad.clear(); }
    get srcObject() { return this._object || null; }
    set srcObject(v) { this._object = v; this._m.url = ''; }
    // What it is to play, of the several files it may name.
    _choose() {
      if (this.src) return this.src;
      const all = gather(this, e => e.localName === 'source' && e.attrs.src).filter(e => !(e.attrs.type && !plays(e.attrs.type)) && !this._bad.has(e.src));
      return all.length ? all[0].src : '';
    }
    get currentSrc() { return this._m.url || this._choose(); }
    get error() { return this._m.error || null; }
    get paused() { return this._m.paused; }
    get ended() { return this._m.ended; }
    get seeking() { return this._m.seeking; }
    get duration() { return this._object instanceof MediaSource ? this._object.duration : this._m.length; }
    get readyState() { return this._m.ready; }
    get networkState() { return this._m.net; }
    get videoWidth() { return this._m.width; }
    get videoHeight() { return this._m.height; }
    get buffered() { return this._source ? this._source._buffered() : ranges(this._m.have); }
    get played() { return ranges(this._m.time > 0 ? [[0, this._m.time]] : []); }
    get seekable() { const d = this.duration; return ranges(d > 0 ? [[0, d]] : []); }
    get textTracks() { return Object.assign(this._m.tracks, { addEventListener() { }, removeEventListener() { } }); }
    get audioTracks() { return list([]); }
    get videoTracks() { return list([]); }
    get currentTime() {
      const m = this._m;
      const t = m.runs ? m.time + (performance.now() - m.at) / 1000 * m.rate : m.time;
      return m.length > 0 ? Math.min(t, m.length) : t;
    }
    set currentTime(t) {
      t = Math.max(0, +t || 0);
      const m = this._m;
      m.time = t; m.at = performance.now(); m.ended = false;
      if (!m.url) { m.start = t; return; }
      m.seeking = true;
      if (m.ready > 1 && !this._source) m.ready = 1;
      film(this, 'seek', { t });
      later(this, 'seeking');
    }
    fastSeek(t) { this.currentTime = t; }
    get volume() { return this._m.volume; }
    set volume(v) { if (!(v >= 0 && v <= 1)) throw new DOMException('The volume is not between 0 and 1', 'IndexSizeError'); this._m.volume = +v; this._loud(); later(this, 'volumechange'); }
    get muted() { return this._m.muted === null ? this.attrs.muted !== undefined : this._m.muted; }
    set muted(v) { v = !!v; if (v === this.muted) return; this._m.muted = v; this._loud(); later(this, 'volumechange'); }
    get defaultMuted() { return this.attrs.muted !== undefined; }
    set defaultMuted(v) { this.toggleAttribute('muted', !!v); }
    _loud() { if (this._m.url) film(this, 'volume', { v: this.muted ? 0 : this._m.volume, muted: this.muted }); }
    get playbackRate() { return this._m.rate; }
    set playbackRate(v) { const m = this._m; m.time = this.currentTime; m.at = performance.now(); m.rate = +v || 1; if (m.url) film(this, 'speed', { v: m.rate }); later(this, 'ratechange'); }
    canPlayType(t) { return plays(t); }
    play() {
      const m = this._m;
      if (!touched && !this.muted && !m.allowed) return Promise.reject(new DOMException('The page cannot start sound before the user does something', 'NotAllowedError'));
      m.allowed = true;
      this._sync(true);
      if (m.net === 3) return Promise.reject(new DOMException('Point cannot play this', 'NotSupportedError'));
      if (m.ended) { m.ended = false; m.time = 0; }
      const wasStill = m.paused;
      if (wasStill) { m.paused = false; later(this, 'play'); }
      m.wanted = true;
      if (m.url) film(this, 'play');
      if (m.runs) return Promise.resolve();
      return new Promise((done, fail) => m.waits.push({ done, fail }));
    }
    pause() {
      const m = this._m;
      m.wanted = false;
      if (m.paused) return;
      m.time = this.currentTime; m.runs = false; m.paused = true;
      if (m.url) film(this, 'pause');
      later(this, 'timeupdate'); later(this, 'pause');
      this._fail(new DOMException('The play() request was interrupted by a call to pause()', 'AbortError'));
    }
    _fail(e) { for (const w of this._m.waits.splice(0)) w.fail(e); }
    load() { this._bad.clear(); this._m.url = ''; this._sync(true); }
    // Goes along with what the page says it plays.
    _sync(now) {
      const m = this._m, o = this._object;
      const to = o instanceof MediaSource ? 'source:' + o._id : this._choose();
      if (m.connected && !this.isConnected && !m.paused) this.pause();
      m.connected = this.isConnected;
      if (to === m.url || m.net === 3 && !now && to === m.failed) return;
      if (!to) { if (m.url) this._close(); return; }
      const auto = this.attrs.autoplay !== undefined;
      if (!now && !auto && this.attrs.preload === 'none' || !now && !this.isConnected && this.attrs.preload === undefined && this.localName === 'video') return;
      const start = m.start || 0, was = m.paused;
      this._close();
      Object.assign(m, state0, { url: to, start: 0, time: start, net: 2, error: null, paused: was });
      later(this, 'loadstart');
      const source = o instanceof MediaSource ? o : (b => b instanceof MediaSource ? b : null)(blobs.get(to));
      this._source = source;
      if (source) { film(this, 'source'); source._join(this); }
      else if (blobs.has(to)) film(this, 'open', { raw: parcel(blobs.get(to)._held.bytes) });
      else film(this, 'open', { url: to });
      this._loud();
      if (m.rate !== 1) film(this, 'speed', { v: m.rate });
      if (start) film(this, 'seek', { t: start });
      if (!was || m.wanted) film(this, 'play');
    }
    _close() {
      const m = this._m;
      if (!m.url) return;
      film(this, 'close');
      if (this._source) this._source._leave();
      this._source = null;
      const shown = m.shown;
      m.url = ''; m.runs = false; m.shown = false; m.ready = 0;
      if (shown) touch(this);
      later(this, 'emptied');
    }
    _event(e) {
      const m = this._m;
      const say = t => this.dispatchEvent(new Event(t));
      if (e.t !== undefined && !m.seeking) { m.time = e.t; m.at = performance.now(); }
      if (e.have) m.have = e.have;
      switch (e.e) {
        case 'known': {
          const first = !m.known;
          if (m.length !== e.length) { m.length = e.length; m.known = true; say('durationchange'); }
          const size = m.width !== e.w || m.height !== e.h;
          m.width = e.w; m.height = e.h;
          if (size && this.localName === 'video') { if (!first) say('resize'); touch(this); }
          if (first) { m.ready = 1; m.net = 1; say('loadedmetadata'); }
          break;
        }
        case 'ready':
          m.ready = 4; m.shown = true; touch(this);
          say('loadeddata'); say('canplay'); say('canplaythrough'); say('progress');
          if (this.attrs.autoplay !== undefined && m.paused && m.wanted !== false && (this.muted || touched)) this.play().catch(() => { });
          break;
        case 'playing':
          if (m.paused) break;
          m.runs = true; m.ready = 4; m.shown = true; m.at = performance.now();
          say('playing');
          for (const w of m.waits.splice(0)) w.done();
          break;
        case 'waiting': m.runs = false; m.ready = 2; say('waiting'); break;
        case 'sought': m.seeking = false; if (m.known) m.ready = 4; m.shown = true; m.time = e.t; m.at = performance.now(); say('timeupdate'); say('seeked'); say('canplay'); break;
        case 'tick': say('timeupdate'); if (e.have) say('progress'); break;
        case 'ended':
          m.runs = false; say('timeupdate');
          if (this.attrs.loop !== undefined) { this.currentTime = 0; film(this, 'play'); break; }
          m.ended = true; m.paused = true; say('pause'); say('ended');
          break;
        case 'failed': {
          const old = m.url;
          m.runs = false; m.shown = false;
          film(this, 'close');
          const from = gather(this, x => x.localName === 'source' && x.src === old, true)[0];
          if (from) { this._bad.add(old); from.dispatchEvent(new Event('error')); }
          m.url = '';
          if (from && this._choose()) { this._sync(true); break; }
          Object.assign(m, { net: 3, failed: old, ready: 0, paused: true, error: new MediaError(m.known ? 3 : 4) });
          this._fail(new DOMException('Point cannot play this', 'NotSupportedError'));
          touch(this); say('error');
          break;
        }
      }
    }
    addTextTrack(kind, label, language) { const t = new TextTrack(kind, label, language); this._m.tracks.push(t); return t; }
    captureStream() { throw new DOMException('Not available', 'NotSupportedError'); }
    setSinkId() { return Promise.resolve(); }
  }
  Object.assign(HTMLMediaElement, { NETWORK_EMPTY: 0, NETWORK_IDLE: 1, NETWORK_LOADING: 2, NETWORK_NO_SOURCE: 3, HAVE_NOTHING: 0, HAVE_METADATA: 1, HAVE_CURRENT_DATA: 2, HAVE_FUTURE_DATA: 3, HAVE_ENOUGH_DATA: 4 });
  Object.assign(HTMLMediaElement.prototype, { defaultPlaybackRate: 1, preservesPitch: true, disableRemotePlayback: true, mediaKeys: null, sinkId: '', NETWORK_EMPTY: 0, NETWORK_IDLE: 1, NETWORK_LOADING: 2, NETWORK_NO_SOURCE: 3, HAVE_NOTHING: 0, HAVE_METADATA: 1, HAVE_CURRENT_DATA: 2, HAVE_FUTURE_DATA: 3, HAVE_ENOUGH_DATA: 4 });
  interfaces.HTMLMediaElement = HTMLMediaElement;
  props(HTMLMediaElement, flag('controls'), flag('autoplay'), flag('loop'), text('preload', 'preload'), text('crossOrigin', 'crossorigin'));
  class HTMLVideoElement extends HTMLMediaElement {
    getVideoPlaybackQuality() { return { creationTime: performance.now(), totalVideoFrames: this._m.frames || 0, droppedVideoFrames: 0, corruptedVideoFrames: 0 }; }
    requestVideoFrameCallback(f) { return requestAnimationFrame(t => f(t, { mediaTime: this.currentTime, presentationTime: t, expectedDisplayTime: t, width: this.videoWidth, height: this.videoHeight, presentedFrames: 0 })); }
    cancelVideoFrameCallback(n) { cancelAnimationFrame(n); }
    requestPictureInPicture() { return Promise.reject(new DOMException('Not available', 'NotSupportedError')); }
  }
  tag('HTMLVideoElement', 'video', null, HTMLVideoElement); tag('HTMLAudioElement', 'audio', HTMLMediaElement);
  props(C('Video'), link('poster'), number('width'), number('height'), flag('playsInline', 'playsinline'));
  tag('HTMLSourceElement', 'source'); tag('HTMLTrackElement', 'track'); tag('HTMLEmbedElement', 'embed');
  props(C('Source'), link('src'), text('srcset', 'srcset'), text('type', 'type'), text('media', 'media'));

  // Films a page puts together itself, from pieces it fetches.
  let sourceCount = 0;
  class SourceBuffer extends EventTarget {
    constructor(owner, part, type) { super(); Object.assign(this, { _owner: owner, _part: part, _type: type, _have: [], _offset: 0, updating: false, mode: 'segments', appendWindowStart: 0, appendWindowEnd: Infinity, audioTracks: [], videoTracks: [], textTracks: [] }); }
    get buffered() { return ranges(this._have); }
    get timestampOffset() { return this._offset; }
    set timestampOffset(v) { if (this.updating) throw new DOMException('Still updating', 'InvalidStateError'); this._offset = +v; }
    _do(what, more) {
      const o = this._owner;
      if (!o || !o._el) throw new DOMException('It was removed', 'InvalidStateError');
      if (this.updating) throw new DOMException('Still updating', 'InvalidStateError');
      if (o.readyState === 'ended') o._open();
      this.updating = true;
      film(o._el, what, Object.assign({ part: this._part }, more));
      later(this, 'updatestart');
    }
    appendBuffer(d) { this._do('append', { raw: parcel(bytesOf(d).slice()), offset: this._offset }); }
    remove(a, b) { this._do('cut', { a: +a || 0, b: b === Infinity ? 1e9 : +b }); }
    abort() { if (this._owner && this._owner._el) film(this._owner._el, 'abort', { part: this._part }); if (this.updating) { this.updating = false; this._skip = (this._skip || 0) + 1; later(this, 'abort'); later(this, 'updateend'); } }
    changeType(t) { if (!plays(t)) throw new DOMException('Not supported', 'NotSupportedError'); }
    _done(e) {
      this._have = e.have;
      if (this._skip) { this._skip--; return; }
      this.updating = false;
      this.dispatchEvent(new Event(e.bad ? 'error' : 'update'));
      this.dispatchEvent(new Event('updateend'));
    }
  }
  class MediaSource extends EventTarget {
    constructor() { super(); this._id = ++sourceCount; this.readyState = 'closed'; this.sourceBuffers = this._list(); this.activeSourceBuffers = this.sourceBuffers; this._length = NaN; this._el = null; this._count = 0; }
    _list() { const l = []; const t = new EventTarget(); l.addEventListener = (...a) => t.addEventListener(...a); l.removeEventListener = (...a) => t.removeEventListener(...a); l.item = i => l[i] || null; return l; }
    static isTypeSupported(t) { return /^(video|audio)\/mp4/i.test(t) && plays(t) !== ''; }
    _join(el) { this._el = el; timer(() => { if (this._el === el && this.readyState === 'closed') { this.readyState = 'open'; this.dispatchEvent(new Event('sourceopen')); } }, 0, false, []); }
    _leave() { this._el = null; this.readyState = 'closed'; for (const b of this.sourceBuffers) b._owner = null; this.sourceBuffers.length = 0; later(this, 'sourceclose'); }
    _open() { this.readyState = 'open'; film(this._el, 'more'); later(this, 'sourceopen'); }
    get duration() { return this.readyState === 'closed' ? NaN : this._length; }
    set duration(v) { this._length = +v; if (this._el) { film(this._el, 'length', { v: v === Infinity ? -1 : +v }); later(this._el, 'durationchange'); } }
    addSourceBuffer(type) {
      if (!MediaSource.isTypeSupported(type)) throw new DOMException('Not supported', 'NotSupportedError');
      if (this.readyState !== 'open') throw new DOMException('Not open', 'InvalidStateError');
      const b = new SourceBuffer(this, this._count++, type);
      this.sourceBuffers.push(b); film(this._el, 'part');
      return b;
    }
    removeSourceBuffer(b) { const i = this.sourceBuffers.indexOf(b); if (i >= 0) { this.sourceBuffers.splice(i, 1); film(this._el, 'cut', { part: b._part, a: 0, b: 1e9, still: true }); b._owner = null; } }
    endOfStream(why) {
      if (this.readyState !== 'open') throw new DOMException('Not open', 'InvalidStateError');
      this.readyState = 'ended';
      if (why) this._el._event({ e: 'failed' });
      else { film(this._el, 'end'); const b = this._buffered(); if (b.length) { const e = b.end(b.length - 1); if (!(this._length === e)) { this._length = e; later(this._el, 'durationchange'); } } }
      later(this, 'sourceended');
    }
    setLiveSeekableRange() { }
    clearLiveSeekableRange() { }
    _buffered() {
      let all = null;
      const end = this.readyState === 'ended';
      const most = Math.max(0, ...this.sourceBuffers.map(b => b._have.length ? b._have[b._have.length - 1][1] : 0));
      for (const b of this.sourceBuffers) {
        const h = b._have.map((r, i) => end && i === b._have.length - 1 ? [r[0], most] : r);
        all = all ? all.flatMap(x => h.map(y => [Math.max(x[0], y[0]), Math.min(x[1], y[1])]).filter(r => r[0] < r[1])) : h;
      }
      return ranges(all || []);
    }
  }

  // ---- Canvas: what is said here Point draws, all at once and in order ----

  const said2d = [];               // the commands not told yet, one a line (justpage/src/board.rs)
  let board2d = 0;                 // the board they go to
  let boardNo = 0x80000000, clipNo = 0;
  const unused = new FinalizationRegistry(id => { said2d.push('X' + id); });
  function tell2d() {
    if (!said2d.length) return;
    const s = said2d.join('\n');
    said2d.length = 0; board2d = 0;
    host(13, s);
  }
  // A board nobody sees: it goes when what holds it does.
  function newBoard(w, h, solid) {
    const b = { id: ++boardNo };
    said2d.push('N' + b.id + ' ' + w + ' ' + h + ' ' + (solid ? 1 : 0)); board2d = 0;
    unused.register(b, b.id);
    return b;
  }
  const real = v => v - v === 0;
  const r3 = v => Math.round(v * 1000) / 1000;
  const colours = new Map();       // as written -> [as a number, as it is read back]
  function colour(s) {
    let c = colours.get(s);
    if (c !== undefined) return c;
    let n;
    if (/^#[0-9a-f]{6}$/i.test(s)) n = (0xFF000000 | parseInt(s.slice(1), 16)) >>> 0;
    else { const got = /^currentcolor$/i.test(s.trim()) ? null : host(17, s.trim()); n = got ? +plainText(got) : /^currentcolor$/i.test(s.trim()) ? 0xFF000000 : -1; }
    if (n < 0) c = null;
    else {
      const a = n >>> 24, hex = '#' + (n & 0xFFFFFF).toString(16).padStart(6, '0');
      let k = Math.round(a / 2.55) / 100;
      if (Math.round(k * 255) !== a) k = Math.round(a / 0.255) / 1000;
      c = [String(n), a === 255 ? hex : 'rgba(' + (n >>> 16 & 255) + ', ' + (n >>> 8 & 255) + ', ' + (n & 255) + ', ' + k + ')'];
    }
    if (colours.size > 4000) colours.clear();
    colours.set(s, c);
    return c;
  }
  const ONE = [1, 0, 0, 1, 0, 0];
  const times = (m, n) => [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3], m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]];
  const undo = m => { const d = m[0] * m[3] - m[1] * m[2]; return d ? [m[3] / d, -m[1] / d, -m[2] / d, m[0] / d, (m[2] * m[5] - m[3] * m[4]) / d, (m[1] * m[4] - m[0] * m[5]) / d] : null; };
  const six = m => !m ? ONE : m.a === undefined && m.m11 === undefined ? ONE : [m.a, m.b, m.c, m.d, m.e, m.f].map((v, i) => v === undefined ? [m.m11, m.m12, m.m21, m.m22, m.m41, m.m42][i] === undefined ? ONE[i] : [m.m11, m.m12, m.m21, m.m22, m.m41, m.m42][i] : +v);

  // What draws a line: a canvas in its pixels, a `Path2D` in its own measure.
  class Tracer {
    _start() { this._p = []; this._x = this._y = this._sx = this._sy = 0; }
    // Where a point is for the pen.
    _to(x, y) {
      const m = this._m();
      const a = m[0] * x + m[2] * y + m[4], b = m[1] * x + m[3] * y + m[5];
      this._x = a; this._y = b;
      return r3(a) + ' ' + r3(b);
    }
    beginPath() { this._start(); }
    closePath() { if (this._p.length) { this._p.push('Z'); this._x = this._sx; this._y = this._sy; } }
    moveTo(x, y) { x = +x; y = +y; if (!real(x + y)) return; this._p.push('M' + this._to(x, y)); this._sx = this._x; this._sy = this._y; }
    lineTo(x, y) { x = +x; y = +y; if (!real(x + y)) return; if (!this._p.length) this.moveTo(x, y); else this._p.push('L' + this._to(x, y)); }
    bezierCurveTo(a, b, c, d, x, y) { a = +a; b = +b; c = +c; d = +d; x = +x; y = +y; if (!real(a + b + c + d + x + y)) return; if (!this._p.length) this.moveTo(a, b); this._p.push('C' + this._to(a, b) + ' ' + this._to(c, d) + ' ' + this._to(x, y)); }
    quadraticCurveTo(a, b, x, y) { a = +a; b = +b; x = +x; y = +y; if (!real(a + b + x + y)) return; if (!this._p.length) this.moveTo(a, b); this._p.push('Q' + this._to(a, b) + ' ' + this._to(x, y)); }
    rect(x, y, w, h) { x = +x; y = +y; w = +w; h = +h; if (!real(x + y + w + h)) return; this.moveTo(x, y); this.lineTo(x + w, y); this.lineTo(x + w, y + h); this.lineTo(x, y + h); this.closePath(); }
    roundRect(x, y, w, h, r) {
      x = +x; y = +y; w = +w; h = +h;
      if (!real(x + y + w + h)) return;
      let all = (r === undefined ? [0] : r && typeof r === 'object' && typeof r[Symbol.iterator] === 'function' ? [...r] : [r]).map(v => typeof v === 'object' ? [+v.x || 0, +v.y || 0] : [+v || 0, +v || 0]);
      if (!all.length || all.length > 4 || all.some(v => v[0] < 0 || v[1] < 0)) throw new RangeError('Radii are not valid');
      all = all.length === 1 ? [all[0], all[0], all[0], all[0]] : all.length === 2 ? [all[0], all[1], all[0], all[1]] : all.length === 3 ? [all[0], all[1], all[2], all[1]] : all;
      if (w < 0) { x += w; w = -w; all = [all[1], all[0], all[3], all[2]]; }
      if (h < 0) { y += h; h = -h; all = [all[3], all[2], all[1], all[0]]; }
      const [a, b, c, d] = all, k = Math.min(1, w / (a[0] + b[0] || 1), h / (b[1] + c[1] || 1), w / (c[0] + d[0] || 1), h / (a[1] + d[1] || 1));
      const q = Math.PI / 2, at = (v, cx, cy, from) => { if (v[0] && v[1]) this.ellipse(cx, cy, v[0] * k, v[1] * k, 0, from, from + q); };
      this.moveTo(x + a[0] * k, y);
      this.lineTo(x + w - b[0] * k, y); at(b, x + w - b[0] * k, y + b[1] * k, -q);
      this.lineTo(x + w, y + h - c[1] * k); at(c, x + w - c[0] * k, y + h - c[1] * k, 0);
      this.lineTo(x + d[0] * k, y + h); at(d, x + d[0] * k, y + h - d[1] * k, q);
      this.lineTo(x, y + a[1] * k); at(a, x + a[0] * k, y + a[1] * k, 2 * q);
      this.closePath();
      this.moveTo(x, y);
    }
    arc(x, y, r, from, to, back) { this.ellipse(x, y, r, r, 0, from, to, back); }
    ellipse(x, y, rx, ry, turn, from, to, back) {
      x = +x; y = +y; rx = +rx; ry = +ry; turn = +turn; from = +from; to = +to;
      if (!real(x + y + rx + ry + turn + from + to)) return;
      if (rx < 0 || ry < 0) throw new DOMException('The radius provided is negative.', 'IndexSizeError');
      let sweep = to - from;
      const full = Math.PI * 2;
      if (back) { if (sweep <= -full) sweep = -full; else { sweep %= full; if (sweep > 0) sweep -= full; } }
      else if (sweep >= full) sweep = full; else { sweep %= full; if (sweep < 0) sweep += full; }
      const n = Math.max(1, Math.ceil(Math.abs(sweep) / (Math.PI / 2) - 1e-9)), step = sweep / n, k = 4 / 3 * Math.tan(step / 4), ct = Math.cos(turn), st = Math.sin(turn);
      const X = (c, s) => x + rx * c * ct - ry * s * st, Y = (c, s) => y + rx * c * st + ry * s * ct;
      let c0 = Math.cos(from), s0 = Math.sin(from);
      this.lineTo(X(c0, s0), Y(c0, s0));
      if (sweep) for (let i = 1; i <= n; i++) {
        const b = from + step * i, c1 = Math.cos(b), s1 = Math.sin(b);
        this.bezierCurveTo(X(c0 - k * s0, s0 + k * c0), Y(c0 - k * s0, s0 + k * c0), X(c1 + k * s1, s1 - k * c1), Y(c1 + k * s1, s1 - k * c1), X(c1, s1), Y(c1, s1));
        c0 = c1; s0 = s1;
      }
    }
    arcTo(x1, y1, x2, y2, r) {
      x1 = +x1; y1 = +y1; x2 = +x2; y2 = +y2; r = +r;
      if (!real(x1 + y1 + x2 + y2 + r)) return;
      if (r < 0) throw new DOMException('The radius provided (' + r + ') is negative.', 'IndexSizeError');
      if (!this._p.length) { this.moveTo(x1, y1); return; }
      const m = undo(this._m());
      if (!m) return;
      const x0 = m[0] * this._x + m[2] * this._y + m[4], y0 = m[1] * this._x + m[3] * this._y + m[5];
      const a = Math.hypot(x0 - x1, y0 - y1), b = Math.hypot(x2 - x1, y2 - y1);
      const ux = (x0 - x1) / a, uy = (y0 - y1) / a, vx = (x2 - x1) / b, vy = (y2 - y1) / b, side = ux * vy - uy * vx;
      if (!a || !b || !r || Math.abs(side) < 1e-9) { this.lineTo(x1, y1); return; }
      const half = Math.acos(Math.max(-1, Math.min(1, ux * vx + uy * vy))) / 2, t = r / Math.tan(half), far = r / Math.sin(half), l = Math.hypot(ux + vx, uy + vy);
      const cx = x1 + (ux + vx) / l * far, cy = y1 + (uy + vy) / l * far;
      this.arc(cx, cy, r, Math.atan2(y1 + uy * t - cy, x1 + ux * t - cx), Math.atan2(y1 + vy * t - cy, x1 + vx * t - cx), side > 0);
    }
  }
  class Path2D extends Tracer {
    constructor(d) {
      super(); this._start();
      if (d instanceof Path2D) { this._parts = d._all(); }
      else { this._parts = []; if (d !== undefined) this._p.push(String(d).replace(/\s+/g, ' ').replace(/[^\dMmLlHhVvCcSsQqTtAaZz.,+\-eE ].*/, '')); }
    }
    _m() { return ONE; }
    _all() { return this._p.length ? [...this._parts, [ONE, this._p.join('')]] : this._parts.slice(); }
    addPath(p, m) {
      const by = six(m);
      this._parts = [...this._all(), ...p._all().map(([n, d]) => [times(by, n), d])];
      this._start();
    }
    _in(m) { return this._all().map(([n, d]) => '{' + times(m, n).map(v => +v.toPrecision(9)).join(' ') + '|' + d + '}').join(''); }
  }
  class CanvasGradient {
    constructor(kind, at) { this._k = kind + at.join(' '); this._stops = ''; }
    addColorStop(at, c) {
      at = +at;
      if (!(at >= 0 && at <= 1)) throw new DOMException('The provided value (' + at + ') is outside the range (0.0, 1.0).', 'IndexSizeError');
      const n = colour(String(c));
      if (!n) throw new DOMException("The value provided ('" + c + "') could not be parsed as a color.", 'SyntaxError');
      this._stops += ';' + at + ' ' + n[0];
    }
    get _ink() { return this._k + this._stops; }
  }
  class CanvasPattern {
    constructor(from, again) { this._from = from; this._again = again; this.setTransform(null); }
    setTransform(m) { this._ink = 'p' + this._again + ' ' + six(m).join(' ') + ' ' + this._from.name; }
  }
  // What can be drawn: its name for Point, its size, and whether it is of
  // another site, whose pixels are not to be read.
  function drawable(e) {
    if (e instanceof HTMLImageElement) {
      const p = e._pic;
      if (!p || !p.done) return null;
      if (!p.ok) throw new DOMException("The HTMLImageElement provided is in the 'broken' state.", 'InvalidStateError');
      const got = pictures.get(p.url);
      return { name: 'u' + p.url, w: got[0], h: got[1], shut: !got[2], thin: p.dense };
    }
    if (e instanceof HTMLVideoElement) return e.videoWidth && e.readyState > 1 ? { name: 'v' + e._id, w: e.videoWidth, h: e.videoHeight } : null;
    if (e instanceof ImageBitmap) { if (!e._b) throw new DOMException('The image source is detached.', 'InvalidStateError'); return { name: 'b' + e._b.id, w: e.width, h: e.height, shut: e._shut, held: e._b }; }
    if (e instanceof HTMLCanvasElement || e instanceof OffscreenCanvas) {
      if (!e.width || !e.height) throw new DOMException('The image argument is a canvas element with a width or height of 0.', 'InvalidStateError');
      e._board();
      return { name: 'b' + e._no, w: e.width, h: e.height, shut: e._shut, canvas: true };
    }
    if (e instanceof SVGElement) return null;
    throw new TypeError('The provided value is not of type (CanvasImageSource)');
  }
  const measures = new Map();      // what was measured in this turn
  const CAPS = ['butt', 'round', 'square'], JOINS = ['miter', 'round', 'bevel'];
  const MIXES = words('source-over source-in source-out source-atop destination-over destination-in destination-out destination-atop lighter copy xor multiply screen overlay darken lighten color-dodge color-burn hard-light soft-light difference exclusion hue saturation color luminosity');
  const FIRST = { m: ONE, fill: '#000000', line: '#000000', F: 'fc4278190080', S: 'sc4278190080', a: 1, o: 'source-over', blur: 0, dx: 0, dy: 0, shade: 'rgba(0, 0, 0, 0)', H: 'h0 0 0 0', wide: 1, cap: 'butt', join: 'miter', most: 10, L: 'l1 0 0 10', dash: NONE, dashed: 0, D: 'd0', i: true, q: 'low', font: '10px sans-serif', align: 'start', base: 'alphabetic', dir: 'inherit', letter: '0px', word: '0px', T: 't0 0 start alphabetic ltr|10px sans-serif', clip: null, kern: 'auto', look: 'auto', caps: 'normal', stretch: 'normal' };
  class Canvas2D extends Tracer {
    constructor(canvas, solid) { super(); this.canvas = canvas; this._solid = !!solid; this._reset(); }
    _reset() { this._s = Object.assign({}, FIRST); this._saved = []; this._out = Object.assign({}, FIRST, { G: this._s.G }); this._start(); }
    _m() { return this._s.m; }
    // Before something is drawn: how, where it changed.
    _ready(ink) {
      const s = this._s, o = this._out, q = said2d;
      if (q.length > 3000) tell2d();
      if (board2d !== this.canvas._no) { board2d = this.canvas._no; q.push('B' + board2d); }
      if (o.m !== s.m) { o.m = s.m; q.push('m' + s.m.join(' ')); }
      if (o.clip !== s.clip) { o.clip = s.clip; q.push('c' + (s.clip ? s.clip.id : 0)); }
      if (o.a !== s.a) { o.a = s.a; q.push('a' + s.a); }
      if (o.o !== s.o) { o.o = s.o; q.push('o' + s.o); }
      if (o.H !== s.H) { o.H = s.H; q.push(s.H); }
      if (o.i !== s.i) { o.i = s.i; q.push(s.i ? 'i1' : 'i0'); }
      if (ink === 1) { const f = typeof s.fill === 'string' ? s.F : 'f' + s.fill._ink; if (o.F !== f) { o.F = f; q.push(f); } }
      else if (ink === 2) {
        const f = typeof s.line === 'string' ? s.S : 's' + s.line._ink;
        if (o.S !== f) { o.S = f; q.push(f); }
        if (o.L !== s.L) { o.L = s.L; q.push(s.L); }
        if (o.D !== s.D) { o.D = s.D; q.push(s.D); }
      }
      return q;
    }
    save() { this._saved.push(Object.assign({}, this._s)); }
    restore() {
      const s = this._saved.pop();
      if (!s) return;
      for (let c = this._s.clip; c && c !== s.clip; c = c.up) { if (board2d !== this.canvas._no) { board2d = this.canvas._no; said2d.push('B' + board2d); } said2d.push('k' + c.id); }
      this._s = s;
    }
    reset() { this.canvas._remake(); }
    isContextLost() { return false; }
    transform(a, b, c, d, e, f) { a = +a; b = +b; c = +c; d = +d; e = +e; f = +f; if (real(a + b + c + d + e + f)) this._s.m = times(this._s.m, [a, b, c, d, e, f]); }
    setTransform(a, b, c, d, e, f) { const m = a === undefined || a === null ? ONE : typeof a === 'object' ? six(a) : [+a, +b, +c, +d, +e, +f]; if (real(m[0] + m[1] + m[2] + m[3] + m[4] + m[5])) this._s.m = m; }
    resetTransform() { this._s.m = ONE; }
    getTransform() { return new DOMMatrix(this._s.m); }
    translate(x, y) { x = +x; y = +y; if (!real(x + y)) return; const m = this._s.m; this._s.m = [m[0], m[1], m[2], m[3], m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]; }
    scale(x, y) { x = +x; y = +y; if (!real(x + y)) return; const m = this._s.m; this._s.m = [m[0] * x, m[1] * x, m[2] * y, m[3] * y, m[4], m[5]]; }
    rotate(t) { t = +t; if (!real(t)) return; const c = Math.cos(t), s = Math.sin(t); this._s.m = times(this._s.m, [c, s, -s, c, 0, 0]); }
    _path(p) { return p instanceof Path2D ? p._in(this._s.m) : this._p.length > 1 ? (this._p = [this._p.join('')])[0] : this._p[0] || ''; }
    clip(p, how) {
      if (!(p instanceof Path2D)) how = p;
      const q = this._ready(0), id = ++clipNo;
      this._s.clip = this._out.clip = { id, up: this._s.clip };
      q.push('C' + id + (how === 'evenodd' ? ' 1 ' : ' 0 ') + this._path(p));
    }
    fill(p, how) { if (!(p instanceof Path2D)) how = p; const d = this._path(p); if (d) this._ready(1).push((how === 'evenodd' ? 'F1 ' : 'F0 ') + d); this._stain(this._s.fill); }
    stroke(p) { const d = this._path(p); if (d) this._ready(2).push('S' + d); this._stain(this._s.line); }
    _stain(ink) { if (ink._from && ink._from.shut) this.canvas._shut = true; }
    fillRect(x, y, w, h) { x = +x; y = +y; w = +w; h = +h; if (!real(x + y + w + h) || !w || !h) return; this._ready(1).push('R' + x + ' ' + y + ' ' + w + ' ' + h); this._stain(this._s.fill); }
    clearRect(x, y, w, h) { x = +x; y = +y; w = +w; h = +h; if (!real(x + y + w + h) || !w || !h) return; this._ready(0).push('Z' + x + ' ' + y + ' ' + w + ' ' + h); }
    strokeRect(x, y, w, h) {
      x = +x; y = +y; w = +w; h = +h;
      if (!real(x + y + w + h) || !w && !h) return;
      const t = new Path2D();
      if (w && h) t.rect(x, y, w, h); else { t.moveTo(x, y); t.lineTo(x + w, y + h); }
      this.stroke(t);
    }
    isPointInPath(p, x, y, how) { return p instanceof Path2D ? this._has('F ' + (how === 'evenodd' ? 1 : 0), p, x, y) : this._has('F ' + (y === 'evenodd' ? 1 : 0), null, p, x); }
    isPointInStroke(p, x, y) { return p instanceof Path2D ? this._has('S 0', p, x, y) : this._has('S 0', null, p, x); }
    _has(what, p, x, y) {
      x = +x; y = +y;
      const d = this._path(p);
      if (!real(x + y) || !d) return false;
      this._ready(2); tell2d();
      return !!host(19, this.canvas._no + ' ' + what + ' ' + x + ' ' + y + ' ' + d);
    }
    _write(kind, s, x, y, most) {
      x = +x; y = +y;
      if (!real(x + y) || most !== undefined && !(+most > 0)) return;
      const q = this._ready(kind === 'T' ? 1 : 2), t = this._s.T;
      if (this._out.T !== t) { this._out.T = t; q.push(t); }
      q.push(kind + x + ' ' + y + ' ' + (most === undefined ? 0 : +most) + ' ' + String(s).replace(/[\t\n\f\r]/g, ' '));
    }
    fillText(s, x, y, most) { this._write('T', s, x, y, most); }
    strokeText(s, x, y, most) { this._write('U', s, x, y, most); }
    measureText(s) {
      const k = this._s.T.slice(1) + '\n' + String(s).replace(/[\t\n\f\r]/g, ' ');
      let v = measures.get(k);
      if (!v) {
        const got = host(16, k);
        v = got ? JSON.parse(plainText(got)) : [String(s).length * 5, 0, String(s).length * 5, 7, 2, 9, 2];
        measures.set(k, v);
      }
      const t = new TextMetrics();
      [t.width, t.actualBoundingBoxLeft, t.actualBoundingBoxRight, t.actualBoundingBoxAscent, t.actualBoundingBoxDescent, t.fontBoundingBoxAscent, t.fontBoundingBoxDescent] = v;
      t.emHeightAscent = t.fontBoundingBoxAscent; t.emHeightDescent = t.fontBoundingBoxDescent; t.alphabeticBaseline = 0; t.hangingBaseline = v[5] * 0.8; t.ideographicBaseline = -v[6];
      return t;
    }
    drawImage(e, ...a) {
      if (a.length !== 2 && a.length !== 4 && a.length !== 8) throw new TypeError("Failed to execute 'drawImage'");
      a = a.map(Number);
      const d = drawable(e);
      if (!d || !a.every(real)) return;
      const k = d.thin || 1;
      const [sx, sy, sw, sh, x, y, w, h] = a.length === 8 ? a : [0, 0, d.w / k, d.h / k, a[0], a[1], a.length === 4 ? a[2] : d.w / k, a.length === 4 ? a[3] : d.h / k];
      if (!sw || !sh || !w || !h) return;
      this._ready(0).push('I' + sx * k + ' ' + sy * k + ' ' + sw * k + ' ' + sh * k + ' ' + x + ' ' + y + ' ' + w + ' ' + h + ' ' + d.name);
      if (d.shut) this.canvas._shut = true;
    }
    createLinearGradient(a, b, c, d) { return new CanvasGradient('l', lengths([a, b, c, d])); }
    createRadialGradient(a, b, r, c, d, s) { if (r < 0 || s < 0) throw new DOMException('The radius provided is less than 0.', 'IndexSizeError'); return new CanvasGradient('r', lengths([a, b, r, c, d, s])); }
    createConicGradient(a, x, y) { return new CanvasGradient('k', lengths([a, x, y])); }
    createPattern(e, how) {
      how = how === null || how === '' ? 'repeat' : String(how);
      const again = { repeat: '1 1', 'repeat-x': '1 0', 'repeat-y': '0 1', 'no-repeat': '0 0' }[how];
      if (!again) throw new DOMException("The provided type ('" + how + "') is not one of 'repeat', 'no-repeat', 'repeat-x', or 'repeat-y'.", 'SyntaxError');
      let d = drawable(e);
      if (!d) return null;
      // What may change later is kept as it is now.
      if (d.canvas || d.name[0] === 'v') { const b = copyOf(d); d = { name: 'b' + b.id, shut: d.shut, held: b }; }
      return new CanvasPattern(d, again);
    }
    createImageData(w, h) { return w instanceof ImageData ? new ImageData(w.width, w.height) : new ImageData(Math.abs(w), Math.abs(h)); }
    getImageData(x, y, w, h) {
      x = Math.trunc(x); y = Math.trunc(y); w = Math.trunc(w); h = Math.trunc(h);
      if (!w || !h) throw new DOMException('The source width or height is 0.', 'IndexSizeError');
      if (this.canvas._shut) throw new DOMException('The canvas has been tainted by cross-origin data.', 'SecurityError');
      if (w < 0) { x += w; w = -w; }
      if (h < 0) { y += h; h = -h; }
      tell2d();
      const got = host(15, this.canvas._no + ' ' + x + ' ' + y + ' ' + w + ' ' + h);
      return got ? new ImageData(new Uint8ClampedArray(got.buffer), w, h) : new ImageData(w, h);
    }
    putImageData(d, x, y, a, b, w, h) {
      if (!(d instanceof ImageData)) throw new TypeError('parameter 1 is not of type ImageData');
      if (a === undefined) { a = 0; b = 0; w = d.width; h = d.height; }
      if (w < 0) { a += w; w = -w; }
      if (h < 0) { b += h; h = -h; }
      tell2d();
      host(14, [this.canvas._no, Math.trunc(x), Math.trunc(y), d.width, Math.floor(a), Math.floor(b), Math.ceil(w), Math.ceil(h)].join(' '), new Uint8Array(d.data.buffer, d.data.byteOffset, d.data.byteLength));
    }
    setLineDash(d) {
      const all = [...d].map(Number);
      if (!all.every(v => real(v) && v >= 0)) return;
      this._s.dash = all.length % 2 ? [...all, ...all] : all;
      this._dashes();
    }
    _dashes() { const s = this._s; s.D = 'd' + s.dashed + (s.dash.some(v => v > 0) ? ' ' + s.dash.join(' ') : ''); }
    getLineDash() { return this._s.dash.slice(); }
    getContextAttributes() { return { alpha: !this._solid, colorSpace: 'srgb', desynchronized: false, willReadFrequently: false }; }
    drawFocusIfNeeded() { }
    get fillStyle() { return this._s.fill; }
    set fillStyle(v) { this._ink('fill', 'F', 'fc', v); }
    get strokeStyle() { return this._s.line; }
    set strokeStyle(v) { this._ink('line', 'S', 'sc', v); }
    _ink(name, out, kind, v) {
      if (v instanceof CanvasGradient || v instanceof CanvasPattern) { this._s[name] = v; return; }
      const c = colour(String(v));
      if (c) { this._s[name] = c[1]; this._s[out] = kind + c[0]; }
    }
    _shadow() { const s = this._s; s.H = 'h' + s.blur + ' ' + s.dx + ' ' + s.dy + ' ' + colour(s.shade)[0]; }
    get shadowColor() { return this._s.shade; }
    set shadowColor(v) { const c = colour(String(v)); if (c) { this._s.shade = c[1]; this._shadow(); } }
    _lines() { const s = this._s; s.L = 'l' + s.wide + ' ' + CAPS.indexOf(s.cap) + ' ' + JOINS.indexOf(s.join) + ' ' + s.most; }
    _letters() { const s = this._s; s.T = 't' + (parseFloat(s.letter) || 0) + ' ' + (parseFloat(s.word) || 0) + ' ' + s.align + ' ' + s.base + ' ' + (s.dir === 'rtl' ? 'rtl' : 'ltr') + '|' + s.font; }
    get font() { return this._s.font; }
    set font(v) {
      v = String(v).trim().replace(/\s+/g, ' ');
      const m = /^((?:[a-z\-]+ |[1-9]\d{0,3} )*)(?:(\d*\.?\d+)(px|pt|pc|in|cm|mm|q|em|rem|ex|ch|vw|vh|%)|(xx-small|x-small|small|medium|large|x-large|xx-large))(?: ?\/ ?[^ ]+)? (\S.*)$/i.exec(v);
      if (!m) return;
      const size = m[4] ? { 'xx-small': 9, 'x-small': 10, small: 13, medium: 16, large: 18, 'x-large': 24, 'xx-large': 32 }[m[4].toLowerCase()] : m[3].toLowerCase() === 'px' ? +m[2] : m[3] === 'em' ? m[2] * 10 : m[3] === '%' ? m[2] / 10 : pixels(m[2] + m[3]);
      this._s.font = m[1].replace(/\bnormal /g, '').replace(/\b400 /, '').replace(/\b700 /, 'bold ') + size + 'px ' + m[5];
      this._letters();
    }
  }
  const lengths = a => { a = a.map(Number); if (!a.every(real)) throw new TypeError('The provided double value is non-finite.'); return a; };
  const setting = (name, key, good, then) => Object.defineProperty(Canvas2D.prototype, name, { get() { return this._s[key]; }, set(v) { v = good(v); if (v === undefined) return; this._s[key] = v; if (then) this[then](); }, configurable: true, enumerable: true });
  const from0 = v => { v = +v; return real(v) && v >= 0 ? v : undefined; }, over0 = v => { v = +v; return real(v) && v > 0 ? v : undefined; }, any = v => { v = +v; return real(v) ? v : undefined; }, of = all => v => all.includes(v = String(v)) ? v : undefined;
  setting('globalAlpha', 'a', v => { v = +v; return v >= 0 && v <= 1 ? v : undefined; });
  setting('globalCompositeOperation', 'o', of(MIXES));
  setting('shadowBlur', 'blur', from0, '_shadow'); setting('shadowOffsetX', 'dx', any, '_shadow'); setting('shadowOffsetY', 'dy', any, '_shadow');
  setting('lineWidth', 'wide', over0, '_lines'); setting('miterLimit', 'most', over0, '_lines'); setting('lineCap', 'cap', of(CAPS), '_lines'); setting('lineJoin', 'join', of(JOINS), '_lines');
  setting('lineDashOffset', 'dashed', any, '_dashes');
  setting('imageSmoothingEnabled', 'i', v => !!v); setting('imageSmoothingQuality', 'q', of(['low', 'medium', 'high']));
  setting('textAlign', 'align', of(['start', 'end', 'left', 'right', 'center']), '_letters'); setting('textBaseline', 'base', of(['top', 'hanging', 'middle', 'alphabetic', 'ideographic', 'bottom']), '_letters'); setting('direction', 'dir', of(['ltr', 'rtl', 'inherit']), '_letters');
  setting('letterSpacing', 'letter', String, '_letters'); setting('wordSpacing', 'word', String, '_letters');
  setting('fontKerning', 'kern', of(['auto', 'normal', 'none'])); setting('textRendering', 'look', String); setting('fontVariantCaps', 'caps', String); setting('fontStretch', 'stretch', String);
  class TextMetrics { }
  class CanvasRenderingContext2D extends Canvas2D { }
  class OffscreenCanvasRenderingContext2D extends Canvas2D { }
  // Shows a picture, whole.
  class ImageBitmapRenderingContext {
    constructor(canvas) { this.canvas = canvas; }
    transferFromImageBitmap(b) {
      if (!b) { this.canvas._remake(); return; }
      const c = this.canvas;
      if (c.width !== b.width) c.width = b.width;
      if (c.height !== b.height) c.height = b.height;
      if (b._shut) c._shut = true;
      paintOn(c._no, drawable(b), b.width, b.height);
      b.close();
    }
  }
  // One picture on a new pen of a board, over what was there.
  function paintOn(id, d, w, h, at) {
    at = at || [0, 0, d.w, d.h];
    said2d.push('N' + id + ' ' + w + ' ' + h + ' 0', 'I' + at.join(' ') + ' 0 0 ' + w + ' ' + h + ' ' + d.name); board2d = 0;
  }
  function copyOf(d, at, w, h) {
    const b = newBoard(1, 1);
    paintOn(b.id, d, w || d.w, h || d.h, at);
    return b;
  }

  class ImageData {
    constructor(a, b, c, d) {
      if (ArrayBuffer.isView(a)) {
        const w = b | 0, h = c === undefined ? a.length / 4 / w : c | 0;
        if (!a.length || a.length % 4) throw new DOMException('The input data length is not a multiple of 4.', 'InvalidStateError');
        if (!w || a.length !== w * h * 4) throw new DOMException('The input data length is not equal to (4 * width * height).', 'IndexSizeError');
        this.data = a instanceof Uint8ClampedArray ? a : new Uint8ClampedArray(a.buffer, a.byteOffset, a.length); this.width = w; this.height = h;
      } else {
        a = Math.trunc(a); b = Math.trunc(b);
        if (!(a > 0 && b > 0)) throw new DOMException('The source width or height is zero or not a number.', 'IndexSizeError');
        if (a * b > 1 << 26) throw new RangeError('Out of memory at ImageData creation');
        this.width = a; this.height = b; this.data = new Uint8ClampedArray(a * b * 4);
      }
      this.colorSpace = 'srgb';
    }
  }
  class ImageBitmap {
    constructor(b, w, h, shut) { this._b = b; this.width = w; this.height = h; this._shut = !!shut; }
    close() { this._b = null; this.width = this.height = 0; }
    _copy() { return new ImageBitmap(this._b, this.width, this.height, this._shut); }
  }
  async function createImageBitmap(e, x, y, w, h, o) {
    if (typeof x === 'object' || x === undefined) { o = x; x = undefined; }
    let d;
    if (e instanceof Blob) {
      const b = newBoard(1, 1);
      tell2d();
      const got = host(20, String(b.id), e._held.bytes);
      if (!got) throw new DOMException('The source image could not be decoded.', 'InvalidStateError');
      const [bw, bh] = plainText(got).split(' ').map(Number);
      d = { name: 'b' + b.id, w: bw, h: bh, held: b };
    } else if (e instanceof ImageData) {
      const b = newBoard(e.width, e.height);
      tell2d();
      host(14, b.id + ' 0 0 ' + e.width + ' 0 0 ' + e.width + ' ' + e.height, new Uint8Array(e.data.buffer, e.data.byteOffset, e.data.byteLength));
      d = { name: 'b' + b.id, w: e.width, h: e.height, held: b };
    } else {
      d = drawable(e);
      if (!d) throw new DOMException('The provided element has not loaded.', 'InvalidStateError');
    }
    if (x === undefined) { x = 0; y = 0; w = d.w; h = d.h; }
    if (!w || !h) throw new RangeError('The crop rect width or height is 0.');
    if (w < 0) { x += w; w = -w; }
    if (h < 0) { y += h; h = -h; }
    o = o || {};
    const wide = Math.round(o.resizeWidth || (o.resizeHeight ? w * o.resizeHeight / h : w)), tall = Math.round(o.resizeHeight || (o.resizeWidth ? h * o.resizeWidth / w : h));
    if (d.held && !x && !y && w === d.w && h === d.h && wide === w && tall === h && o.imageOrientation !== 'flipY') return new ImageBitmap(d.held, w, h, d.shut);
    const b = newBoard(wide, tall);
    said2d.push('B' + b.id, ...(o.resizeQuality === 'pixelated' ? ['i0'] : []), ...(o.imageOrientation === 'flipY' ? ['m1 0 0 -1 0 ' + tall] : []), 'I' + [x, y, w, h, 0, 0, wide, tall, d.name].join(' ')); board2d = 0;
    tell2d();
    return new ImageBitmap(b, wide, tall, d.shut);
  }
  // What a canvas of the page and one out of sight have in common.
  const Drawn = {
    _context(kind, o, C2) {
      kind = String(kind);
      if (this._ctx) return this._kind === kind ? this._ctx : null;
      if (this._given) throw new DOMException('Cannot get context from a canvas that has transferred its control to offscreen.', 'InvalidStateError');
      if (kind === '2d') this._ctx = new C2(this, o && o.alpha === false);
      else if (kind === 'bitmaprenderer') this._ctx = new ImageBitmapRenderingContext(this);
      else return null;
      this._kind = kind;
      this._board();
      return this._ctx;
    },
    _board() {
      if (this._made) return;
      this._made = true;
      if (this instanceof Element) { this._no = this._id; unused.register(this, this._no); touch(this); } else if (!this._no) { this._no = ++boardNo; unused.register(this, this._no); }
      this._remake();
    },
    // Empty, and with nothing set.
    _remake() {
      if (!this._made) return;
      said2d.push('N' + this._no + ' ' + this.width + ' ' + this.height + ' ' + (this._ctx && this._ctx._solid ? 1 : 0)); board2d = 0;
      this._shut = false;
      if (this._ctx && this._ctx._reset) this._ctx._reset();
    },
    _file(type, quality) {
      if (this._shut) throw new DOMException('Tainted canvases may not be exported.', 'SecurityError');
      if (!this.width || !this.height) return null;
      this._board(); tell2d();
      type = String(type).toLowerCase() === 'image/jpeg' ? 'image/jpeg' : 'image/png';
      return [type, host(18, this._no + ' ' + type + ' ' + (typeof quality === 'number' ? quality : -1)) || new Uint8Array(0)];
    },
  };
  class HTMLCanvasElement extends HTMLElement {
    get width() { const v = parseInt(this.attrs.width); return v >= 0 ? v : 300; }
    set width(v) { this.setAttribute('width', Math.max(0, v | 0)); }
    get height() { const v = parseInt(this.attrs.height); return v >= 0 ? v : 150; }
    set height(v) { this.setAttribute('height', Math.max(0, v | 0)); }
    _changed(n, a, b) { super._changed(n, a, b); if (n === 'width' || n === 'height') this._remake(); }
    getContext(kind, o) { return this._context(kind, o, CanvasRenderingContext2D); }
    toDataURL(type, quality) { const f = this._file(type, quality); return f ? 'data:' + f[0] + ';base64,' + bin(f[1]) : 'data:,'; }
    toBlob(f, type, quality) { const got = this._file(type, quality); timer(f, 0, false, [got && new Blob([got[1]], { type: got[0] })]); }
    transferControlToOffscreen() {
      if (this._ctx || this._given) throw new DOMException('Cannot transfer control from a canvas that has a rendering context.', 'InvalidStateError');
      this._board(); this._given = true;
      const c = new OffscreenCanvas(this.width, this.height);
      c._no = this._no; c._made = true; c._of = this;
      return c;
    }
    captureStream() { return new MediaStream(); }
  }
  class OffscreenCanvas extends EventTarget {
    constructor(w, h) { super(); this._w = Math.max(0, Math.trunc(w) || 0); this._h = Math.max(0, Math.trunc(h) || 0); }
    get width() { return this._w; }
    set width(v) { this._w = Math.max(0, Math.trunc(v) || 0); this._remake(); }
    get height() { return this._h; }
    set height(v) { this._h = Math.max(0, Math.trunc(v) || 0); this._remake(); }
    getContext(kind, o) { return this._context(kind, o, OffscreenCanvasRenderingContext2D); }
    convertToBlob(o) { try { const f = this._file(o && o.type, o && o.quality); return f ? Promise.resolve(new Blob([f[1]], { type: f[0] })) : Promise.reject(new DOMException('The size of the canvas is zero.', 'IndexSizeError')); } catch (e) { return Promise.reject(e); } }
    transferToImageBitmap() {
      if (!this._ctx) throw new DOMException('Cannot transfer an ImageBitmap from an OffscreenCanvas with no context', 'InvalidStateError');
      const d = drawable(this), b = copyOf(d);
      if (this._ctx._s) { const s = this._ctx._s; said2d.push('B' + this._no, 'c0', 'm1 0 0 1 0 0', 'Z0 0 ' + this.width + ' ' + this.height); board2d = 0; this._ctx._out.m = this._ctx._out.clip = undefined; }
      return new ImageBitmap(b, d.w, d.h, d.shut);
    }
  }
  Object.assign(HTMLCanvasElement.prototype, Drawn); Object.assign(OffscreenCanvas.prototype, Drawn);
  tag('HTMLCanvasElement', 'canvas', null, HTMLCanvasElement);
  class MediaStream extends EventTarget { constructor() { super(); this.active = false; this.id = crypto.randomUUID(); } getTracks() { return []; } getAudioTracks() { return []; } getVideoTracks() { return []; } addTrack() { } removeTrack() { } }

  // ---- Making elements ----

  function make(name, ns) {
    if (ns && ns !== HTML_NS) {
      const e = new SVGElement(name);
      e._ns = ns;
      return e;
    }
    const d = definitions.get(name);
    if (d) {
      try { return create(new d.ctor(), d); } catch (e) { uncaught(e); }
    }
    return new (CLASS[name] || HTMLElement)(name);
  }
  const create = (e, d) => { e._def = d; return e; };

  // The sources of a `picture` changed.
  function againPicked(n) { const i = n.parentNode.childNodes.find(e => e instanceof HTMLImageElement); if (i && i._pic) { i._load(); touch(i); } }

  // An element, with what is inside it, has come into the page or left it.
  function arrived(n) {
    if (!(n instanceof Element)) return;
    if (n.localName === 'script' && !n._ran) scriptAdded(n);
    else if (n instanceof HTMLImageElement) n._load();
    else if (n.localName === 'source' && n.parentNode && n.parentNode.localName === 'picture') againPicked(n);
    else if (n.localName === 'link' && !n._ran && n.attrs.href) { n._ran = true; later(n, 'load'); }
    if (definitions.size) {
      if (!n._def && definitions.has(n.localName)) upgrade(n, definitions.get(n.localName));
      else if (n._def) connected(n);
    }
    if (n.shadow) for (const k of n.shadow.childNodes.slice()) arrived(k);
    if (n.childNodes.length) for (const k of n.childNodes.slice()) arrived(k);
  }
  function connected(n) {
    if (n._in || !n.connectedCallback) return;
    n._in = true;
    try { n.connectedCallback(); } catch (e) { uncaught(e); }
  }
  function departed(n) {
    if (!(n instanceof Element)) return;
    if (n._in) {
      n._in = false;
      try { if (n.disconnectedCallback) n.disconnectedCallback(); } catch (e) { uncaught(e); }
    }
    if (n.shadow) n.shadow.childNodes.forEach(departed);
    n.childNodes.forEach(departed);
  }
  function upgrade(n, d) {
    n._def = d;
    Object.setPrototypeOf(n, d.ctor.prototype);
    upgrading = n;
    try { new d.ctor(); } catch (e) { uncaught(e); n._def = null; return; } finally { upgrading = null; }
    if (n.attributeChangedCallback) for (const a of d.observed) if (has(n.attrs, a)) { try { n.attributeChangedCallback(a, null, n.attrs[a], null); } catch (e) { uncaught(e); } }
    connected(n);
  }
  const waiting = new Map();
  const customElements = {
    define(name, ctor, o) {
      if (!/^[a-z][^A-Z\s]*-[^A-Z\s]*$/.test(name)) throw new DOMException("'" + name + "' is not a valid custom element name", 'SyntaxError');
      if (definitions.has(name)) throw new DOMException("'" + name + "' has already been defined", 'NotSupportedError');
      const observed = [...(ctor.observedAttributes || [])].map(a => String(a).toLowerCase());
      const d = { ctor, observed };
      definitions.set(name, d); tagOf.set(ctor, name);
      if (!(o && o.extends)) for (const e of gather(document, e => e.localName === name)) if (!e._def) upgrade(e, d);
      const w = waiting.get(name);
      if (w) { waiting.delete(name); w.done(ctor); }
    },
    get: name => (definitions.get(name) || {}).ctor,
    getName: ctor => tagOf.get(ctor) || null,
    whenDefined(name) {
      if (definitions.has(name)) return Promise.resolve(definitions.get(name).ctor);
      let w = waiting.get(name);
      if (!w) { w = {}; w.promise = new Promise(r => { w.done = r; }); waiting.set(name, w); }
      return w.promise;
    },
    upgrade(root) { for (const e of [root, ...gather(root, () => true)]) if (e instanceof Element && !e._def && definitions.has(e.localName)) upgrade(e, definitions.get(e.localName)); },
  };

  // ---- The document ----

  class Document extends Node {
    get nodeType() { return 9; }
    get nodeName() { return '#document'; }
    get documentElement() { return this.childNodes.find(e => e instanceof Element) || null; }
    _part(name) { const h = this.documentElement; return h && h.childNodes.find(e => e.localName === name) || null; }
    get body() { return this._part('body'); }
    set body(v) { const b = this.body; if (b) b.replaceWith(v); else this.documentElement.appendChild(v); }
    get head() { return this._part('head'); }
    get title() { const t = gather(this, e => e.localName === 'title' && !e._ns, true)[0]; return t ? t.textContent.trim().replace(/\s+/g, ' ') : ''; }
    set title(v) { let t = gather(this, e => e.localName === 'title' && !e._ns, true)[0]; if (!t) { t = make('title'); (this.head || this.documentElement).appendChild(t); } t.textContent = v; }
    createElement(t) { return make(String(t).toLowerCase()); }
    createElementNS(ns, t) { return make(String(t).replace(/^.*:/, ''), ns); }
    createTextNode(t) { return new Text(t); }
    createDocumentFragment() { return new Fragment(); }
    createComment(t) { return new Comment(t); }
    createCDATASection(t) { return new Text(t); }
    createProcessingInstruction(_, t) { return new Comment(t); }
    createAttribute(name) { return { name, value: '' }; }
    createEvent(k) { return new (kinds[k.replace(/s$/, '')] || kinds[k.replace(/^HTML/, '')] || Event)(''); }
    createRange() { return new Range(); }
    createTreeWalker(root, show, filter) { return new TreeWalker(root, show, filter); }
    createNodeIterator(root, show, filter) { return new TreeWalker(root, show, filter, true); }
    importNode(n, deep) { const c = n.cloneNode(deep); if (definitions.size) customElements.upgrade(c); return c; }
    adoptNode(n) { n.remove(); return n; }
    getElementById(id) {
      id = String(id);
      const known = ids.get(id);
      if (known && known.attrs.id === id && this.contains(known)) return known;
      const e = gather(this, x => x.attrs.id === id, true)[0] || null;
      if (e) ids.set(id, e);
      return e;
    }
    getElementsByName(n) { return gather(this, e => e.attrs.name === n); }
    elementsFromPoint(x, y) { if (!(x >= 0 && y >= 0 && x < view.width && y < view.height)) return []; const got = ask(8, Math.floor(x) + ' ' + Math.floor(y)); const all = (got || '').split(',').map(k => byId.get(+k)).filter(Boolean); const top = all[0] || this.body, out = []; for (let n = top; n instanceof Element; n = n.parentNode || (n instanceof ShadowRoot ? n.host : null)) out.push(n); return out; }
    elementFromPoint(x, y) { return this.elementsFromPoint(x, y)[0] || null; }
    // In the middle of the page's reading, right after the script that writes.
    write(...html) {
      const nodes = parseHTML(html.join(''));
      if (this.currentScript && this.currentScript.parentNode && this.currentScript.closest('body')) this.currentScript.after(...nodes);
      else if (this.body) this.body.append(...nodes);
    }
    writeln(...html) { this.write(...html, '\n'); }
    open() { return this; }
    close() { }
    get cookie() { return Object.entries(jar).map(([k, v]) => k + '=' + v).join('; '); }
    set cookie(line) {
      const [pair, ...rest] = String(line).split(';');
      const at = pair.indexOf('=');
      if (at < 1) return;
      const name = pair.slice(0, at).trim();
      const until = /expires=([^;]*)/i.exec(rest.join(';'));
      if (/max-age=\s*(0|-)/i.test(rest.join(';')) || (until && Date.parse(until[1]) < Date.now())) delete jar[name];
      else jar[name] = pair.slice(at + 1).trim();
      if (cookies.length < 100) cookies.push(String(line));
    }
    get location() { return loc; }
    set location(v) { loc.href = v; }
    get defaultView() { return window; }
    get URL() { return pageURL; }
    get documentURI() { return pageURL; }
    get domain() { return parseURL(pageURL).hostname; }
    get referrer() { return above ? above.url : ''; }
    get forms() { return gather(this, e => e.localName === 'form'); }
    get images() { return gather(this, e => e.localName === 'img'); }
    get links() { return gather(this, e => e.localName === 'a' && e.attrs.href !== undefined); }
    get scripts() { return gather(this, e => e.localName === 'script'); }
    get styleSheets() { return list(gather(this, e => e.localName === 'style' || (e.localName === 'link' && e.rel === 'stylesheet')).map(e => e.sheet).filter(Boolean)); }
    get adoptedStyleSheets() { return this._sheets || (this._sheets = []); }
    set adoptedStyleSheets(v) { this._sheets = [...v]; touch(this); }
    get activeElement() { return this._focus && this._focus.isConnected ? this._focus : this.body; }
    get scrollingElement() { return this.documentElement; }
    get doctype() { return { name: 'html', publicId: '', systemId: '', nodeType: 10 }; }
    get implementation() { return { createHTMLDocument: t => parseDocument('<title>' + escape(t || '') + '</title>'), createDocument: () => parseDocument(''), hasFeature: () => true }; }
    get timeline() { return { currentTime: now() }; }
    hasFocus() { return true; }
    execCommand(name, ui, value) { return command(name, value); }
    queryCommandSupported(n) { n = String(n).toLowerCase(); return n in COMMANDS || n in CHANGES; }
    queryCommandEnabled(n) { return this.queryCommandSupported(n) && (!!selection._live || n === 'copy'); }
    queryCommandState(n) { return commandState(n); }
    queryCommandValue(n) { return commandValue(n); }
    queryCommandIndeterm() { return false; }
    getSelection() { return selection; }
    getAnimations() { return [...moving]; }
    startViewTransition(f) { const d = Promise.resolve(typeof f === 'function' ? f() : f && f.update && f.update()); return { finished: d, ready: d, updateCallbackDone: d, skipTransition() { } }; }
    exitFullscreen() { return leaveFull(); }
    webkitExitFullscreen() { leaveFull(); }
    _copy() { const d = new Document(); return d; }
  }
  const ids = new Map();
  Object.assign(Document.prototype, { compatMode: 'CSS1Compat', characterSet: 'UTF-8', charset: 'UTF-8', contentType: 'text/html', visibilityState: 'visible', hidden: false, designMode: 'off', fullscreenElement: null, webkitFullscreenElement: null, fullscreenEnabled: true, webkitFullscreenEnabled: true, pictureInPictureElement: null, currentScript: null, readyState: 'complete', dir: '', prerendering: false, wasDiscarded: false });
  // Typefaces scripts make: they become rules of the page.
  const DESCR = { style: 'font-style', weight: 'font-weight', stretch: 'font-stretch', unicodeRange: 'unicode-range', display: 'font-display' };
  class FontFace {
    constructor(family, source, d) {
      this.family = String(family); this.status = 'unloaded'; this._d = d || {};
      for (const k in DESCR) this[k] = this._d[k] || (k == 'unicodeRange' ? 'U+0-10FFFF' : 'normal');
      if (typeof source != 'string') {
        const b = new Uint8Array(source.buffer || source, source.byteOffset || 0, source.byteLength);
        let s = ''; for (let i = 0; i < b.length; i += 8192) s += String.fromCharCode.apply(null, b.subarray(i, i + 8192));
        source = 'url(data:font/ttf;base64,' + btoa(s) + ')';
      }
      this._src = source; this.loaded = new Promise(done => { this._done = done; });
    }
    load() { this.status = 'loaded'; this._done(this); return this.loaded; }
    _rule() { let r = '@font-face{font-family:"' + this.family.replace(/^["']|["']$/g, '') + '";src:' + this._src; for (const k in DESCR) if (this._d[k]) r += ';' + DESCR[k] + ':' + this._d[k]; return r + '}'; }
  }
  globalThis.FontFace = FontFace;
  class FontFaceSet extends EventTarget {
    constructor() { super(); this._all = new Map(); this.status = 'loaded'; this.ready = Promise.resolve(this); }
    get size() { return this._all.size; }
    add(f) {
      if (this._all.has(f)) return this;
      const st = document.createElement('style'); st.textContent = f._rule();
      this._all.set(f, st); (document.head || document.documentElement).appendChild(st); f.load();
      return this;
    }
    delete(f) { const st = this._all.get(f); if (st) st.remove(); return this._all.delete(f); }
    clear() { for (const f of [...this._all.keys()]) this.delete(f); }
    has(f) { return this._all.has(f); }
    load() { return Promise.resolve([...this._all.keys()]); }
    check() { return true; }
    forEach(g) { this._all.forEach((_, f) => g(f, f, this)); }
    values() { return this._all.keys(); }
    [Symbol.iterator]() { return this._all.keys(); }
  }
  globalThis.FontFaceSet = FontFaceSet;
  let faces;
  Object.defineProperty(Document.prototype, 'fonts', { get() { return faces = faces || new FontFaceSet(); }, configurable: true });

  // Walks the elements under `root` in order, without a call for each.
  function gather(root, test, first) {
    const out = [];
    const stack = [];
    let all = root.childNodes, i = 0;
    for (;;) {
      if (i >= all.length) { if (!stack.length) break; i = stack.pop(); all = stack.pop(); continue; }
      const n = all[i++];
      if (!(n instanceof Element)) continue;
      if (test(n)) { out.push(n); if (first) break; }
      if (n.childNodes.length) { stack.push(all, i); all = n.childNodes; i = 0; }
    }
    return named(out);
  }

  const lengthOf = n => n instanceof CharacterData ? n._data.length : n.childNodes.length;
  // Whether a place in the document is before (-1), at, or after another.
  function order(an, ao, bn, bo) {
    if (an === bn) return Math.sign(ao - bo);
    if (an.contains(bn)) { let c = bn; while (c.parentNode !== an) c = c.parentNode; return c._index < ao ? 1 : -1; }
    if (bn.contains(an)) return -order(bn, bo, an, ao);
    return an.compareDocumentPosition(bn) & 4 ? -1 : 1;
  }
  class Range {
    constructor() { this._sc = this._ec = document; this._so = this._eo = 0; }
    get startContainer() { return this._sc; }
    get endContainer() { return this._ec; }
    get startOffset() { return this._so; }
    get endOffset() { return this._eo; }
    get collapsed() { return this._sc === this._ec && this._so === this._eo; }
    get commonAncestorContainer() { let n = this._sc; while (n && !n.contains(this._ec)) n = n.parentNode; return n || document; }
    _check(n, o) { if (!(n instanceof Node)) throw new TypeError('Not a node'); if (o < 0 || o > lengthOf(n)) throw new DOMException('The offset ' + o + ' is larger than the node\'s length', 'IndexSizeError'); }
    setStart(n, o) { o >>>= 0; this._check(n, o); this._sc = n; this._so = o; if (n.getRootNode() !== this._ec.getRootNode() || order(n, o, this._ec, this._eo) > 0) { this._ec = n; this._eo = o; } this._tell(); }
    setEnd(n, o) { o >>>= 0; this._check(n, o); this._ec = n; this._eo = o; if (n.getRootNode() !== this._sc.getRootNode() || order(this._sc, this._so, n, o) > 0) { this._sc = n; this._so = o; } this._tell(); }
    _tell() { if (selection._r === this) picked(); }
    setStartBefore(n) { this.setStart(n.parentNode, n._index); }
    setStartAfter(n) { this.setStart(n.parentNode, n._index + 1); }
    setEndBefore(n) { this.setEnd(n.parentNode, n._index); }
    setEndAfter(n) { this.setEnd(n.parentNode, n._index + 1); }
    selectNode(n) { this.setStartBefore(n); this.setEndAfter(n); }
    selectNodeContents(n) { this.setStart(n, 0); this.setEnd(n, lengthOf(n)); }
    collapse(toStart) { if (toStart) { this._ec = this._sc; this._eo = this._so; } else { this._sc = this._ec; this._so = this._eo; } this._tell(); }
    cloneRange() { return span(this._sc, this._so, this._ec, this._eo); }
    comparePoint(n, o) { return order(n, o, this._sc, this._so) < 0 ? -1 : order(n, o, this._ec, this._eo) > 0 ? 1 : 0; }
    isPointInRange(n, o) { return n.getRootNode() === this._sc.getRootNode() && this.comparePoint(n, o) === 0; }
    intersectsNode(n) { const p = n.parentNode; if (!p) return true; const i = n._index; return order(p, i, this._ec, this._eo) < 0 && order(p, i + 1, this._sc, this._so) > 0; }
    compareBoundaryPoints(how, r) {
      const [a, b] = [[this._sc, this._so], [this._ec, this._eo], [this._ec, this._eo], [this._sc, this._so]][how], [c, d] = how === 0 || how === 1 ? [r._sc, r._so] : [r._ec, r._eo];
      return order(a, b, c, d);
    }
    deleteContents() { carve(this, false, false); this._tell(); }
    extractContents() { const f = carve(this, false, true); this._tell(); return f; }
    cloneContents() { return carve(this.cloneRange(), true, true); }
    insertNode(n) {
      const c = this._sc;
      const flat = this.collapsed, last = n instanceof Fragment ? n.lastChild : n;
      let ref;
      if (c instanceof Text) ref = this._so === 0 ? c : this._so >= c.length ? c.nextSibling : c.splitText(this._so); else ref = c.childNodes[this._so] || null;
      const p = c instanceof Text ? c.parentNode : c, first = n instanceof Fragment ? n.firstChild : n;
      if (ref === n) ref = n.nextSibling;
      p.insertBefore(n, ref);
      if (first && !(c instanceof Text && this._so > 0)) { this._sc = p; this._so = first._index; }
      if (last && (flat || this._ec === p)) { this._ec = p; this._eo = Math.max(last._index + 1, flat ? 0 : Math.min(this._eo, lengthOf(p))); }
      this._tell();
    }
    surroundContents(n) { const f = this.extractContents(); n.replaceChildren(); this.insertNode(n); n.append(f); this.selectNode(n); }
    createContextualFragment(html) { const f = new Fragment(); f.append(...parseHTML(String(html))); return f; }
    getBoundingClientRect() { const n = this._sc instanceof CharacterData ? this._sc : this._sc.childNodes[this._so] || this._sc; return (n instanceof Element ? n : n.parentElement || document.body).getBoundingClientRect(); }
    getClientRects() { return list([this.getBoundingClientRect()]); }
    detach() { }
    toString() {
      if (this._sc === this._ec && this._sc instanceof CharacterData) return this._sc._data.slice(this._so, this._eo);
      return textsIn(this).map(([t, a, b]) => t._data.slice(a, b)).join('');
    }
  }
  Object.assign(Range, { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 });
  function span(a, b, c, d) { const r = new Range(); r._sc = a; r._so = b; r._ec = c; r._eo = d; return r; }
  // The pieces of text in a range: [text, from, to].
  function textsIn(r) {
    const out = [], top = r.commonAncestorContainer;
    const see = n => {
      if (n instanceof Text) {
        const a = n === r._sc ? r._so : 0, b = n === r._ec ? r._eo : n.length;
        if (a < b && order(n, b, r._sc, r._so) > 0 && order(n, a, r._ec, r._eo) < 0) out.push([n, a, b]);
      } else if (n === top || !n.parentNode || r.intersectsNode(n)) for (const k of n.childNodes) see(k);
    };
    see(top);
    return out;
  }
  // Takes what a range holds out of the page, or copies it.
  function carve(r, keep, take) {
    const f = new Fragment(), { _sc: sn, _so: so, _ec: en, _eo: eo } = r;
    if (r.collapsed) return f;
    const part = (n, a, b, into) => {
      if (take) { const c = n.cloneNode(false); c._data = n._data.slice(a, b); into.append(c); }
      if (!keep) n.data = n._data.slice(0, a) + n._data.slice(b);
    };
    if (sn === en && sn instanceof CharacterData) { part(sn, so, eo, f); if (!keep) { r._ec = sn; r._eo = r._so = so; } return f; }
    const common = r.commonAncestorContainer;
    const under = n => { while (n.parentNode !== common) n = n.parentNode; return n; };
    const first = sn === common ? null : under(sn), last = en === common ? null : under(en);
    const mid = common.childNodes.slice(first ? first._index + 1 : so, last ? last._index : eo);
    const edge = (n, a, b, c, d) => {
      if (n instanceof CharacterData) return part(n, n === a ? b : 0, n === c ? d : n.length, f);
      const c0 = take ? n.cloneNode(false) : null, inner = carve(span(a, b, c, d), keep, take);
      if (take) { c0.append(inner); f.append(c0); }
    };
    if (first) edge(first, sn, so, first, lengthOf(first));
    for (const n of mid) { if (keep) f.append(n.cloneNode(true)); else if (take) f.append(n); else n.remove(); }
    if (last) edge(last, last, 0, en, eo);
    if (!keep) { if (first) { r._sc = r._ec = common; r._so = r._eo = first._index + 1; } else { r._ec = sn; r._eo = r._so = so; } }
    return f;
  }
  let pickedSoon = false;
  function picked() {
    if (pickedSoon) return;
    pickedSoon = true;
    timer(() => { pickedSoon = false; document.dispatchEvent(new Event('selectionchange')); }, 0, false, []);
  }
  class Selection {
    constructor() { this._r = null; this._back = false; }
    // The range, if it still is in the page.
    get _live() {
      const r = this._r;
      if (!r) return null;
      if (!r._sc.isConnected || !r._ec.isConnected) return (this._r = null);
      r._so = Math.min(r._so, lengthOf(r._sc)); r._eo = Math.min(r._eo, lengthOf(r._ec));
      return r;
    }
    get rangeCount() { return this._live ? 1 : 0; }
    get isCollapsed() { const r = this._live; return !r || r.collapsed; }
    get type() { const r = this._live; return !r ? 'None' : r.collapsed ? 'Caret' : 'Range'; }
    get direction() { return this.isCollapsed ? 'none' : this._back ? 'backward' : 'forward'; }
    get anchorNode() { const r = this._live; return r ? this._back ? r._ec : r._sc : null; }
    get anchorOffset() { const r = this._live; return r ? this._back ? r._eo : r._so : 0; }
    get focusNode() { const r = this._live; return r ? this._back ? r._sc : r._ec : null; }
    get focusOffset() { const r = this._live; return r ? this._back ? r._so : r._eo : 0; }
    get baseNode() { return this.anchorNode; } get baseOffset() { return this.anchorOffset; }
    get extentNode() { return this.focusNode; } get extentOffset() { return this.focusOffset; }
    getRangeAt(i) { const r = this._live; if (i || !r) throw new DOMException('0 is not a valid index', 'IndexSizeError'); return r; }
    getComposedRanges() { const r = this._live; return r ? [r] : []; }
    addRange(r) { if (!this._live && r._sc.isConnected) { this._r = r; this._back = false; picked(); } }
    removeRange(r) { if (this._r === r) this.removeAllRanges(); }
    removeAllRanges() { if (this._r) { this._r = null; picked(); } }
    empty() { this.removeAllRanges(); }
    collapse(n, o) { if (!n) return this.removeAllRanges(); this.setBaseAndExtent(n, o || 0, n, o || 0); }
    setPosition(n, o) { this.collapse(n, o); }
    collapseToStart() { const r = this.getRangeAt(0); this.collapse(r._sc, r._so); }
    collapseToEnd() { const r = this.getRangeAt(0); this.collapse(r._ec, r._eo); }
    extend(n, o) { this.setBaseAndExtent(this.anchorNode || n, this.anchorOffset, n, o || 0); }
    selectAllChildren(n) { this.setBaseAndExtent(n, 0, n, lengthOf(n)); }
    setBaseAndExtent(a, b, c, d) {
      const r = new Range();
      r._check(a, b); r._check(c, d);
      if (!a.isConnected || !c.isConnected) return;
      this._back = order(a, b, c, d) > 0;
      const now = this._back ? span(c, d, a, b) : span(a, b, c, d), old = this._r;
      if (old && old._sc === now._sc && old._so === now._so && old._ec === now._ec && old._eo === now._eo) return;
      this._r = now;
      const h = hostOf(c);
      if (h && document._focus !== h && !(document._focus instanceof Control)) focus(h);
      picked();
    }
    containsNode(n, partly) { const r = this._live; return !!r && (partly ? r.intersectsNode(n) : order(n.parentNode, n._index, r._sc, r._so) >= 0 && order(n.parentNode, n._index + 1, r._ec, r._eo) <= 0); }
    deleteFromDocument() { const r = this._live; if (r) r.deleteContents(); }
    modify(how, where, what) {
      if (!this._live) return;
      const dir = /^(backward|left)$/.test(where) ? -1 : 1;
      if (how === 'move' && !this.isCollapsed) return dir < 0 ? this.collapseToStart() : this.collapseToEnd();
      const to = step(this.focusNode, this.focusOffset, dir, what === 'word', hostOf(this.focusNode) || document.body);
      if (!to) return;
      if (how === 'extend') this.extend(to[0], to[1]); else this.collapse(to[0], to[1]);
    }
    toString() {
      const r = this._live;
      if (!r) return '';
      let out = '', was = null;
      for (const [t, a, b] of textsIn(r)) {
        const block = blockOf(t, document.body);
        if (was && was !== block) out += '\n';
        was = block;
        const s = t._data.slice(a, b);
        out += keepsSpace(t) ? s : s.replace(/[ \t\r\n]+/g, ' ');
      }
      return out;
    }
  }
  const selection = new Selection();

  // ---- Writing in the page itself (contenteditable) ----

  const editable = e => e.attrs && e.attrs.contenteditable !== undefined ? e.attrs.contenteditable.toLowerCase() !== 'false' : null;
  // The element around a place that can be written in, all of it.
  function hostOf(n) {
    let host = null;
    for (; n && n !== document; n = n.parentNode) { const e = n instanceof Element ? editable(n) : null; if (e === false) return host; if (e) host = n; }
    return host || (document.designMode === 'on' ? document.body : null);
  }
  const BLOCK = /^(address|article|aside|blockquote|body|center|dd|details|dialog|div|dl|dt|fieldset|figcaption|figure|footer|form|h[1-6]|header|hr|li|main|nav|ol|p|pre|section|summary|table|tbody|td|tfoot|th|thead|tr|ul)$/;
  const isBlock = n => n instanceof Element && BLOCK.test(n.localName);
  const blockOf = (n, host) => { while (n && n !== host && !isBlock(n)) n = n.parentNode; return n || host; };
  const keepsSpace = n => { const e = n instanceof Element ? n : n.parentElement; return !!e && /^(pre|break)/.test(getComputedStyle(e).whiteSpace || ''); };
  const whole = n => n instanceof Element && (/^(br|img|hr|video|audio|canvas|iframe|svg|input|button|select|textarea|object|embed|math)$/.test(n.localName) || editable(n) === false);
  // What a caret can be next to: texts, and what counts as one letter.
  function leaves(host) {
    const out = [];
    const see = n => {
      if (n instanceof Text) { if (n._data && (/[^ \t\r\n]/.test(n._data) || !(isBlock(n.previousSibling) || isBlock(n.nextSibling) || n.parentNode.childNodes.length === 1) || keepsSpace(n))) out.push(n); }
      else if (whole(n)) out.push(n);
      else if (n instanceof Element && !/^(script|style|template)$/.test(n.localName)) for (const k of n.childNodes) see(k);
    };
    for (const k of host.childNodes) see(k);
    return out;
  }
  const before = n => [n.parentNode, n._index], after = n => [n.parentNode, n._index + 1];
  // Where a letter, as people see one, ends or starts.
  function letterEnd(s, at, dir) {
    const one = i => { const c = s.codePointAt(i); return c > 0xffff ? 2 : 1; };
    const joins = c => (c >= 0x300 && c < 0x370) || c === 0x200d || (c >= 0xfe00 && c <= 0xfe0f) || (c >= 0x1f3fb && c <= 0x1f3ff) || (c >= 0x20d0 && c < 0x2100);
    if (dir > 0) {
      let i = at + one(at);
      while (i < s.length && (joins(s.codePointAt(i)) || s.charCodeAt(i - 1) === 0x200d)) i += one(i);
      return i;
    }
    const back = i => (i > 1 && (s.charCodeAt(i - 1) & 0xfc00) === 0xdc00 ? i - 2 : i - 1);
    let i = back(at);
    while (i > 0 && (joins(s.codePointAt(i)) || s.charCodeAt(i - 1) === 0x200d)) i = back(i);
    return i;
  }
  // The place a letter, or a word, away; null at the ends.
  function step(n, o, dir, word, host) {
    const all = leaves(host);
    let i;
    if (!(n instanceof Text)) {
      const k = n.childNodes[dir > 0 ? o : o - 1];
      i = dir > 0 ? all.findIndex(l => order(l.parentNode, l._index, n, o) >= 0) : all.findLastIndex(l => order(l.parentNode, l._index + 1, n, o) <= 0);
      if (i < 0) return null;
      const l = all[i];
      if (blockOf(l, host) !== blockOf(k && isBlock(k) ? k : n, host)) return dir > 0 ? l instanceof Text ? [l, 0] : before(l) : l instanceof Text ? [l, l.length] : l.localName === 'br' ? before(l) : after(l);
      if (!(l instanceof Text)) return dir > 0 ? after(l) : before(l);
      n = l; o = dir > 0 ? 0 : l.length;
    } else i = all.indexOf(n);
    const s = n._data, soft = !keepsSpace(n), blank = c => /[ \t\r\n]/.test(c);
    if (word) {
      const m = dir > 0 ? /^[^\p{L}\p{N}_]*[\p{L}\p{N}_]*/u.exec(s.slice(o)) : /[\p{L}\p{N}_]*[^\p{L}\p{N}_]*$/u.exec(s.slice(0, o));
      if (m && m[0]) return [n, o + dir * m[0].length];
    } else if (dir > 0 ? o < s.length : o > 0) {
      let to = letterEnd(s, o, dir);
      if (soft && blank(s[dir > 0 ? o : o - 1])) while (dir > 0 ? to < s.length && blank(s[to]) : to > 0 && blank(s[to - 1])) to += dir;
      return [n, to];
    }
    const l = i < 0 ? null : all[i + dir];
    if (!l) return null;
    if (blockOf(l, host) !== blockOf(n, host)) return l instanceof Text ? [l, dir > 0 ? 0 : l.length] : dir > 0 || l.localName === 'br' ? before(l) : after(l);
    if (!(l instanceof Text)) return dir > 0 ? after(l) : before(l);
    return step(l, dir > 0 ? 0 : l.length, dir, word, host) || [l, dir > 0 ? l.length : 0];
  }
  // An empty block needs something to be as tall as a line.
  function fill(b) { if (!b.textContent && !gather(b, whole, true).length) { b.replaceChildren(document.createElement('br')); return true; } return false; }
  // Deletes a range, joining the blocks it leaves cut.
  function wipe(r, host) {
    const a = blockOf(r._sc, host), b = blockOf(r._ec, host);
    r.deleteContents();
    let at = [r._sc, r._so];
    if (a !== b && a !== host && b !== a && b.isConnected && !a.contains(b)) {
      const end = lengthOf(a);
      if (b !== host && !b.contains(a)) { const kids = b.childNodes.slice(); if (a.textContent && kids.length === 1 && kids[0].localName === 'br') kids[0].remove(); else a.append(...kids); let e = b; while (e !== host && !e.textContent && !gather(e, whole, true).length) { const p = e.parentNode; e.remove(); e = p; } }
      else { const more = []; for (let n = a.nextSibling; n && !isBlock(n); n = n.nextSibling) more.push(n); a.append(...more); }
      at = [a, end];
    } else if (a === host && b !== host && b.isConnected) { const kids = b.childNodes.slice(), i = b._index; b.replaceWith(...kids); at = [host, i]; }
    if (fill(a.isConnected ? a : host)) at = [a.isConnected ? a : host, 0];
    // In the text next to it, where typing goes on.
    const [n, o] = at;
    if (!(n instanceof Text)) { const p = n.childNodes[o - 1], q = n.childNodes[o]; if (p instanceof Text) at = [p, p.length]; else if (q instanceof Text) at = [q, 0]; }
    selection.collapse(at[0], at[1]);
  }
  function putText(text, host) {
    let r = selection._live;
    if (!r.collapsed) { wipe(r, host); r = selection._live; }
    let n = r._sc, o = r._so;
    if (!(n instanceof Text)) {
      const p = n.childNodes[o - 1], q = n.childNodes[o];
      if (p instanceof Text) { n = p; o = p.length; }
      else if (q instanceof Text) { n = q; o = 0; }
      else {
        const t = new Text('');
        n.insertBefore(t, q || null);
        if (q && q.localName === 'br' && !q.nextSibling && !(p && p.localName === 'br')) q.remove();
        n = t; o = 0;
      }
    }
    const s = n._data;
    let head = s.slice(0, o);
    if (!keepsSpace(n)) {
      text = text.replace(/[\t\r\n]/g, ' ').replace(/ {2}/g, ' \u00a0');
      if (text[0] === ' ' && /[^\s]\u00a0$/.test(head)) { head = head.slice(0, -1) + ' '; text = '\u00a0' + text.slice(1); }
      else if (text[0] === ' ' && (!head || /[ \u00a0]$/.test(head))) text = '\u00a0' + text.slice(1);
      else if (text[0] !== ' ' && /[^\s]\u00a0$/.test(head)) head = head.slice(0, -1) + ' ';
      if (text.endsWith(' ') && !s.slice(o)) text = text.slice(0, -1) + '\u00a0';
    }
    n.data = head + text + s.slice(o);
    selection.collapse(n, head.length + text.length);
  }
  function putBreak(host) {
    let r = selection._live;
    if (!r.collapsed) { wipe(r, host); r = selection._live; }
    if (keepsSpace(r._sc)) {
      const last = !r._sc.nextSibling && r._so === lengthOf(r._sc);
      return putText(last && !/\n$/.test(r._sc.textContent) ? '\n\n' : '\n', host), last && selection.collapse(selection.focusNode, selection.focusOffset - (selection.focusNode._data.endsWith('\n\n') ? 1 : 0));
    }
    const br = document.createElement('br');
    r.insertNode(br);
    if (!br.nextSibling || isBlock(br.nextSibling) || (br.nextSibling instanceof Text && !br.nextSibling._data && !br.nextSibling.nextSibling)) br.after(document.createElement('br'));
    selection.collapse(br.parentNode, br._index + 1);
  }
  let paragraph = 'div';
  function putParagraph(host) {
    let r = selection._live;
    if (!r.collapsed) { wipe(r, host); r = selection._live; }
    let b = blockOf(r._sc, host);
    if (b === host || /^(td|th|body)$/.test(b.localName)) {
      // The line it is in becomes a block of its own.
      const top = b;
      let n = r._sc, i = r._so;
      while (n !== top) { i = n._index; n = n.parentNode; }
      const kids = top.childNodes;
      let from = Math.min(i, kids.length), to = from;
      if (r._sc !== top) to = from + 1;
      while (from > 0 && !isBlock(kids[from - 1])) from--;
      while (to < kids.length && !isBlock(kids[to])) to++;
      const at = [r._sc, r._so], line = kids.slice(from, to), next = kids[to] || null;
      b = document.createElement(paragraph);
      top.insertBefore(b, next);
      const o = at[0] === top ? at[1] - from : at[1];
      b.append(...line);
      selection.collapse(at[0] === top ? b : at[0], Math.min(o, lengthOf(at[0] === top ? b : at[0])));
      r = selection._live;
    }
    if (b.localName === 'pre') return putBreak(host);
    if (b.localName === 'li' && !b.textContent.trim() && !gather(b, e => whole(e) && e.localName !== 'br', true).length) {
      // An empty item ends its list.
      const l = b.parentNode, p = document.createElement(paragraph), rest = l.childNodes.slice(b._index + 1);
      p.append(document.createElement('br'));
      l.after(p);
      if (rest.some(n => n instanceof Element)) { const m = l.cloneNode(false); m.append(...rest); p.after(m); }
      b.remove();
      if (!l.children.length) l.remove();
      return selection.collapse(p, 0);
    }
    const tail = span(r._sc, r._so, b, lengthOf(b)).extractContents();
    const next = /^h[1-6]$/.test(b.localName) && !tail.textContent ? document.createElement(paragraph) : b.cloneNode(false);
    next.removeAttribute('id');
    next.append(tail);
    b.after(next);
    fill(b); fill(next);
    const first = leaves(next)[0];
    if (first instanceof Text) selection.collapse(first, 0); else selection.collapse(next, 0);
  }
  function putHTML(html, host) {
    const r = selection._live;
    if (!r.collapsed) wipe(r, host);
    const f = new Fragment();
    f.append(...(typeof html === 'string' ? parseHTML(html) : html));
    for (const e of gather(f, e => /^(script|style|meta|link|title)$/.test(e.localName))) e.remove();
    const last = f.lastChild;
    if (!last) return;
    let here = selection._live;
    if (f.childNodes.some(isBlock)) {
      // Blocks go between blocks.
      const b = blockOf(here._sc, host);
      if (b !== host && b.localName !== 'li' && !/^t[dh]$/.test(b.localName)) {
        const tail = span(here._sc, here._so, b, lengthOf(b)).extractContents();
        b.after(f);
        if (tail.textContent) { const c = b.cloneNode(false); c.append(tail); last.after(c); }
        if (!b.textContent && !gather(b, e => whole(e) && e.localName !== 'br', true).length) b.remove();
        here = null;
      }
    }
    if (here) here.insertNode(f);
    const end = leaves(last).pop() || last;
    selection.collapse(...(end instanceof Text ? [end, end.length] : end === last && end instanceof Element && !whole(end) ? [end, lengthOf(end)] : after(end)));
  }
  // Pieces of a range as texts of their own, whole.
  function cutTexts(r) {
    const keep = [];
    for (const [t, a, b] of textsIn(r)) {
      if (!/\S/.test(t._data) && !keepsSpace(t) && (isBlock(t.previousSibling) || isBlock(t.nextSibling))) continue;
      let n = t;
      if (b < n.length) n.splitText(b);
      if (a > 0) n = n.splitText(a);
      keep.push(n);
    }
    return keep;
  }
  const STYLES = { bold: ['b', /^(b|strong)$/], italic: ['i', /^(i|em)$/], underline: ['u', /^u$/], strikethrough: ['s', /^(s|strike|del)$/], subscript: ['sub', /^sub$/], superscript: ['sup', /^sup$/], code: ['code', /^code$/] };
  const LOOK = { forecolor: 'color', backcolor: 'background-color', hilitecolor: 'background-color', fontname: 'font-family', fontsize: 'font-size' };
  const SIZES = ['', 'x-small', 'small', 'medium', 'large', 'x-large', 'xx-large', 'xxx-large'];
  const around = (n, host, test) => { for (n = n instanceof Element ? n : n.parentNode; n && n !== host; n = n.parentNode) if (n instanceof Element && test(n)) return n; return null; };
  // Takes `n` out of the element `a` around it, which stays around the rest.
  function outOf(n, a) {
    const l = a.cloneNode(false), r = a.cloneNode(false);
    l.append(span(a, 0, ...before(n)).extractContents());
    r.append(span(...after(n), a, lengthOf(a)).extractContents());
    if (l.textContent || gather(l, whole, true).length) a.before(l);
    if (r.textContent || gather(r, whole, true).length) a.after(r);
    a.replaceWith(...a.childNodes.slice());
  }
  function format(name, value, host) {
    const r = selection._live;
    if (!r) return false;
    const flat = r.collapsed;
    let texts;
    if (flat) {
      // For what will be typed.
      const t = new Text('\u200b');
      r.insertNode(t);
      texts = [t];
    } else texts = cutTexts(r);
    if (!texts.length) return false;
    const inline = STYLES[name];
    if (inline || name === 'removeformat' || name === 'unlink') {
      const test = name === 'unlink' ? e => e.localName === 'a' : inline ? e => inline[1].test(e.localName) : e => /^(b|strong|i|em|u|s|strike|del|sub|sup|code|font|span|mark|small|big)$/.test(e.localName);
      const all = !inline || texts.every(t => around(t, host, test));
      for (const t of texts) {
        if (all) { let a; while ((a = around(t, host, test))) outOf(t, a); }
        else if (!around(t, host, test)) { const e = document.createElement(inline[0]); t.replaceWith(e); e.append(t); }
      }
    } else {
      for (const t of texts) {
        const e = document.createElement(name === 'createlink' ? 'a' : 'span');
        if (name === 'createlink') { const a = around(t, host, e => e.localName === 'a'); if (a) { a.setAttribute('href', value); continue; } e.setAttribute('href', value); }
        else e.style.setProperty(LOOK[name], name === 'fontsize' ? SIZES[value] || value : value);
        t.replaceWith(e); e.append(t);
      }
    }
    const [a, b] = [texts[0], texts[texts.length - 1]];
    if (flat) selection.collapse(a, 1); else selection.setBaseAndExtent(a, 0, b, b.length);
    return true;
  }
  // The blocks what is chosen lies in.
  function blocks(host) {
    const r = selection._live;
    if (blockOf(r._sc, host) === host && !host.childNodes.some(isBlock)) { const b = document.createElement(paragraph), [n, o] = [r._sc, r._so]; b.append(...host.childNodes.slice()); host.append(b); selection.collapse(n === host ? b : n, o); return [b]; }
    const all = r.collapsed ? [blockOf(r._sc, host)] : [...new Set(textsIn(r).map(t => blockOf(t[0], host)))];
    return all.filter(b => b !== host);
  }
  const same = f => { const r = selection._live, s = [r._sc, r._so, r._ec, r._eo]; f(); if (s[0].isConnected && s[2].isConnected) selection.setBaseAndExtent(s[0], Math.min(s[1], lengthOf(s[0])), s[2], Math.min(s[3], lengthOf(s[2]))); };
  function reblock(name, host) {
    same(() => { for (const b of blocks(host)) if (b.localName !== 'li') { const n = document.createElement(name); n.append(...b.childNodes.slice()); b.replaceWith(n); } });
    return true;
  }
  function relist(name, host) {
    const all = blocks(host);
    if (!all.length) return false;
    same(() => {
      if (all.every(b => b.localName === 'li' && b.parentNode.localName === name)) {
        for (const b of all) { const l = b.parentNode, p = document.createElement(paragraph), rest = l.childNodes.slice(b._index + 1); p.append(...b.childNodes.slice()); l.after(p); if (rest.some(n => n instanceof Element)) { const m = l.cloneNode(false); m.append(...rest); p.after(m); } b.remove(); if (!l.children.length) l.remove(); }
        return;
      }
      if (all.every(b => b.localName === 'li')) { for (const l of new Set(all.map(b => b.parentNode))) { const n = document.createElement(name); n.append(...l.childNodes.slice()); l.replaceWith(n); } return; }
      const l = document.createElement(name);
      all[0].before(l);
      for (const b of all) { const i = document.createElement('li'); i.append(...b.childNodes.slice()); l.append(i); b.remove(); }
    });
    return true;
  }
  // What was there before each change, to go back.
  const past = new WeakMap();
  const pathTo = (n, host) => { const p = []; for (; n !== host; n = n.parentNode) { if (!n.parentNode) return null; p.unshift(n._index); } return p; };
  const snap = host => { const r = selection._live; return { kids: host.childNodes.map(n => n.cloneNode(true)), a: r && pathTo(r._sc, host), b: r && r._so }; };
  function remember(host, kind) {
    let p = past.get(host);
    if (!p) past.set(host, p = { back: [], forth: [], kind: '', at: 0 });
    const t = now();
    if (kind !== p.kind || kind !== 'insertText' || t - p.at > 1500 || !p.back.length) { p.back.push(snap(host)); if (p.back.length > 100) p.back.shift(); }
    p.kind = kind; p.at = t; p.forth = [];
  }
  function goBack(host, from, to) {
    const p = past.get(host);
    if (!p || !p[from].length) return false;
    p[to].push(snap(host)); p.kind = '';
    const s = p[from].pop();
    host.replaceChildren(...s.kids);
    let n = host;
    for (const i of s.a || []) n = n.childNodes[i] || n;
    selection.collapse(n, Math.min(s.b || 0, lengthOf(n)));
    return true;
  }
  // One change to what is written, unless the page makes it itself.
  function write(type, data, more) {
    let r = selection._live;
    const host = r && hostOf(r._sc);
    if (!host) return false;
    if (r.collapsed && !(r._sc instanceof Text)) { const at = nearest(r._sc, r._so); if (host.contains(at[0])) selection.collapse(at[0], at[1]); r = selection._live; }
    const o = Object.assign({ bubbles: true, cancelable: true, composed: true, isTrusted: true, inputType: type, data: data === undefined ? null : data, view: window }, more);
    let gone = r;
    const dir = /Backward$/.test(type) ? -1 : 1;
    if (/^delete(Content|Word|SoftLine)/.test(type) && r.collapsed) {
      const to = step(r._sc, r._so, dir, /Word/.test(type), host);
      if (!to) { if (!host.dispatchEvent(Object.assign(new InputEvent('beforeinput', o), { getTargetRanges: () => [r] }))) return true; return false; }
      gone = dir < 0 ? span(to[0], to[1], r._sc, r._so) : span(r._sc, r._so, to[0], to[1]);
    }
    const ev = new InputEvent('beforeinput', o);
    ev.getTargetRanges = () => [gone.cloneRange()];
    if (!host.dispatchEvent(ev)) return true;
    if (!selection._live || !host.isConnected) return true;
    if (type !== 'historyUndo' && type !== 'historyRedo') remember(host, type);
    switch (type) {
      case 'insertText': case 'insertReplacementText': putText(String(data), host); break;
      case 'insertParagraph': putParagraph(host); break;
      case 'insertLineBreak': putBreak(host); break;
      case 'insertFromPaste': case 'insertHTML':
        if (more && more.html) putHTML(more.html, host);
        else String(data).replace(/\r\n?/g, '\n').replace(/\n$/, '').split('\n').forEach((l, i) => { if (i) { if (/^plaintext/i.test(host.attrs.contenteditable) || keepsSpace(host)) putBreak(host); else putParagraph(host); } if (l) putText(l, host); });
        break;
      case 'historyUndo': if (!goBack(host, 'back', 'forth')) return false; break;
      case 'historyRedo': if (!goBack(host, 'forth', 'back')) return false; break;
      default: if (/^delete/.test(type)) wipe(gone, host);
    }
    host.dispatchEvent(new InputEvent('input', Object.assign(o, { cancelable: false })));
    return true;
  }
  const COMMANDS = {
    inserttext: v => write('insertText', v), inserthtml: v => write('insertHTML', null, { html: v }), insertparagraph: () => write('insertParagraph'), insertlinebreak: () => write('insertLineBreak'),
    insertimage: v => write('insertHTML', null, { html: '<img src="' + escape(v) + '">' }), inserthorizontalrule: () => write('insertHTML', null, { html: '<hr>' }),
    delete: () => write('deleteContentBackward'), forwarddelete: () => write('deleteContentForward'), undo: () => write('historyUndo'), redo: () => write('historyRedo'),
    selectall: () => { const h = selection._live && hostOf(selection._live._sc); selection.selectAllChildren(h || document.body); return true; },
    copy: () => clip('copy'), cut: () => clip('cut'), paste: () => false,
    defaultparagraphseparator: v => { paragraph = String(v).toLowerCase() === 'p' ? 'p' : 'div'; return true; }, stylewithcss: () => true, enableobjectresizing: () => true, enableinlinetableediting: () => true,
  };
  const KINDS = { bold: 'formatBold', italic: 'formatItalic', underline: 'formatUnderline', strikethrough: 'formatStrikeThrough', insertorderedlist: 'insertOrderedList', insertunorderedlist: 'insertUnorderedList' };
  const CHANGES = {
    formatblock: (h, v) => reblock(String(v).replace(/[<>]/g, '').toLowerCase(), h), insertorderedlist: h => relist('ol', h), insertunorderedlist: h => relist('ul', h),
    justifyleft: h => aligned(h, 'left'), justifycenter: h => aligned(h, 'center'), justifyright: h => aligned(h, 'right'), justifyfull: h => aligned(h, 'justify'),
    indent: h => { same(() => { for (const b of blocks(h)) { const q = document.createElement('blockquote'); b.before(q); q.append(b); } }); return true; },
    outdent: h => { same(() => { for (const b of blocks(h)) { const q = around(b.parentNode, h, e => e.localName === 'blockquote'); if (q) q.replaceWith(...q.childNodes.slice()); } }); return true; },
  };
  const aligned = (h, v) => { for (const b of blocks(h)) b.style.textAlign = v; return true; };
  for (const n of [...keysOf(STYLES), ...keysOf(LOOK), 'removeformat', 'unlink', 'createlink']) CHANGES[n] = (h, v) => format(n, v, h);
  function command(name, value) {
    name = String(name).toLowerCase();
    if (COMMANDS[name]) return COMMANDS[name](value);
    const r = selection._live, host = r && hostOf(r._sc);
    if (!CHANGES[name] || !host) return false;
    const o = { bubbles: true, cancelable: true, composed: true, inputType: KINDS[name] || 'format' + name, data: value === undefined ? null : value };
    if (!host.dispatchEvent(new InputEvent('beforeinput', o))) return true;
    remember(host, name);
    const did = CHANGES[name](host, value);
    if (did) host.dispatchEvent(new InputEvent('input', Object.assign(o, { cancelable: false })));
    return did;
  }
  function commandState(name) {
    const r = selection._live, i = STYLES[String(name).toLowerCase()];
    if (!r) return false;
    if (i) return !!around(r._sc, document.body, e => i[1].test(e.localName));
    const l = { insertorderedlist: 'ol', insertunorderedlist: 'ul' }[String(name).toLowerCase()];
    return !!l && !!around(r._sc, document.body, e => e.localName === l);
  }
  function commandValue(name) {
    const r = selection._live;
    name = String(name).toLowerCase();
    if (!r) return '';
    const e = r._sc instanceof Element ? r._sc : r._sc.parentNode;
    if (LOOK[name]) return getComputedStyle(e).getPropertyValue(LOOK[name]);
    if (name === 'formatblock') { const b = blockOf(e, hostOf(e) || document.body); return b && b !== hostOf(e) ? b.localName : ''; }
    return String(commandState(name));
  }
  class DataTransferItem {
    constructor(kind, type, held) { this.kind = kind; this.type = type; this._held = held; }
    getAsString(f) { if (this.kind === 'string') timer(() => f(this._held), 0, false, []); }
    getAsFile() { return this.kind === 'file' ? this._held : null; }
    webkitGetAsEntry() { return null; }
  }
  class DataTransferItemList {
    constructor() { this._all = []; }
    get length() { return this._all.length; }
    [Symbol.iterator]() { return this._all[Symbol.iterator](); }
    add(v, type) { const i = v instanceof File ? new DataTransferItem('file', v.type, v) : new DataTransferItem('string', String(type).toLowerCase(), String(v)); this[this._all.length] = i; this._all.push(i); return i; }
    remove(i) { this._put(this._all.filter((_, k) => k !== i)); }
    clear() { this._put([]); }
    _put(all) { for (let i = 0; i < this._all.length; i++) delete this[i]; this._all = all; all.forEach((x, i) => { this[i] = x; }); }
  }
  const dataKind = t => { t = String(t).toLowerCase(); return t === 'text' ? 'text/plain' : t === 'url' ? 'text/uri-list' : t; };
  class DataTransfer {
    constructor() { this.items = new DataTransferItemList(); this.dropEffect = 'none'; this.effectAllowed = 'all'; }
    get types() { const t = this.items._all.filter(i => i.kind === 'string').map(i => i.type); if (this.files.length) t.push('Files'); return t; }
    get files() { return list(this.items._all.filter(i => i.kind === 'file').map(i => i._held)); }
    getData(t) { t = dataKind(t); const i = this.items._all.find(i => i.kind === 'string' && i.type === t); return i ? i._held : ''; }
    setData(t, v) { t = dataKind(t); this.clearData(t); this.items.add(String(v), t); }
    clearData(t) { t = t === undefined ? t : dataKind(t); this.items._put(this.items._all.filter(i => i.kind !== 'string' || (t !== undefined && i.type !== t))); }
    setDragImage() { }
  }
  let marked = '';                 // where Point has the caret
  let toCopy = null;               // what is to go to the clipboard
  // Copies or cuts what is chosen, or lets the page do it.
  function clip(type) {
    const f = document._focus, field = f instanceof Control && f.selectionStart !== undefined ? f : null;
    const r = selection._live, host = r && hostOf(r._sc);
    const data = new DataTransfer(), at = field || host || (r && (r._sc instanceof Element ? r._sc : r._sc.parentNode)) || document.body;
    if (!at) return false;
    if (!at.dispatchEvent(new kinds.ClipboardEvent(type, { bubbles: true, cancelable: true, composed: true, clipboardData: data }))) { toCopy = data.getData('text/plain'); return true; }
    const text = field ? String(field.value).slice(field.selectionStart, field.selectionEnd) || field.value : selection.toString();
    if (!text) return false;
    toCopy = text;
    if (type === 'cut' && host && !field) write('deleteByCut');
    return true;
  }
  function paste(text) {
    const r = selection._live, host = r && hostOf(r._sc);
    const data = new DataTransfer();
    data.setData('text/plain', text);
    const at = host || document._focus || document.body;
    if (at && at.dispatchEvent(new kinds.ClipboardEvent('paste', { bubbles: true, cancelable: true, composed: true, isTrusted: true, clipboardData: data })) && host) write('insertFromPaste', text);
  }
  // What a key does to what is written, when the page leaves it alone.
  function typed(name, m) {
    const r = selection._live, host = r && hostOf(r._sc), f = document._focus;
    if (r && !r.collapsed && m.ctrlKey && !m.altKey && name.toLowerCase() === 'c' && !(f instanceof Control)) return clip('copy');
    if (!host || !f || !host.contains(f) || (f !== host && isControl(f))) return false;
    if (m.altKey && name.length > 1) return false;
    const word = m.ctrlKey, how = m.shiftKey ? 'extend' : 'move';
    if (m.ctrlKey && !m.altKey && name.length === 1) {
      switch (name.toLowerCase()) {
        case 'a': selection.selectAllChildren(host); return true;
        case 'b': command('bold'); return true;
        case 'i': command('italic'); return true;
        case 'u': command('underline'); return true;
        case 'z': write(m.shiftKey ? 'historyRedo' : 'historyUndo'); return true;
        case 'y': write('historyRedo'); return true;
        case 'c': clip('copy'); return true;
        case 'x': clip('cut'); return true;
      }
      return false;
    }
    switch (name) {
      case 'Backspace': write(word ? 'deleteWordBackward' : 'deleteContentBackward'); return true;
      case 'Delete': write(word ? 'deleteWordForward' : 'deleteContentForward'); return true;
      case 'Enter': write(m.shiftKey ? 'insertLineBreak' : 'insertParagraph'); return true;
      case 'Home': case 'End': if (!m.ctrlKey) return false; { const o = name === 'Home' ? 0 : lengthOf(host), to = nearest(host, o); if (m.shiftKey) selection.extend(to[0], to[1]); else selection.collapse(to[0], to[1]); } return true;
      case 'ArrowLeft': selection.modify(how, 'left', word ? 'word' : 'character'); return true;
      case 'ArrowRight': selection.modify(how, 'right', word ? 'word' : 'character'); return true;
    }
    if (name.length === 1 || (name.length === 2 && name.codePointAt(0) > 0xffff)) { write('insertText', name); return true; }
    return false;
  }
  // A place as Point counts, and back: [element, child, letters].
  const childAt = (p, i) => p.childNodes.slice(0, i).filter(k => !(k instanceof Comment)).length;
  function placeOf(n, o) {
    [n, o] = nearest(n, o);
    if (n instanceof Text) return n.parentNode instanceof Element ? [n.parentNode._id, childAt(n.parentNode, n._index), o] : null;
    if (!(n instanceof Element)) return null;
    const k = n.childNodes[o], l = n.childNodes[o - 1];
    if (k && k.localName === 'br') return [n._id, childAt(n, o), 0];
    if (l && l.localName === 'br') return [n._id, childAt(n, o - 1), 1];
    return [n._id, -1, 0];
  }
  // The same place, in a text when there is one there.
  function nearest(n, o) {
    for (let i = 0; i < 100; i++) {
      const k = n.childNodes[o], l = n.childNodes[o - 1];
      if (n instanceof CharacterData) break;
      if (k instanceof Text && (k._data || !l)) return [k, 0];
      if (l instanceof Text && !(k instanceof Element && isBlock(k) && !/\S/.test(l._data))) return [l, l.length];
      if ((k && k.localName === 'br') || (l && l.localName === 'br')) break;
      if (k instanceof Element && !whole(k)) { n = k; o = 0; continue; }
      if (l instanceof Element && !whole(l)) { n = l; o = lengthOf(l); continue; }
      break;
    }
    return [n, o];
  }
  function placeIn(id, ix, at) {
    const p = byId.get(id);
    if (!p) return null;
    if (ix < 0) return [p, 0];
    let i = -1;
    for (const k of p.childNodes) if (!(k instanceof Comment) && ++i === ix) return k instanceof Text ? [k, Math.min(at, k.length)] : [p, k._index + (at ? 1 : 0)];
    return [p, lengthOf(p)];
  }
  const NodeFilter = { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xffffffff, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128, SHOW_DOCUMENT: 256, SHOW_DOCUMENT_FRAGMENT: 1024 };
  class TreeWalker {
    constructor(root, show, filter, iterator) { this.root = root; this.currentNode = root; this.whatToShow = show === undefined || show === null ? 0xffffffff : show; this.filter = filter || null; this._first = !!iterator; }
    _test(n) {
      if (!(this.whatToShow >>> (n.nodeType - 1) & 1)) return 3;
      const f = this.filter;
      return !f ? 1 : +(typeof f === 'function' ? f(n) : f.acceptNode(n));
    }
    nextNode() {
      let n = this.currentNode, down = true;
      if (this._first) { this._first = false; if (this._test(n) === 1) return n; }
      for (;;) {
        if (down && n.childNodes.length) n = n.childNodes[0];
        else {
          while (n !== this.root && !n.nextSibling) { n = n.parentNode; if (!n) return null; }
          if (n === this.root) return null;
          n = n.nextSibling;
        }
        const r = this._test(n);
        if (r === 1) return (this.currentNode = n);
        down = r !== 2;
      }
    }
    previousNode() {
      let n = this.currentNode;
      while (n !== this.root) {
        const before = n.previousSibling;
        if (before) { n = before; while (n.childNodes.length) n = n.lastChild; } else n = n.parentNode;
        if (!n) return null;
        if (this._test(n) === 1) return (this.currentNode = n);
      }
      return null;
    }
    parentNode() { let n = this.currentNode; while (n && n !== this.root) { n = n.parentNode; if (n && this._test(n) === 1) return (this.currentNode = n); } return null; }
    _step(n, next) { while (n) { if (this._test(n) === 1) return (this.currentNode = n); n = n[next]; } return null; }
    firstChild() { return this._step(this.currentNode.firstChild, 'nextSibling'); }
    lastChild() { return this._step(this.currentNode.lastChild, 'previousSibling'); }
    nextSibling() { return this._step(this.currentNode.nextSibling, 'nextSibling'); }
    previousSibling() { return this._step(this.currentNode.previousSibling, 'previousSibling'); }
    get referenceNode() { return this.currentNode; }
    detach() { }
  }

  // ---- Reading and writing HTML ----

  const ENTITIES = { lt: '<', gt: '>', quot: '"', apos: "'", nbsp: '\u00a0', amp: '&', copy: '©', reg: '®', trade: '™', mdash: '—', ndash: '–', larr: '←', rarr: '→', uarr: '↑', darr: '↓', times: '×', middot: '·', bull: '•', hellip: '…', laquo: '«', raquo: '»', lsaquo: '‹', rsaquo: '›', lsquo: '‘', rsquo: '’', ldquo: '“', rdquo: '”', bdquo: '„', euro: '€', pound: '£', yen: '¥', cent: '¢', sect: '§', deg: '°', plusmn: '±', frac12: '½', para: '¶', shy: '\u00ad', zwj: '\u200d', zwnj: '\u200c', ensp: '\u2002', emsp: '\u2003', thinsp: '\u2009', agrave: 'à', aacute: 'á', acirc: 'â', atilde: 'ã', auml: 'ä', aring: 'å', aelig: 'æ', ccedil: 'ç', egrave: 'è', eacute: 'é', ecirc: 'ê', euml: 'ë', igrave: 'ì', iacute: 'í', icirc: 'î', iuml: 'ï', ntilde: 'ñ', ograve: 'ò', oacute: 'ó', ocirc: 'ô', otilde: 'õ', ouml: 'ö', oslash: 'ø', ugrave: 'ù', uacute: 'ú', ucirc: 'û', uuml: 'ü', szlig: 'ß', yacute: 'ý', Agrave: 'À', Aacute: 'Á', Auml: 'Ä', Aring: 'Å', AElig: 'Æ', Ccedil: 'Ç', Egrave: 'È', Eacute: 'É', Igrave: 'Ì', Ntilde: 'Ñ', Ograve: 'Ò', Ouml: 'Ö', Oslash: 'Ø', Ugrave: 'Ù', Uuml: 'Ü' };
  const decode = s => s.indexOf('&') < 0 ? s : s.replace(/&(?:#(x?[0-9a-fA-F]+)|([a-zA-Z][a-zA-Z0-9]*));?/g, (all, code, name) => {
    if (code) {
      const n = /^x/i.test(code) ? parseInt(code.slice(1), 16) : parseInt(code, 10);
      return n > 0 && n <= 0x10ffff ? String.fromCodePoint(n) : all;
    }
    return has(ENTITIES, name) ? ENTITIES[name] : all;
  });
  // What an opening tag closes when it is still open, up to a container.
  const ENDS = { p: 'p', li: 'li', dt: 'dt dd', dd: 'dt dd', tr: 'tr td th', td: 'td th', th: 'td th', tbody: 'tbody thead tr td th', tfoot: 'tbody thead tr td th', thead: 'caption colgroup', option: 'option', optgroup: 'option optgroup' };
  for (const k in ENDS) ENDS[k] = new Set(words(ENDS[k]));
  const BLOCKS = new Set(words('address article aside blockquote div dl fieldset footer form h1 h2 h3 h4 h5 h6 header hr main nav ol pre section table ul details figure figcaption'));
  const WALLS = new Set(words('ul ol dl table button select div section article body template td th'));
  const TOKEN = /<!--([\s\S]*?)(?:-->|$)|<[!?]([^>]*)>|<\/([a-zA-Z][^\s>\/]*)[^>]*>|<([a-zA-Z][^\s>\/]*)/g;
  // Where the tag that goes on at `from` has its ">": not one in quotes.
  const STOP = /[>"']/g;
  function tagEnd(html, from) {
    STOP.lastIndex = from;
    let m;
    while ((m = STOP.exec(html))) {
      if (m[0] === '>') return m.index;
      let i = m.index - 1;
      while (i > from && html.charCodeAt(i) <= 32) i--;
      const close = html[i] === '=' ? html.indexOf(m[0], m.index + 1) : -1;
      if (close > 0) STOP.lastIndex = close + 1;
    }
    return html.length;
  }
  const ATTR = /([^\s=\/][^\s=\/>]*)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g;
  const CASED = { viewbox: 'viewBox', preserveaspectratio: 'preserveAspectRatio', gradientunits: 'gradientUnits', gradienttransform: 'gradientTransform', clippathunits: 'clipPathUnits', pathlength: 'pathLength', textlength: 'textLength', patternunits: 'patternUnits', stddeviation: 'stdDeviation', refx: 'refX', refy: 'refY', markerwidth: 'markerWidth', markerheight: 'markerHeight' };
  const CASED_TAGS = { lineargradient: 'linearGradient', radialgradient: 'radialGradient', clippath: 'clipPath', foreignobject: 'foreignObject', textpath: 'textPath' };
  // The nodes of `html`, read inside `context`. `whole` for a whole page.
  function parseHTML(html, context, whole) {
    const root = new Fragment();
    const stack = [root];
    let top = root;
    const put = n => {
      const to = top.localName === 'template' ? top.content : top;
      if (to.childNodes === NONE) to.childNodes = list([]);
      n._at = to.childNodes.length; n.parentNode = to; to.childNodes.push(n);
    };
    const write = s => { if (s) put(new Text(decode(s))); };
    const pop = n => { stack.length = n; top = stack[n - 1]; };
    const svg = context instanceof SVGElement;
    TOKEN.lastIndex = 0;
    let last = 0, m;
    while ((m = TOKEN.exec(html))) {
      write(html.slice(last, m.index));
      last = TOKEN.lastIndex;
      if (m[1] !== undefined) { put(new Comment(m[1])); continue; }
      if (m[2] !== undefined) { if (!/^doctype/i.test(m[2])) put(new Comment((html[m.index + 1] === '?' ? '?' : '') + m[2])); continue; }
      const closing = m[3] !== undefined;
      let name = (closing ? m[3] : m[4]).toLowerCase();
      let inner = '';
      if (!closing) { const end = tagEnd(html, last); inner = html.slice(last, end); last = TOKEN.lastIndex = Math.min(html.length, end + 1); }
      if (closing) {
        name = CASED_TAGS[name] || name;
        for (let i = stack.length - 1; i > 0; i--) if (stack[i].localName === name) { pop(i); break; }
        continue;
      }
      const inSvg = (top._ns && top.localName !== 'foreignObject') || (svg && top === root);
      const ns = name === 'svg' || inSvg ? SVG_NS : name === 'math' ? 'http://www.w3.org/1998/Math/MathML' : null;
      if (!ns) {
        const ends = ENDS[name] || (BLOCKS.has(name) ? ENDS.p : null);
        if (ends) for (let i = stack.length - 1; i > 0; i--) {
          const t = stack[i].localName;
          if (ends.has(t)) { pop(i); if (name !== 'tr' && name !== 'tbody' && name !== 'tfoot') break; }
          else if (WALLS.has(t)) break;
        }
        if (whole && (name === 'html' || name === 'body' || name === 'head')) {
          const old = whole[name];
          if (name === 'body' && whole.at === undefined) whole.at = root.childNodes.length;
          if (old) { attributes(inner, old); continue; }
        }
        if (name === 'tr' && top.localName === 'table') { const b = new CLASS.tbody('tbody'); put(b); stack.push(b); top = b; }
      } else name = CASED_TAGS[name] || name;
      // One of the page's own gets its class when it comes into the page.
      const el = new (ns ? SVGElement : CLASS[name] || HTMLElement)(name);
      if (ns) el._ns = ns;
      const ends = attributes(inner, el);
      if (!whole) el._ran = name === 'script';
      el._parsed = true;
      put(el);
      if (ns ? ends : VOID.has(name)) continue;
      if (RAW.has(name) && !ns) {
        // Up to its own closing tag, whatever is written inside.
        const end = new RegExp('</' + name + '[\\s>/]', 'gi');
        end.lastIndex = last;
        const at = end.exec(html);
        let body = html.slice(last, at ? at.index : html.length);
        if (name === 'textarea') body = body.replace(/^\n/, '');
        if (body) { top = el; put(new Text(name === 'textarea' || name === 'title' ? decode(body) : body)); top = stack[stack.length - 1]; }
        last = at ? html.indexOf('>', at.index) + 1 || html.length : html.length;
        TOKEN.lastIndex = last;
        continue;
      }
      stack.push(el); top = el;
    }
    write(html.slice(last).replace(/<\/[a-zA-Z][^>]*$/, ""));
    const out = root.childNodes;
    for (const n of out) n.parentNode = null;
    return out === NONE ? [] : out.slice();
  }
  // Reads the attributes into `el`; whether the tag closes itself.
  function attributes(source, el) {
    if (!source) return false;
    ATTR.lastIndex = 0;
    let a;
    while ((a = ATTR.exec(source))) {
      let n = a[1];
      if (el._ns) n = CASED[n.toLowerCase()] || n; else n = n.toLowerCase();
      if (!has(el.attrs, n)) el.attrs[n] = decode(a[2] !== undefined ? a[2] : a[3] !== undefined ? a[3] : a[4] || '');
    }
    return /\/\s*$/.test(source);
  }
  // A whole page: <html>, <head> and <body> are there even if not written.
  function parseInto(doc, source) {
    const html = new (CLASS.html)('html'), head = new (CLASS.head)('head'), body = new (CLASS.body)('body');
    const parts = { html, head, body, at: undefined };
    const top = parseHTML(source, null, parts);
    const IN_HEAD = new Set(words('title meta link base script style template noscript'));
    let inBody = false;
    const h = [], b = [], before = [];
    for (let i = 0; i < top.length; i++) {
      const n = top[i];
      if (i >= parts.at) inBody = true;
      if (!inBody && n instanceof Comment) { (h.length ? h : before).push(n); continue; }
      if (!inBody && n instanceof Text && !n.data.trim()) { if (h.length) h.push(n); continue; }
      if (!inBody && n instanceof Element && IN_HEAD.has(n.localName) && !b.length) { h.push(n); continue; }
      inBody = true;
      b.push(n);
    }
    const fill = (e, l) => { e.childNodes = l.length ? list(l) : NONE; l.forEach((n, i) => { n.parentNode = e; n._at = i; }); };
    fill(head, h); fill(body, b); fill(html, [head, body]); fill(doc, [...before, html]);
    return doc;
  }
  const parseDocument = source => { const d = parseInto(new Document(), source); return d; };
  class DOMParser {
    parseFromString(s, type) {
      if (/xml|svg/.test(type) && !/xhtml/.test(type)) {
        const d = new Document(), n = parseHTML(s, new SVGElement('svg')).filter(x => !(x instanceof Text));
        d.childNodes = list(n); n.forEach((x, i) => { x.parentNode = d; x._at = i; });
        return d;
      }
      return parseDocument(s);
    }
  }
  class XMLSerializer { serializeToString(n) { return serialize(n, true); } }
  const escape = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/\u00a0/g, '&nbsp;');
  function serialize(n) {
    if (n instanceof Text) return escape(n._data);
    if (n instanceof Comment) return '<!--' + n._data + '-->';
    if (!(n instanceof Element)) return n.childNodes.map(serialize).join('');
    let s = '<' + n.localName;
    for (const k in n.attrs) s += ' ' + k + '="' + n.attrs[k].replace(/&/g, '&amp;').replace(/"/g, '&quot;') + '"';
    s += '>';
    if (VOID.has(n.localName) && !n._ns) return s;
    const kids = n.localName === 'template' ? n.content.childNodes : n.childNodes;
    for (const k of kids) s += RAW.has(n.localName) && !n._ns && k instanceof Text ? k._data : serialize(k);
    return s + '</' + n.localName + '>';
  }

  // ---- Selectors ----

  const cache = new Map();
  function splitTop(s, sep) {
    const out = [];
    let depth = 0, quote = '', last = 0;
    for (let i = 0; i < s.length; i++) {
      const c = s[i];
      if (c === '\\') { i++; continue; }
      if (quote) { if (c === quote) quote = ''; continue; }
      if (c === '"' || c === "'") quote = c;
      else if (c === '(' || c === '[') depth++;
      else if (c === ')' || c === ']') depth--;
      else if (c === sep && depth === 0) { out.push(s.slice(last, i)); last = i + 1; }
    }
    out.push(s.slice(last));
    return out;
  }
  const COMPOUND = /\s*([>+~])\s*|\s+|((?:\\[^]|\[(?:[^\]"']|"[^"]*"|'[^']*')*\]|\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\)|[^\s>+~\[(\\])+)/g;
  function parseSelector(source) {
    source = String(source);
    let all = cache.get(source);
    if (all) return all;
    all = splitTop(source, ',').map(one => {
      const chain = [];
      const re = new RegExp(COMPOUND.source, 'g');
      let m, comb = null;
      const s = one.trim();
      while ((m = re.exec(s))) {
        if (m[2]) { chain.push({ comb, tests: compound(m[2]) }); comb = ' '; }
        else if (m[1]) comb = m[1];
      }
      if (!chain.length || /[>+~]$/.test(s)) throw new DOMException("'" + source + "' is not a valid selector", 'SyntaxError');
      return chain;
    });
    if (cache.size > 2000) cache.clear();
    cache.set(source, all);
    return all;
  }
  const PART = /\*|([#.]?)((?:\\[^]|[\w\u0080-\uffff-])+)|\[\s*((?:\\[^]|[\w:-])+)\s*(?:([~^$*|]?=)\s*(?:"((?:\\[^]|[^"\\])*)"|'((?:\\[^]|[^'\\])*)'|([^\]\s]+))\s*[is]?\s*)?\]|::?([\w-]+)(?:\(((?:[^()]|\((?:[^()]|\([^()]*\))*\))*)\))?/g;
  const plain = s => s.replace(/\\([0-9a-fA-F]{1,6})\s?|\\([^])/g, (_, h, c) => h ? String.fromCodePoint(parseInt(h, 16) || 0xfffd) : c);
  const nth = arg => {
    const a = arg.replace(/\s/g, '').replace('odd', '2n+1').replace('even', '2n');
    const p = /^(?:([+-]?\d*)n)?([+-]?\d+)?$/.exec(a) || [];
    const k = p[1] === undefined ? 0 : p[1] === '' || p[1] === '+' ? 1 : p[1] === '-' ? -1 : +p[1], b = +(p[2] || 0);
    return i => k === 0 ? i === b : (i - b) % k === 0 && (i - b) / k >= 0;
  };
  const brothers = e => e.parentNode ? e.parentNode.childNodes.filter(n => n instanceof Element) : [e];
  const alike = e => brothers(e).filter(x => x.localName === e.localName);
  const PSEUDO = {
    'first-child': e => brothers(e)[0] === e, 'last-child': e => brothers(e).pop() === e, 'only-child': e => brothers(e).length === 1,
    'first-of-type': e => alike(e)[0] === e, 'last-of-type': e => alike(e).pop() === e, 'only-of-type': e => alike(e).length === 1,
    checked: e => e instanceof HTMLOptionElement ? e.selected : !!e.checked, disabled: e => isControl(e) && e.hasAttribute('disabled'), enabled: e => isControl(e) && !e.hasAttribute('disabled'),
    root: e => e === document.documentElement, empty: e => !e.childNodes.some(n => !(n instanceof Comment)), focus: e => document._focus === e, 'focus-visible': e => document._focus === e,
    'focus-within': e => !!document._focus && e.contains(document._focus), link: e => e.localName === 'a' && e.attrs.href !== undefined, 'any-link': e => e.localName === 'a' && e.attrs.href !== undefined,
    required: e => e.hasAttribute('required'), optional: e => isControl(e) && !e.hasAttribute('required'), defined: e => !e.localName.includes('-') || !!e._def, 'placeholder-shown': e => !!e.attrs.placeholder && !e.value,
    'read-only': e => !isControl(e) || e.hasAttribute('readonly'), 'read-write': e => isControl(e) && !e.hasAttribute('readonly'), target: e => !!e.id && '#' + e.id === loc.hash, open: e => e.hasAttribute('open'),
    valid: e => !e.validity || e.validity.valid, invalid: e => !!e.validity && !e.validity.valid,
  };
  function compound(source) {
    const tests = [];
    const re = new RegExp(PART.source, 'g');
    let m, used = 0;
    const wrong = () => new DOMException("'" + source + "' is not a valid selector", 'SyntaxError');
    while ((m = re.exec(source))) {
      if (m.index !== used) throw wrong();
      used = re.lastIndex;
      if (m[0] === '*') continue;
      if (m[2] !== undefined) {
        const name = plain(m[2]);
        if (m[1] === '#') tests.push(e => e.attrs.id === name);
        else if (m[1] === '.') tests.push(e => { const c = e.attrs.class; return !!c && (c === name || (c.includes(name) && c.split(/\s+/).includes(name))); });
        else { const low = name.toLowerCase(); tests.push(e => e.localName === low || e.localName === name); }
      } else if (m[3]) {
        const name = plain(m[3]), op = m[4], want = op && plain(m[5] !== undefined ? m[5] : m[6] !== undefined ? m[6] : m[7]);
        tests.push(e => {
          const v = e.getAttribute(name);
          if (v === null) return false;
          switch (op) {
            case undefined: return true;
            case '=': return v === want;
            case '^=': return want !== '' && v.startsWith(want);
            case '$=': return want !== '' && v.endsWith(want);
            case '*=': return want !== '' && v.includes(want);
            case '~=': return v.split(/\s+/).includes(want);
            default: return v === want || v.startsWith(want + '-');
          }
        });
      } else {
        const name = m[8].toLowerCase(), arg = m[9];
        if (name === 'not') { const inner = parseSelector(arg); tests.push((e, s) => !matchesList(e, inner, s)); }
        else if (name === 'is' || name === 'where' || name === 'matches') { const inner = parseSelector(arg); tests.push((e, s) => matchesList(e, inner, s)); }
        else if (name === 'has') { const rel = /^\s*[>+~]/.test(arg), inner = parseSelector(':scope ' + arg); tests.push(e => rel && !/^\s*>/.test(arg) ? matchesAfter(e, inner) : gather(e, x => matchesList(x, inner, e), true).length > 0); }
        else if (name === 'nth-child') { const f = nth(arg.split(' of ')[0]); tests.push(e => f(brothers(e).indexOf(e) + 1)); }
        else if (name === 'nth-last-child') { const f = nth(arg); tests.push(e => { const b = brothers(e); return f(b.length - b.indexOf(e)); }); }
        else if (name === 'nth-of-type') { const f = nth(arg); tests.push(e => f(alike(e).indexOf(e) + 1)); }
        else if (name === 'nth-last-of-type') { const f = nth(arg); tests.push(e => { const b = alike(e); return f(b.length - b.indexOf(e)); }); }
        else if (name === 'scope') tests.push((e, s) => e === s || (s === document && e === document.documentElement));
        else if (name === 'lang') tests.push(e => { const l = e.closest('[lang]'); return !!l && l.attrs.lang.startsWith(arg); });
        else if (has(PSEUDO, name)) tests.push(PSEUDO[name]);
        else if (/^(hover|active|visited|before|after|autofill|-|fullscreen|modal|popover-open|host|slotted|part|placeholder|selection|user-|indeterminate|default|in-range|out-of-range|current|playing|paused)/.test(name)) tests.push(() => false);
        else throw wrong();
      }
    }
    if (used !== source.length) throw wrong();
    return tests;
  }
  const matchesAfter = (e, inner) => { for (let n = e.nextElementSibling; n; n = n.nextElementSibling) if (matchesList(n, inner, e)) return true; return false; };
  function matchesChain(e, chain, i, scope) {
    if (!(e instanceof Element)) return false;
    for (const t of chain[i].tests) if (!t(e, scope)) return false;
    if (i === 0) return true;
    const comb = chain[i].comb;
    if (comb === '>') return matchesChain(e.parentNode, chain, i - 1, scope);
    if (comb === '+') return matchesChain(e.previousElementSibling, chain, i - 1, scope);
    for (let n = comb === '~' ? e.previousElementSibling : e.parentNode; n; n = comb === '~' ? n.previousElementSibling : n.parentNode)
      if (matchesChain(n, chain, i - 1, scope)) return true;
    return false;
  }
  const matchesList = (e, all, scope) => all.some(chain => matchesChain(e, chain, chain.length - 1, scope));
  function select(root, selector, first) {
    const all = parseSelector(selector);
    const id = /^#([\w-]+)$/.exec(selector);
    if (id && root === document && first) { const e = document.getElementById(id[1]); return e ? [e] : []; }
    return gather(root, e => matchesList(e, all, root), first);
  }

  // ---- Timers ----

  let timers = [];
  let nextTimer = 1;
  let frames = 0;
  function timer(fn, ms, every, args) {
    const id = nextTimer++;
    ms = Math.max(0, +ms || 0);
    timers.push({ id, at: Date.now() + ms, every: every ? Math.max(100, ms) : 0, fn, args });
    return id;
  }
  const clearTimer = id => { const i = timers.findIndex(t => t.id === id); if (i >= 0) timers.splice(i, 1); };
  function runOne(t) {
    if (t.every) t.at = Date.now() + t.every; else clearTimer(t.id);
    try { if (typeof t.fn === 'function') t.fn(...t.args); else (0, eval)(String(t.fn)); } catch (e) { uncaught(e); }
  }
  // The next one that is due. The engine calls it between the promises, as a
  // browser does, while there are more and there is time.
  function turn() {
    const at = Date.now();
    let due = null;
    for (const t of timers) if (t.at <= at && (!due || t.at < due.at)) due = t;
    if (!due) return false;
    runOne(due);
    // Point is to look at the page again.
    host(24, '');
    return true;
  }
  // For an engine that does not call `turn` by itself.
  function runTimers() {
    const at = Date.now();
    for (const t of timers.filter(t => t.at <= at).sort((a, b) => a.at - b.at).slice(0, 50)) if (timers.includes(t)) runOne(t);
  }
  // Drawing costs: a page that keeps moving by itself does it slowly.
  const frame = f => timer(() => f(now()), frames++ < 60 ? 16 : 1000, false, []);

  // ---- Bytes ----

  const { __utf8: toUtf8, __text: fromUtf8, __latin: toLatin, __host: host, __realm: realm, __script: execute } = globalThis;
  for (const n of ['__utf8', '__text', '__latin', '__host', '__realm', '__script']) delete globalThis[n];
  class TextEncoder {
    get encoding() { return 'utf-8'; }
    encode(s) { return toUtf8(s === undefined ? '' : String(s)); }
    encodeInto(s, to) { const b = this.encode(s).subarray(0, to.length); to.set(b); return { read: s.length, written: b.length }; }
  }
  const bytesOf = b => b instanceof Uint8Array ? b : b instanceof ArrayBuffer ? new Uint8Array(b) : ArrayBuffer.isView(b) ? new Uint8Array(b.buffer, b.byteOffset, b.byteLength) : new Uint8Array(0);
  function joined(all) {
    const out = new Uint8Array(all.reduce((n, b) => n + b.length, 0));
    let at = 0;
    for (const b of all) { out.set(b, at); at += b.length; }
    return out;
  }
  class TextDecoder {
    constructor(label, o) { this.encoding = String(label || 'utf-8').toLowerCase(); this.fatal = !!(o && o.fatal); this.ignoreBOM = !!(o && o.ignoreBOM); this._rest = []; }
    decode(input, o) {
      const b = this._rest.length ? joined([this._rest, bytesOf(input)]) : bytesOf(input);
      this._rest = [];
      if (/1252|8859|latin|ascii/.test(this.encoding)) return toLatin(b);
      if (/utf-?16/.test(this.encoding)) { let s = ''; for (let i = 0; i + 1 < b.length; i += 2) s += String.fromCharCode(b[i] | b[i + 1] << 8); return s; }
      // A character cut in two waits for its other half.
      let end = b.length;
      if (o && o.stream) {
        for (let k = 1; k <= 3 && k <= b.length; k++) {
          const c = b[b.length - k];
          if ((c & 0xc0) === 0x80) continue;
          if (c >= 0xc0 && (c >= 0xf0 ? 4 : c >= 0xe0 ? 3 : 2) > k) { end = b.length - k; this._rest = [...b.subarray(end)]; }
          break;
        }
      }
      const s = fromUtf8(end < b.length ? b.subarray(0, end) : b);
      const first = !this._begun;
      this._begun = !!(o && o.stream);
      return first && !this.ignoreBOM && s.charCodeAt(0) === 0xfeff ? s.slice(1) : s;
    }
  }
  const utf8 = toUtf8;
  // What a body or a file holds: text or bytes, each made from the other when asked for.
  class Held {
    constructor(v) { if (typeof v === 'string') this._s = v; else this._b = v; }
    get text() { if (this._s === undefined) this._s = new TextDecoder().decode(this._b); return this._s; }
    get bytes() { return this._b || (this._b = toUtf8(this._s)); }
    get plain() { return this._s !== undefined; }
  }
  // The same, of several parts.
  function gathered(parts) {
    const all = parts.map(p => p instanceof Blob ? p._held : new Held(p instanceof ArrayBuffer || ArrayBuffer.isView(p) ? bytesOf(p) : String(p)));
    if (all.length === 1) return all[0].plain ? all[0] : new Held(all[0].bytes.slice());
    return new Held(all.every(h => h.plain) ? all.map(h => h.text).join('') : joined(all.map(h => h.bytes)));
  }
  class Blob {
    constructor(parts, o) { this.type = String(o && o.type || '').toLowerCase(); this._held = gathered([...parts || []]); }
    get size() { return this._held.bytes.length; }
    text() { return Promise.resolve(this._held.text); }
    arrayBuffer() { return this.bytes().then(b => b.buffer); }
    bytes() { return Promise.resolve(this._held.bytes.slice()); }
    slice(a, b, type) { return new Blob([this._held.bytes.subarray(...sliced(this.size, a, b))], { type }); }
    stream() { return streamOf(this._held); }
  }
  const sliced = (n, a, b) => { const at = v => Math.max(0, Math.min(n, v < 0 ? n + v : v)); a = at(a || 0); return [a, Math.max(a, at(b === undefined ? n : b))]; };
  class File extends Blob { constructor(parts, name, o) { super(parts, o); this.name = String(name); this.webkitRelativePath = ''; this.lastModified = o && o.lastModified || Date.now(); } get lastModifiedDate() { return new Date(this.lastModified); } }
  class FileReader extends EventTarget {
    constructor() { super(); this.readyState = 0; this.result = null; this.error = null; }
    _done(b, make) {
      this.readyState = 1; const turn = this._turn = {};
      timer(() => {
        if (this._turn !== turn) return;
        this.result = make(b._held); this.readyState = 2;
        const o = { loaded: b.size, total: b.size, lengthComputable: true };
        for (const n of ['loadstart', 'progress', 'load', 'loadend']) this.dispatchEvent(new ProgressEvent(n, o));
      }, 1, false, []);
    }
    readAsText(b) { this._done(b, h => h.text); }
    readAsDataURL(b) { this._done(b, h => 'data:' + (b.type || 'application/octet-stream') + ';base64,' + btoa(toLatin(h.bytes))); }
    readAsArrayBuffer(b) { this._done(b, h => h.bytes.slice().buffer); }
    readAsBinaryString(b) { this._done(b, h => toLatin(h.bytes)); }
    abort() { this._turn = null; this.readyState = 2; this.dispatchEvent(new ProgressEvent('abort')); }
  }
  Object.assign(FileReader, { EMPTY: 0, LOADING: 1, DONE: 2 });
  const blobs = new Map();

  class ReadableStream {
    constructor(source) {
      this._chunks = []; this._waiting = []; this._state = 'open'; this.locked = false; this._source = source || {};
      const c = this._control = {
        enqueue: v => { const w = this._waiting.shift(); if (w) w.done({ value: v, done: false }); else this._chunks.push(v); },
        close: () => { this._state = 'closed'; for (const w of this._waiting.splice(0)) w.done({ value: undefined, done: true }); if (this._ended) this._ended(); },
        error: e => { this._state = 'failed'; this._error = e; for (const w of this._waiting.splice(0)) w.fail(e); },
        get desiredSize() { return 1; },
      };
      this._closed = new Promise(r => { this._ended = r; });
      try { const p = this._source.start && this._source.start(c); if (p && p.catch) p.catch(c.error); } catch (e) { c.error(e); }
    }
    _read() {
      if (this._chunks.length) return Promise.resolve({ value: this._chunks.shift(), done: false });
      if (this._state === 'closed') return Promise.resolve({ value: undefined, done: true });
      if (this._state === 'failed') return Promise.reject(this._error);
      const p = new Promise((done, fail) => this._waiting.push({ done, fail }));
      if (this._source.pull) Promise.resolve().then(() => this._source.pull(this._control)).catch(this._control.error);
      return p;
    }
    getReader() {
      if (this.locked) throw new TypeError('The stream is locked');
      this.locked = true;
      return { read: () => this._read(), cancel: r => this.cancel(r), releaseLock: () => { this.locked = false; }, closed: this._closed };
    }
    cancel(r) { this._control.close(); if (this._source.cancel) this._source.cancel(r); return Promise.resolve(); }
    tee() {
      const two = [0, 1].map(() => { let c; const s = new ReadableStream({ start(k) { c = k; } }); return [s, c]; });
      (async () => { for (;;) { const { value, done } = await this._read(); for (const [, c] of two) if (done) c.close(); else c.enqueue(value); if (done) return; } })().catch(e => two.forEach(([, c]) => c.error(e)));
      return [two[0][0], two[1][0]];
    }
    pipeTo(to) { const w = to.getWriter(); return (async () => { for (;;) { const { value, done } = await this._read(); if (done) return w.close(); await w.write(value); } })(); }
    pipeThrough(t) { this.pipeTo(t.writable).catch(report); return t.readable; }
    async *[Symbol.asyncIterator]() { for (;;) { const { value, done } = await this._read(); if (done) return; yield value; } }
  }
  class WritableStream {
    constructor(sink) { this._sink = sink || {}; if (this._sink.start) this._sink.start({ error() { } }); this.locked = false; }
    getWriter() {
      const s = this._sink;
      return { ready: Promise.resolve(), closed: Promise.resolve(), desiredSize: 1, write: v => Promise.resolve(s.write && s.write(v)), close: () => Promise.resolve(s.close && s.close()), abort: r => Promise.resolve(s.abort && s.abort(r)), releaseLock() { } };
    }
  }
  class TransformStream {
    constructor(t) {
      t = t || {};
      let c;
      this.readable = new ReadableStream({ start(k) { c = k; } });
      c.terminate = c.close;
      if (t.start) t.start(c);
      this.writable = new WritableStream({ write: v => t.transform ? t.transform(v, c) : c.enqueue(v), close: async () => { if (t.flush) await t.flush(c); c.close(); } });
    }
  }
  class TextDecoderStream extends TransformStream { constructor() { const d = new TextDecoder(); super({ transform: (v, c) => { const s = d.decode(v, { stream: true }); if (s) c.enqueue(s); } }); } }
  class TextEncoderStream extends TransformStream { constructor() { super({ transform: (v, c) => c.enqueue(utf8(v)) }); } }
  const streamOf = h => new ReadableStream({ start(c) { if (h.bytes.length) c.enqueue(h.bytes.slice()); c.close(); } });

  // ---- Requests ----

  let fetches = [];
  let nextFetch = 1;
  const bodies = new Map(); // those of bytes, until Point takes them
  const MOST_FETCHES = 400;
  const pending = new Map();

  class AbortSignal extends EventTarget {
    constructor() { super(); this.aborted = false; this.reason = undefined; }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    _abort(reason) { if (this.aborted) return; this.aborted = true; this.reason = reason === undefined ? new DOMException('The operation was aborted', 'AbortError') : reason; this.dispatchEvent(new Event('abort')); }
    static abort(r) { const s = new AbortSignal(); s._abort(r); return s; }
    static timeout(ms) { const s = new AbortSignal(); timer(() => s._abort(new DOMException('The operation timed out', 'TimeoutError')), ms, false, []); return s; }
    static any(all) { const s = new AbortSignal(); for (const o of all) { if (o.aborted) s._abort(o.reason); else o.addEventListener('abort', () => s._abort(o.reason)); } return s; }
  }
  class AbortController { constructor() { this.signal = new AbortSignal(); } abort(r) { this.signal._abort(r); } }

  class Headers {
    constructor(init) { this.map = {}; if (init) for (const [k, v] of init instanceof Headers ? Object.entries(init.map) : init[Symbol.iterator] ? init : Object.entries(init)) this.append(k, v); }
    set(k, v) { this.map[String(k).toLowerCase()] = String(v).trim(); }
    append(k, v) { k = String(k).toLowerCase(); this.map[k] = has(this.map, k) ? this.map[k] + ', ' + v : String(v).trim(); }
    delete(k) { delete this.map[String(k).toLowerCase()]; }
    get(k) { k = String(k).toLowerCase(); return has(this.map, k) ? this.map[k] : null; }
    has(k) { return has(this.map, String(k).toLowerCase()); }
    getSetCookie() { return []; }
    forEach(f, self) { for (const k in this.map) f.call(self, this.map[k], k, this); }
    keys() { return keysOf(this.map).values(); }
    values() { return valuesOf(this.map).values(); }
    entries() { return Object.entries(this.map).values(); }
    [Symbol.iterator]() { return this.entries(); }
  }
  // What a request's body holds, and the kind it says it is.
  function bodyOf(b) {
    if (b === null || b === undefined) return [null, ''];
    if (b instanceof URLSearchParams) return [new Held(b.toString()), 'application/x-www-form-urlencoded;charset=UTF-8'];
    if (b instanceof Blob) return [b._held, b.type];
    if (b instanceof FormData) {
      const mark = '----Point' + Math.random().toString(36).slice(2) + Math.random().toString(36).slice(2);
      const quoted = s => s.replace(/\r\n?|\n/g, '%0D%0A').replace(/"/g, '%22');
      const parts = [];
      for (const [k, v] of b.list) parts.push('--' + mark + '\r\nContent-Disposition: form-data; name="' + quoted(k) + '"' + (v instanceof Blob ? '; filename="' + quoted(v.name) + '"\r\nContent-Type: ' + (v.type || 'application/octet-stream') : '') + '\r\n\r\n', v, '\r\n');
      return [gathered([...parts, '--' + mark + '--\r\n']), 'multipart/form-data; boundary=' + mark];
    }
    if (b instanceof ArrayBuffer || ArrayBuffer.isView(b)) return [new Held(bytesOf(b).slice()), ''];
    return [new Held(String(b)), 'text/plain;charset=UTF-8'];
  }
  const nothing = new Held('');
  class Body {
    async _take() {
      if (this.bodyUsed || this._stream && this._stream.locked) throw new TypeError('body stream already read');
      if (this._held || !this._stream) { this.bodyUsed = !!this._held; return this._held || nothing; }
      this.bodyUsed = true;
      const all = [];
      for await (const c of this._stream) all.push(c);
      return gathered(all);
    }
    text() { return this._take().then(h => h.text); }
    json() { return this._take().then(h => JSON.parse(h.text)); }
    bytes() { return this._take().then(h => h.bytes.slice()); }
    arrayBuffer() { return this.bytes().then(b => b.buffer); }
    blob() { return this._take().then(h => { const b = new Blob([], { type: this.headers.get('content-type') || '' }); b._held = h; return b; }); }
    formData() {
      const type = this.headers.get('content-type') || '';
      return this._take().then(h => {
        const f = new FormData();
        const mark = /boundary="?([^";]+)/.exec(type);
        if (!mark) { for (const [k, v] of new URLSearchParams(h.text)) f.append(k, v); return f; }
        for (const part of toLatin(h.bytes).split('--' + mark[1]).slice(1, -1)) {
          const cut = part.indexOf('\r\n\r\n'), head = part.slice(0, cut), data = Uint8Array.from(part.slice(cut + 4, -2), c => c.charCodeAt(0));
          const at = n => { const m = new RegExp('[ ;]' + n + '="([^"]*)"').exec(head); return m && fromUtf8(Uint8Array.from(m[1], c => c.charCodeAt(0))); };
          const file = at('filename'), kind = /content-type: *([^\r]+)/i.exec(head);
          f.append(at('name'), file === null ? fromUtf8(data) : new File([data], file, { type: kind ? kind[1] : '' }));
        }
        return f;
      });
    }
    get body() { return this._stream || (this._held ? this._stream = streamOf(this._held) : null); }
  }
  class Request extends Body {
    constructor(input, init) {
      super();
      const from = input instanceof Request ? input : null;
      init = init || {};
      this.url = from ? from.url : resolve(String(input));
      this.method = String(init.method || (from && from.method) || 'GET').toUpperCase();
      this.headers = new Headers(init.headers || (from && from.headers));
      this.signal = init.signal || (from && from.signal) || new AbortSignal();
      const [h, type] = init.body !== undefined ? bodyOf(init.body) : from ? [from._held, ''] : [null, ''];
      this._held = h; this.bodyUsed = false;
      if (type && !this.headers.has('content-type')) this.headers.set('content-type', type);
      this.credentials = init.credentials || 'same-origin'; this.mode = init.mode || 'cors'; this.cache = init.cache || 'default'; this.redirect = init.redirect || 'follow'; this.referrer = 'about:client'; this.destination = ''; this.integrity = ''; this.keepalive = false; this.duplex = 'half';
    }
    clone() { return new Request(this); }
  }
  class Response extends Body {
    constructor(body, init) {
      super();
      init = init || {};
      this.status = init.status === undefined ? 200 : init.status; this.ok = this.status >= 200 && this.status < 300; this.statusText = init.statusText || '';
      this.headers = new Headers(init.headers); this.url = ''; this.redirected = false; this.type = 'basic'; this.bodyUsed = false;
      if (body instanceof ReadableStream) { this._stream = body; this._held = null; } else { const [h, type] = body instanceof Held ? [body, ''] : bodyOf(body); this._held = h; if (type && !this.headers.has('content-type')) this.headers.set('content-type', type); }
    }
    clone() { let b = this._held; if (!b && this._stream) [this._stream, b] = this._stream.tee(); const r = new Response(b, this); r.url = this.url; return r; }
    static json(v, init) { const r = new Response(JSON.stringify(v), init); r.headers.set('content-type', 'application/json'); return r; }
    static error() { const r = new Response(null); r.status = 0; r.ok = false; r.type = 'error'; return r; }
    static redirect(url, status) { return new Response(null, { status: status || 302, headers: { location: url } }); }
  }
  function dataOf(url) {
    const m = /^data:([^,]*?)(;base64)?,(.*)$/s.exec(url) || [, '', '', ''];
    return { status: 200, url, headers: { 'content-type': m[1] || 'text/plain' }, bytes: m[2] ? Uint8Array.from(atob(decodeURIComponent(m[3])), c => c.charCodeAt(0)) : toUtf8(decodeURIComponent(m[3])) };
  }
  function fetch(input, init) {
    return new Promise((done, fail) => {
      const r = new Request(input, init);
      if (r.signal.aborted) { fail(r.signal.reason); return; }
      if (r.url.startsWith('data:')) {
        const d = dataOf(r.url);
        done(new Response(d.bytes, { headers: d.headers }));
        return;
      }
      if (blobs.has(r.url)) { done(new Response(blobs.get(r.url))); return; }
      if (nextFetch > MOST_FETCHES + now() / 100) { fail(new TypeError('too many requests from one page')); return; }
      const id = nextFetch++;
      pending.set(id, { done, fail });
      r.signal.addEventListener('abort', () => { if (pending.delete(id)) { fetches = fetches.filter(f => f.id !== id); fail(r.signal.reason); } });
      const f = { id, url: r.url, method: r.method, headers: r.headers.map, all: r.credentials === 'include' };
      if (r._held) { if (r._held.plain) f.body = r._held.text; else { f.raw = true; bodies.set(id, r._held.bytes); } }
      fetches.push(f);
    });
  }
  function answer(id, status, body, headers, url) {
    const p = pending.get(id);
    if (!p) return;
    pending.delete(id);
    if (!status) { p.fail(new TypeError('Failed to fetch: ' + body)); return; }
    const r = new Response(status === 204 || status === 304 ? null : new Held(body), { status });
    r.headers = new Headers(headers); r.url = url;
    p.done(r);
  }
  class XMLHttpRequest extends EventTarget {
    constructor() { super(); this.readyState = 0; this.status = 0; this.statusText = ''; this.response = this.responseText = ''; this.responseType = ''; this.timeout = 0; this.withCredentials = false; this.upload = new EventTarget(); this.responseURL = ''; }
    open(method, url, later) { this._now = later === false; this._method = method; this._url = url; this._sent = new Headers(); this._got = null; this._step(1); }
    _step(n) { this.readyState = n; this.dispatchEvent(new Event('readystatechange')); }
    setRequestHeader(k, v) { this._sent.append(k, v); }
    getResponseHeader(k) { return this._got ? this._got.get(k) : null; }
    getAllResponseHeaders() { return this._got ? [...this._got].map(([k, v]) => k + ': ' + v + '\r\n').join('') : ''; }
    overrideMimeType(m) { this._mime = m; }
    send(body) {
      this._stop = new AbortController();
      const end = type => { this.dispatchEvent(new ProgressEvent(type, { loaded: this._size || 0, total: this._size || 0, lengthComputable: true })); this.dispatchEvent(new ProgressEvent('loadend')); };
      const come = (r, h) => {
        const k = this.responseType;
        this.status = r.status; this.responseURL = r.url; this._got = r.headers; this._size = h.plain ? h.text.length : h.bytes.length;
        this._step(2); this._step(3);
        if (k === '' || k === 'text') this.responseText = this.response = /x-user-defined/.test(this._mime) ? toLatin(h.bytes) : h.text;
        else if (k === 'json') { try { this.response = JSON.parse(h.text); } catch (_) { this.response = null; } }
        else this.response = k === 'arraybuffer' ? h.bytes.slice().buffer : k === 'blob' ? new Blob([h.bytes], { type: r.headers.get('content-type') || '' }) : parseDocument(h.text);
        this._step(4); end('load');
      };
      if (this._now) {
        const url = resolve(this._url), q = new Request(url, { method: this._method, body: /^(get|head)$/i.test(this._method) ? null : body, headers: this._sent });
        const r = /^data:/.test(url) ? dataOf(url) : waitFor(url, { method: q.method, headers: q.headers.map, body: q._held ? q._held.text : '', all: this.withCredentials });
        if (!r) { this._step(4); throw new DOMException("Failed to load '" + url + "'", 'NetworkError'); }
        come({ status: r.status, url: r.url, headers: new Headers(r.headers) }, new Held(r.bytes));
        return;
      }
      this.dispatchEvent(new ProgressEvent('loadstart'));
      fetch(this._url, { method: this._method, body: /^(get|head)$/i.test(this._method) ? null : body, headers: this._sent, signal: this._stop.signal, credentials: this.withCredentials ? 'include' : 'same-origin' }).then(r => r._take().then(h => come(r, h))).catch(e => { this.status = 0; this._step(4); end(this._stop.signal.aborted ? 'abort' : 'error'); });
    }
    get responseXML() { return this.responseText ? new DOMParser().parseFromString(this.responseText, 'text/xml') : null; }
    abort() { if (this._stop) this._stop.abort(); }
  }
  for (const c of [XMLHttpRequest]) Object.assign(c, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 }), Object.assign(c.prototype, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 });
  // Connections that stay open: Point keeps them, the page hears of them.
  const lines = new Map(), errands = [];
  let lineCount = 0;
  const plainText = b => new TextDecoder().decode(b);
  class WebSocket extends EventTarget {
    constructor(url, protocols) {
      super();
      const u = parseURL(resolve(String(url)).replace(/^http/, 'ws'));
      if (!u || !/^wss?:$/.test(u.protocol) || u.hash) throw new DOMException('Not the address of a socket', 'SyntaxError');
      if (/^https:/.test(pageURL) && u.protocol === 'ws:' && !/^(localhost|127\.)/.test(u.hostname)) throw new DOMException('A secure page needs a secure socket', 'SecurityError');
      const all = protocols === undefined ? [] : [].concat(protocols).map(String);
      Object.assign(this, { url: u.href, protocol: '', extensions: '', readyState: 0, bufferedAmount: 0, binaryType: 'blob', _n: ++lineCount });
      lines.set(this._n, this);
      errands.push({ line: this._n, do: 'socket', url: u.href.replace(/^ws/, 'http'), protocols: all.join(', ') });
    }
    send(d) {
      if (this.readyState === 0) throw new DOMException('Still connecting', 'InvalidStateError');
      if (this.readyState !== 1) return;
      if (typeof d === 'string' || !(d instanceof Blob || d instanceof ArrayBuffer || ArrayBuffer.isView(d))) errands.push({ line: this._n, do: 'text', text: String(d) });
      else errands.push({ line: this._n, do: 'bytes', raw: parcel((d instanceof Blob ? d._held.bytes : bytesOf(d)).slice()) });
    }
    close(code, reason) {
      if (code !== undefined && code !== 1000 && !(code >= 3000 && code < 5000)) throw new DOMException('Not a code a page may give', 'InvalidAccessError');
      if (this.readyState > 1) return;
      this.readyState = 2;
      errands.push({ line: this._n, do: 'close', code: code || 1000, reason: String(reason === undefined ? '' : reason) });
    }
    _hears(e) {
      if (e.e === 'open') { this.readyState = 1; this.protocol = e.protocol; this.dispatchEvent(new Event('open')); }
      else if (e.e === 'text' || e.e === 'bytes') {
        if (this.readyState !== 1) return;
        const data = e.e === 'text' ? e.text : this.binaryType === 'arraybuffer' ? window.__in.slice().buffer : new Blob([window.__in.slice()]);
        this.dispatchEvent(new MessageEvent('message', { data, origin: parseURL(this.url).origin }));
      } else {
        this.readyState = 3; lines.delete(this._n);
        if (!e.clean) this.dispatchEvent(new Event('error'));
        this.dispatchEvent(new kinds.CloseEvent('close', { wasClean: !!e.clean, code: e.code || 1006, reason: e.reason || '' }));
      }
    }
  }
  for (const to of [WebSocket, WebSocket.prototype]) Object.assign(to, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 });
  class EventSource extends EventTarget {
    constructor(url, o) {
      super();
      Object.assign(this, { url: resolve(String(url)), readyState: 0, withCredentials: !!(o && o.withCredentials), _n: ++lineCount, _last: '', _wait: 3000 });
      this._start();
    }
    _start() {
      this._text = ''; this._decoder = new TextDecoder(); this._data = []; this._kind = '';
      lines.set(this._n, this);
      errands.push({ line: this._n, do: 'events', url: this.url, last: this._last, credentials: this.withCredentials });
    }
    close() { if (this.readyState === 2) return; this.readyState = 2; lines.delete(this._n); errands.push({ line: this._n, do: 'drop' }); }
    _hears(e) {
      if (e.e === 'open') { this.readyState = 1; this.dispatchEvent(new Event('open')); return; }
      if (e.e === 'bytes') {
        this._text += this._decoder.decode(window.__in, { stream: true });
        const all = this._text.replace(/\r\n/g, '\n').split(/[\n\r]/);
        this._text = all.pop();
        for (const l of all) this._line(l);
        return;
      }
      lines.delete(this._n);
      if (e.never) this.readyState = 2;
      else { this.readyState = 0; timer(() => { if (this.readyState === 0) this._start(); }, this._wait, false, []); }
      this.dispatchEvent(new Event('error'));
    }
    _line(l) {
      if (l === '') {
        if (this._data.length && this.readyState === 1) this.dispatchEvent(new MessageEvent(this._kind || 'message', { data: this._data.join('\n'), lastEventId: this._last, origin: parseURL(this.url).origin }));
        this._data = []; this._kind = '';
        return;
      }
      const i = l.indexOf(':'), k = i < 0 ? l : l.slice(0, i), v = i < 0 ? '' : l.slice(i + 1).replace(/^ /, '');
      if (k === 'data') this._data.push(v); else if (k === 'event') this._kind = v; else if (k === 'id') this._last = v; else if (k === 'retry' && /^\d+$/.test(v)) this._wait = +v;
    }
  }
  for (const to of [EventSource, EventSource.prototype]) Object.assign(to, { CONNECTING: 0, OPEN: 1, CLOSED: 2 });

  // Keys and what they do: Point computes, the page waits for the promise.
  const sums = new Map();
  function sum(op, parts, more) {
    return new Promise((ok, no) => {
      const id = ++packets;
      sums.set(id, [ok, no]);
      parts = parts.map(p => bytesOf(p));
      errands.push(Object.assign({ sum: id, op, cuts: parts.map(p => p.length), raw: parcel(joined(parts)) }, more));
    });
  }
  const badKey = (why, name) => { throw new DOMException(why || 'The key does not fit', name || 'DataError'); };
  const algorithm = a => typeof a === 'string' ? { name: a } : a;
  const hashOf = a => { const n = String(algorithm(a.hash || a).name).toUpperCase(); if (!/^SHA-(1|256|384|512)$/.test(n)) badKey('No such hash', 'NotSupportedError'); return n; };
  const b64u = b => btoa(String.fromCharCode(...b)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  const ub64 = s => Uint8Array.from(atob(String(s).replace(/-/g, '+').replace(/_/g, '/')), c => c.charCodeAt(0));
  class CryptoKey { get [Symbol.toStringTag]() { return 'CryptoKey'; } }
  const makeKey = (type, algorithm, extractable, usages, more) => { const k = Object.assign(new CryptoKey(), { type, algorithm, extractable: !!extractable, usages: [...usages || []] }); for (const n in more) Object.defineProperty(k, n, { value: more[n] }); return k; };
  const size = curve => ({ 'P-256': 32, 'P-384': 48 })[curve] || badKey('No such curve', 'NotSupportedError');
  // DER, as far as keys go: [tag, content, all of it].
  function der(b, at) {
    let n = b[at + 1], p = at + 2;
    if (n & 128) { let c = n & 127; n = 0; while (c--) n = n * 256 + b[p++]; }
    return { tag: b[at], body: b.subarray(p, p + n), end: p + n };
  }
  const inside = b => { const out = []; for (let i = 0; i < b.length;) { const d = der(b, i); out.push(d); i = d.end; } return out; };
  const pack = (tag, ...parts) => { const b = joined(parts.map(p => p instanceof Uint8Array ? p : Uint8Array.from(p))), n = b.length; return joined([Uint8Array.from(n < 128 ? [tag, n] : n < 256 ? [tag, 129, n] : [tag, 130, n >> 8, n & 255]), b]); };
  const EC = [6, 7, 42, 134, 72, 206, 61, 2, 1], CURVES = { 'P-256': [6, 8, 42, 134, 72, 206, 61, 3, 1, 7], 'P-384': [6, 5, 43, 129, 4, 0, 34] }, RSA = [6, 9, 42, 134, 72, 134, 247, 13, 1, 1, 1, 5, 0];
  const unsigned = b => { let i = 0; while (i < b.length - 1 && !b[i]) i++; return b.slice(i); };
  const signed = b => b[0] & 128 ? joined([Uint8Array.of(0), b]) : b;
  const isEC = n => n === 'ECDSA' || n === 'ECDH', isRSA = n => /^RS/.test(n);
  class SubtleCrypto {
    async digest(a, data) { return sum('digest', [bytesOf(data).slice()], { hash: hashOf(a) }); }
    async generateKey(a, extractable, usages) {
      a = algorithm(a); const n = a.name.toUpperCase();
      if (/^AES-/.test(n)) return makeKey('secret', { name: n, length: a.length }, extractable, usages, { _raw: crypto.getRandomValues(new Uint8Array(a.length / 8)) });
      if (n === 'HMAC') { const hash = hashOf(a), length = a.length || (/384|512/.test(hash) ? 1024 : 512); return makeKey('secret', { name: n, hash: { name: hash }, length }, extractable, usages, { _raw: crypto.getRandomValues(new Uint8Array(length / 8)) }); }
      if (isEC(n)) {
        const s = size(a.namedCurve), alg = { name: n, namedCurve: a.namedCurve };
        const got = new Uint8Array(await sum('pair', [], { curve: a.namedCurve })), d = got.slice(0, s), point = got.slice(s);
        const has = (...w) => (usages || []).filter(u => w.includes(u));
        return { privateKey: makeKey('private', alg, extractable, has('sign', 'deriveKey', 'deriveBits'), { _d: d, _raw: point }), publicKey: makeKey('public', alg, true, has('verify'), { _raw: point }) };
      }
      badKey('Point does not make such keys', 'NotSupportedError');
    }
    async importKey(format, data, a, extractable, usages) {
      a = algorithm(a); const n = a.name.toUpperCase();
      const b = format === 'jwk' ? null : bytesOf(data).slice();
      const secret = () => format === 'raw' ? b : format === 'jwk' && data.kty === 'oct' ? ub64(data.k) : badKey();
      if (/^AES-/.test(n)) { const k = secret(); if (![16, 24, 32].includes(k.length)) badKey(); return makeKey('secret', { name: n, length: k.length * 8 }, extractable, usages, { _raw: k }); }
      if (n === 'HMAC') { const k = secret(); return makeKey('secret', { name: n, hash: { name: hashOf(a) }, length: k.length * 8 }, extractable, usages, { _raw: k }); }
      if (n === 'PBKDF2' || n === 'HKDF') return makeKey('secret', { name: n }, false, usages, { _raw: secret() });
      if (isEC(n)) {
        const s = size(a.namedCurve), alg = { name: n, namedCurve: a.namedCurve };
        let d = null, point;
        if (format === 'raw') point = b;
        else if (format === 'jwk') { point = joined([Uint8Array.of(4), ub64(data.x), ub64(data.y)]); if (data.d) d = ub64(data.d); }
        else if (format === 'spki') point = inside(der(b, 0).body)[1].body.slice(1);
        else if (format === 'pkcs8') {
          const own = inside(der(inside(der(b, 0).body)[2].body, 0).body);
          d = own[1].body.slice();
          const pub = own.find(x => x.tag === 0xA1);
          point = pub ? der(pub.body, 0).body.slice(1) : new Uint8Array(await sum('public', [d], { curve: a.namedCurve }));
        }
        if (!point || point.length !== 2 * s + 1 || point[0] !== 4) badKey();
        return makeKey(d ? 'private' : 'public', alg, extractable, usages, { _raw: point, _d: d });
      }
      if (isRSA(n)) {
        let k;
        if (format === 'jwk') { if (data.d) badKey('Point does not take private RSA keys', 'NotSupportedError'); k = [ub64(data.n), ub64(data.e)]; }
        else if (format === 'spki') k = inside(der(inside(der(b, 0).body)[1].body.slice(1), 0).body).map(x => unsigned(x.body));
        else badKey('Point does not take private RSA keys', 'NotSupportedError');
        return makeKey('public', { name: a.name, hash: { name: hashOf(a) }, modulusLength: k[0].length * 8, publicExponent: k[1] }, extractable, usages, { _n: k[0], _e: k[1] });
      }
      badKey('Point does not know such keys', 'NotSupportedError');
    }
    async exportKey(format, k) {
      if (!k.extractable) badKey('This key stays where it is', 'InvalidAccessError');
      const n = k.algorithm.name, jwk = o => Object.assign(o, { ext: true, key_ops: [...k.usages] });
      if (k.type === 'secret') {
        if (format === 'raw') return k._raw.slice().buffer;
        if (format === 'jwk') return jwk({ kty: 'oct', k: b64u(k._raw), alg: n === 'HMAC' ? 'HS' + k.algorithm.hash.name.slice(4) : 'A' + k.algorithm.length + n.slice(4) });
      } else if (isEC(n)) {
        const s = size(k.algorithm.namedCurve), oid = pack(48, EC, CURVES[k.algorithm.namedCurve]);
        if (format === 'raw' && k.type === 'public') return k._raw.slice().buffer;
        if (format === 'jwk') return jwk(Object.assign({ kty: 'EC', crv: k.algorithm.namedCurve, x: b64u(k._raw.subarray(1, 1 + s)), y: b64u(k._raw.subarray(1 + s)) }, k._d ? { d: b64u(k._d) } : {}));
        if (format === 'spki' && k.type === 'public') return pack(48, oid, pack(3, [0], k._raw)).buffer;
        if (format === 'pkcs8' && k._d) return pack(48, [2, 1, 0], oid, pack(4, pack(48, [2, 1, 1], pack(4, k._d), pack(0xA1, pack(3, [0], k._raw))))).buffer;
      } else if (isRSA(n)) {
        if (format === 'jwk') return jwk({ kty: 'RSA', n: b64u(k._n), e: b64u(k._e), alg: ({ 'RSA-PSS': 'PS', 'RSA-OAEP': 'RSA-OAEP-' })[n] || 'RS' + k.algorithm.hash.name.slice(4) });
        if (format === 'spki') return pack(48, pack(48, RSA), pack(3, [0], pack(48, pack(2, signed(k._n)), pack(2, signed(k._e))))).buffer;
      }
      badKey('Not in this format', 'NotSupportedError');
    }
    async sign(a, k, data) {
      a = algorithm(a); const n = k.algorithm.name;
      if (!k.usages.includes('sign')) badKey('This key does not sign', 'InvalidAccessError');
      if (n === 'HMAC') return sum('hmac', [k._raw, bytesOf(data).slice()], { hash: k.algorithm.hash.name });
      if (n === 'ECDSA' && k._d) return sum('sign', [k._d, bytesOf(data).slice()], { hash: hashOf(a), curve: k.algorithm.namedCurve });
      badKey('Point does not sign with such keys', 'NotSupportedError');
    }
    async verify(a, k, signature, data) {
      a = algorithm(a); const n = k.algorithm.name, sig = bytesOf(signature).slice(), d = bytesOf(data).slice();
      if (!k.usages.includes('verify')) badKey('This key does not verify', 'InvalidAccessError');
      const good = n === 'HMAC' ? sum('hmac-verify', [k._raw, d, sig], { hash: k.algorithm.hash.name })
        : n === 'ECDSA' ? sum('verify', [k._raw, d, sig], { hash: hashOf(a), curve: k.algorithm.namedCurve })
          : sum('rsa', [k._n, k._e, d, sig], { hash: k.algorithm.hash.name, pss: n.toUpperCase() === 'RSA-PSS' });
      return new Uint8Array(await good)[0] === 1;
    }
    _cipher(a, k, data, seal) {
      a = algorithm(a); const n = k.algorithm.name, iv = bytesOf(a.iv || a.counter).slice();
      if (!/^AES-(GCM|CBC|CTR)$/.test(n)) badKey('Point does not know this cipher', 'NotSupportedError');
      if (a.name.toUpperCase() !== n) badKey('The key is for another cipher', 'InvalidAccessError');
      if (n === 'AES-GCM' && a.tagLength !== undefined && a.tagLength !== 128) badKey('Only tags of 128 bits', 'NotSupportedError');
      return sum(n.toLowerCase(), [k._raw, iv, a.additionalData ? bytesOf(a.additionalData).slice() : new Uint8Array(0), bytesOf(data).slice()], { seal, bits: a.length });
    }
    async encrypt(a, k, data) { return this._cipher(a, k, data, true); }
    async decrypt(a, k, data) { return this._cipher(a, k, data, false); }
    async deriveBits(a, k, bits) {
      a = algorithm(a); const n = a.name.toUpperCase();
      if (n === 'PBKDF2') return sum('pbkdf2', [k._raw, bytesOf(a.salt).slice()], { hash: hashOf(a), rounds: a.iterations, bytes: bits / 8 });
      if (n === 'HKDF') return sum('hkdf', [k._raw, bytesOf(a.salt).slice(), bytesOf(a.info).slice()], { hash: hashOf(a), bytes: bits / 8 });
      if (n === 'ECDH' && k._d) { const got = await sum('shared', [k._d, a.public._raw], { curve: k.algorithm.namedCurve }); return bits ? got.slice(0, bits / 8) : got; }
      badKey('Point does not derive from such keys', 'NotSupportedError');
    }
    async deriveKey(a, k, to, extractable, usages) {
      to = algorithm(to);
      const n = to.name.toUpperCase(), bits = /^AES/.test(n) ? to.length : n === 'HMAC' ? to.length || (/384|512/.test(hashOf(to)) ? 1024 : 512) : 0;
      return this.importKey('raw', await this.deriveBits(a, k, bits || undefined), to, extractable, usages);
    }
    async wrapKey(format, k, by, a) { const b = await this.exportKey(format, k); return this._cipher(a, by, format === 'jwk' ? new TextEncoder().encode(JSON.stringify(b)) : b, true); }
    async unwrapKey(format, data, by, a, to, extractable, usages) { const b = await this._cipher(a, by, data, false); return this.importKey(format, format === 'jwk' ? JSON.parse(plainText(b)) : b, to, extractable, usages); }
  }


  const entry = (v, name) => !(v instanceof Blob) ? String(v) : v instanceof File && name === undefined ? v : Object.assign(new File([], name === undefined ? 'blob' : name, { type: v.type }), { _held: v._held });
  class FormData {
    constructor(form, by) {
      this.list = [];
      if (!form) return;
      for (const e of form.elements) {
        const n = e.name;
        if (!n || e.disabled || e instanceof HTMLButtonElement || /^(submit|button|reset|image)$/.test(e.type)) continue;
        if (e instanceof HTMLSelectElement) for (const o of e.selectedOptions) this.append(n, o.value);
        else if (e.type === 'checkbox' || e.type === 'radio') { if (e.checked) this.append(n, e.value); }
        else if (e.type === 'file') { const all = [...e.files]; if (all.length) for (const f of all) this.append(n, f); else this.append(n, new File([], '', { type: 'application/octet-stream' })); }
        else this.append(n, e.value);
      }
      if (by && by.name) this.append(by.name, by.value);
    }
    append(k, v, name) { this.list.push([String(k), entry(v, name)]); }
    set(k, v, name) { const i = this.list.findIndex(p => p[0] === k); this.delete(k); this.list.splice(i < 0 ? this.list.length : i, 0, [String(k), entry(v, name)]); }
    get(k) { const p = this.list.find(p => p[0] === k); return p ? p[1] : null; }
    getAll(k) { return this.list.filter(p => p[0] === k).map(p => p[1]); }
    has(k) { return this.list.some(p => p[0] === k); }
    delete(k) { this.list = this.list.filter(p => p[0] !== k); }
    forEach(f) { this.list.forEach(([k, v]) => f(v, k, this)); }
    keys() { return this.list.map(p => p[0]).values(); }
    values() { return this.list.map(p => p[1]).values(); }
    entries() { return this.list.map(p => p.slice()).values(); }
    [Symbol.iterator]() { return this.entries(); }
  }

  // ---- Addresses ----

  function parseURL(u) {
    const m = /^([a-z][a-z0-9+.-]*:)(?:\/\/([^\/?#]*))?([^?#]*)(\?[^#]*)?(#.*)?$/i.exec(u) || [];
    const at = (m[2] || '').lastIndexOf('@');
    const who = at < 0 ? '' : m[2].slice(0, at);
    const protocol = (m[1] || '').toLowerCase();
    let host = (m[2] || '').slice(at + 1).toLowerCase();
    if ((protocol === 'https:' && host.endsWith(':443')) || (protocol === 'http:' && host.endsWith(':80'))) host = host.replace(/:\d+$/, '');
    const web = /^(https?|wss?|ftp):$/.test(protocol);
    return {
      href: u, protocol, host, hostname: host.replace(/:\d+$/, ''), port: (/:(\d+)$/.exec(host) || [, ''])[1], username: who.split(':')[0], password: who.split(':')[1] || '',
      pathname: m[3] || (web ? '/' : ''), search: m[4] && m[4] !== '?' ? m[4] : '', hash: m[5] && m[5] !== '#' ? m[5] : '', origin: web ? protocol + '//' + host : 'null',
    };
  }
  function resolve(where, from) {
    where = String(where).trim();
    const base = parseURL(from || baseURL || pageURL);
    if (/^[a-z][a-z0-9+.-]*:/i.test(where)) return where;
    if (where.startsWith('//')) return base.protocol + where;
    if (where === '') return base.href.split('#')[0];
    if (where.startsWith('#')) return base.href.split('#')[0] + where;
    if (where.startsWith('?')) return base.origin + base.pathname + where;
    const cut = where.search(/[?#]/);
    const tail = cut < 0 ? '' : where.slice(cut);
    let path = cut < 0 ? where : where.slice(0, cut);
    if (!path.startsWith('/')) path = base.pathname.replace(/[^\/]*$/, '') + path;
    const out = [], all = path.split('/');
    all.forEach((part, i) => {
      if (part === '..') { if (out.length > 1) out.pop(); if (i === all.length - 1) out.push(''); }
      else if (part === '.') { if (i === all.length - 1) out.push(''); }
      else out.push(part);
    });
    let joined = out.join('/');
    if (!joined.startsWith('/')) joined = '/' + joined;
    return base.origin + joined + tail;
  }
  const unplus = s => { s = s.replace(/\+/g, ' '); try { return decodeURIComponent(s); } catch (_) { return s; } };
  const plus = s => encodeURIComponent(s).replace(/%20/g, '+').replace(/[!'()~]/g, c => '%' + c.charCodeAt(0).toString(16).toUpperCase());
  class URLSearchParams {
    constructor(init) {
      this.list = [];
      if (init === undefined || init === null) return;
      if (typeof init === 'object' && init[Symbol.iterator]) this.list = [...init].map(([k, v]) => [String(k), String(v)]);
      else if (typeof init === 'object') this.list = Object.entries(init).map(([k, v]) => [k, String(v)]);
      else for (const pair of String(init).replace(/^\?/, '').split('&').filter(Boolean)) {
        const at = pair.indexOf('=');
        this.list.push(at < 0 ? [unplus(pair), ''] : [unplus(pair.slice(0, at)), unplus(pair.slice(at + 1))]);
      }
    }
    _told() { if (this._url) this._url._search(this.toString()); }
    get size() { return this.list.length; }
    get(k) { const p = this.list.find(p => p[0] === String(k)); return p ? p[1] : null; }
    getAll(k) { return this.list.filter(p => p[0] === k).map(p => p[1]); }
    has(k) { return this.get(k) !== null; }
    set(k, v) { const i = this.list.findIndex(p => p[0] === k); this.list = this.list.filter((p, n) => p[0] !== k || n === i); if (i < 0) this.list.push([String(k), String(v)]); else this.list[i][1] = String(v); this._told(); }
    append(k, v) { this.list.push([String(k), String(v)]); this._told(); }
    delete(k) { this.list = this.list.filter(p => p[0] !== k); this._told(); }
    sort() { this.list.sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0); this._told(); }
    forEach(f, self) { this.list.forEach(([k, v]) => f.call(self, v, k, this)); }
    keys() { return this.list.map(p => p[0]).values(); }
    values() { return this.list.map(p => p[1]).values(); }
    entries() { return this.list.map(p => p.slice()).values(); }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return this.list.map(([k, v]) => plus(k) + '=' + plus(v)).join('&'); }
  }
  class URL {
    constructor(where, base) {
      const full = base === undefined ? String(where).trim() : resolve(String(where), new URL(base).href);
      if (!/^[a-z][a-z0-9+.-]*:/i.test(full) || (/^https?:/i.test(full) && !parseURL(full).host)) throw new TypeError('Invalid URL');
      this._p = parseURL(full.replace(/ /g, '%20'));
      if (this._p.origin !== 'null') { const p = resolve(this._p.pathname, this._p.origin + '/'); this._p.pathname = parseURL(p).pathname; }
    }
    get searchParams() { if (!this._q) { this._q = new URLSearchParams(this._p.search); this._q._url = this; } return this._q; }
    _search(s) { this._p.search = s ? '?' + s : ''; }
    get search() { return this._p.search; }
    set search(v) { v = String(v).replace(/^\?/, ''); this._search(v); if (this._q) this._q.list = new URLSearchParams(v).list; }
    get hash() { return this._p.hash; }
    set hash(v) { v = String(v); this._p.hash = v && v !== '#' ? (v[0] === '#' ? v : '#' + v) : ''; }
    get host() { return this._p.host; }
    set host(v) { this._p.host = String(v); }
    get hostname() { return this._p.host.replace(/:\d+$/, ''); }
    set hostname(v) { this._p.host = v + (this.port ? ':' + this.port : ''); }
    get port() { return (/:(\d+)$/.exec(this._p.host) || [, ''])[1]; }
    set port(v) { this._p.host = this.hostname + (v ? ':' + v : ''); }
    get origin() { return this._p.origin === 'null' ? 'null' : this._p.protocol + '//' + this._p.host; }
    get pathname() { return this._p.pathname; }
    set pathname(v) { v = String(v); this._p.pathname = v[0] === '/' ? v : '/' + v; }
    get protocol() { return this._p.protocol; }
    set protocol(v) { this._p.protocol = String(v).replace(/:?$/, ':'); }
    get username() { return this._p.username; }
    set username(v) { this._p.username = v; }
    get password() { return this._p.password; }
    set password(v) { this._p.password = v; }
    get href() {
      const p = this._p;
      if (p.origin === 'null') return p.protocol + (p.host ? '//' + p.host : '') + p.pathname + p.search + p.hash;
      return p.protocol + '//' + (p.username ? p.username + (p.password ? ':' + p.password : '') + '@' : '') + p.host + p.pathname + p.search + p.hash;
    }
    set href(v) { this._p = new URL(v)._p; this._q = undefined; }
    toString() { return this.href; }
    toJSON() { return this.href; }
    static canParse(u, b) { try { new URL(u, b); return true; } catch (_) { return false; } }
    static parse(u, b) { try { return new URL(u, b); } catch (_) { return null; } }
    static createObjectURL(b) { const u = 'blob:' + parseURL(pageURL).origin + '/' + crypto.randomUUID(); blobs.set(u, b); return u; }
    static revokeObjectURL(u) { blobs.delete(u); }
  }

  // ---- What a site keeps ----

  // Point saves what changed: `local` on the disk, `session` with the tab.
  function storage(start) {
    const map = new Map(Object.entries(start || {}));
    const s = {
      changed: false, map,
      api: {
        getItem: k => map.has(String(k)) ? map.get(String(k)) : null,
        setItem(k, v) {
          k = String(k); v = String(v);
          if (map.get(k) === v) return;
          let size = v.length;
          for (const [a, b] of map) size += a.length + b.length;
          if (size > 3000000) throw new DOMException('The storage is full', 'QuotaExceededError');
          map.set(k, v); s.changed = true;
        },
        removeItem(k) { if (map.delete(String(k))) s.changed = true; },
        clear() { if (map.size) { map.clear(); s.changed = true; } },
        key: i => [...map.keys()][i] || null,
      },
    };
    s.proxy = new Proxy(Object.setPrototypeOf(s.api, Storage.prototype), {
      get: (t, k) => k === 'length' ? map.size : k in t || typeof k === 'symbol' ? t[k] : map.get(k),
      set: (t, k, v) => { t.setItem(k, v); return true; },
      has: (t, k) => k in t || map.has(k),
      deleteProperty: (t, k) => { t.removeItem(k); return true; },
      ownKeys: () => [...map.keys()],
      getOwnPropertyDescriptor: (t, k) => map.has(k) ? { value: map.get(k), enumerable: true, configurable: true, writable: true } : undefined,
    });
    return s;
  }
  class Storage { }
  // The cookies its own scripts set; the server's are not shown to them.
  let jar = {};
  let cookies = [];
  let local = storage(), session = storage();

  // ---- Observers of places ----

  class DOMPoint {
    constructor(x, y, z, w) { this.x = +x || 0; this.y = +y || 0; this.z = +z || 0; this.w = w === undefined ? 1 : +w; }
    matrixTransform(m) { return DOMMatrix.fromMatrix(m).transformPoint(this); }
    toJSON() { const { x, y, z, w } = this; return { x, y, z, w }; }
    static fromPoint(p) { p = p || {}; return new DOMPoint(p.x, p.y, p.z, p.w); }
  }
  // `_v` is by columns: m11 m12 m13 m14 m21 …
  const quarter = v => Math.abs(v) < 1e-15 ? 0 : v;
  class DOMMatrix {
    constructor(v) {
      this._v = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]; this.is2D = true;
      if (typeof v === 'string') {
        if (v.trim() && v.trim() !== 'none') for (const m of v.matchAll(/([a-z0-9]+)\(([^)]*)\)/gi)) this._mul(DOMMatrix._named(m[1].toLowerCase(), m[2].split(/[\s,]+/).filter(Boolean)));
      } else if (v) {
        v = [...v].map(Number);
        if (v.length === 6) this._v = [v[0], v[1], 0, 0, v[2], v[3], 0, 0, 0, 0, 1, 0, v[4], v[5], 0, 1];
        else if (v.length === 16) { this._v = v; this.is2D = false; }
        else throw new TypeError('The sequence must contain 6 elements for a 2D matrix or 16 elements for a 3D matrix.');
      }
    }
    static _named(name, a) {
      const n = a.map(parseFloat), angle = i => { const m = /[a-z]+$/.exec(a[i] || ''); return (n[i] || 0) * ({ rad: 180 / Math.PI, turn: 360, grad: 0.9 }[m && m[0]] || 1); }, m = new DOMMatrix();
      switch (name) {
        case 'matrix': case 'matrix3d': return new DOMMatrix(n);
        case 'translate': case 'translate3d': return m.translateSelf(n[0], n[1] || 0, n[2] || 0);
        case 'translatex': return m.translateSelf(n[0]); case 'translatey': return m.translateSelf(0, n[0]); case 'translatez': return m.translateSelf(0, 0, n[0]);
        case 'scale': return m.scaleSelf(n[0], n[1]); case 'scale3d': return m.scaleSelf(n[0], n[1], n[2]);
        case 'scalex': return m.scaleSelf(n[0], 1); case 'scaley': return m.scaleSelf(1, n[0]); case 'scalez': return m.scaleSelf(1, 1, n[0]);
        case 'rotate': case 'rotatez': return m.rotateSelf(angle(0)); case 'rotatex': return m.rotateAxisAngleSelf(1, 0, 0, angle(0)); case 'rotatey': return m.rotateAxisAngleSelf(0, 1, 0, angle(0)); case 'rotate3d': return m.rotateAxisAngleSelf(n[0], n[1], n[2], angle(3));
        case 'skewx': return m.skewXSelf(angle(0)); case 'skewy': return m.skewYSelf(angle(0)); case 'skew': return new DOMMatrix([1, Math.tan((angle(1)) * Math.PI / 180), Math.tan(angle(0) * Math.PI / 180), 1, 0, 0]);
        case 'perspective': m._v[11] = -1 / n[0]; m.is2D = false; return m;
      }
      throw new DOMException("Failed to parse '" + name + "'", 'SyntaxError');
    }
    // This one, then `o` inside it.
    _mul(o) {
      const a = this._v, b = o._v, v = [];
      for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) v.push(a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3]);
      this._v = v; this.is2D = this.is2D && o.is2D;
      return this;
    }
    multiplySelf(o) { return this._mul(DOMMatrix.fromMatrix(o)); }
    preMultiplySelf(o) { const m = DOMMatrix.fromMatrix(o)._mul(this); this._v = m._v; this.is2D = m.is2D; return this; }
    translateSelf(x, y, z) { const m = new DOMMatrix([1, 0, 0, 1, +x || 0, +y || 0]); if (z) { m._v[14] = +z; m.is2D = false; } return this._mul(m); }
    scaleSelf(x, y, z, a, b, c) {
      x = x === undefined ? 1 : +x; y = y === undefined ? x : +y; z = z === undefined ? 1 : +z;
      const m = new DOMMatrix([x, 0, 0, y, 0, 0]); if (z !== 1) { m._v[10] = z; m.is2D = false; }
      return a || b || c ? this.translateSelf(a, b, c)._mul(m).translateSelf(-a || 0, -b || 0, -c || 0) : this._mul(m);
    }
    scale3dSelf(k, a, b, c) { return this.scaleSelf(k, k, k, a, b, c); }
    rotateSelf(x, y, z) { if (y === undefined && z === undefined) { z = x; x = y = 0; } if (z) this.rotateAxisAngleSelf(0, 0, 1, z); if (y) this.rotateAxisAngleSelf(0, 1, 0, y); if (x) this.rotateAxisAngleSelf(1, 0, 0, x); return this; }
    rotateFromVectorSelf(x, y) { return this.rotateSelf(Math.atan2(+y || 0, +x || 0) * 180 / Math.PI); }
    rotateAxisAngleSelf(x, y, z, t) {
      const l = Math.hypot(x, y, z);
      if (!l) return this;
      x /= l; y /= l; z /= l; t *= Math.PI / 180;
      const c = quarter(Math.cos(t)), s = quarter(Math.sin(t)), k = 1 - c, m = new DOMMatrix();
      m._v = [x * x * k + c, y * x * k + z * s, x * z * k - y * s, 0, x * y * k - z * s, y * y * k + c, y * z * k + x * s, 0, x * z * k + y * s, y * z * k - x * s, z * z * k + c, 0, 0, 0, 0, 1];
      m.is2D = !x && !y;
      return this._mul(m);
    }
    skewXSelf(t) { return this._mul(new DOMMatrix([1, 0, Math.tan(t * Math.PI / 180), 1, 0, 0])); }
    skewYSelf(t) { return this._mul(new DOMMatrix([1, Math.tan(t * Math.PI / 180), 0, 1, 0, 0])); }
    invertSelf() {
      const n = 4, a = [0, 1, 2, 3].map(r => [0, 1, 2, 3].map(c => this._v[c * 4 + r]).concat([0, 1, 2, 3].map(c => +(c === r))));
      for (let i = 0; i < n; i++) {
        let p = i;
        for (let r = i + 1; r < n; r++) if (Math.abs(a[r][i]) > Math.abs(a[p][i])) p = r;
        if (!a[p][i]) { this._v.fill(NaN); this.is2D = false; return this; }
        [a[i], a[p]] = [a[p], a[i]];
        const k = a[i][i]; a[i] = a[i].map(v => v / k);
        for (let r = 0; r < n; r++) if (r !== i && a[r][i]) { const f = a[r][i]; a[r] = a[r].map((v, c) => v - f * a[i][c]); }
      }
      this._v = this._v.map((_, i) => a[i % 4][4 + (i >> 2)]);
      return this;
    }
    setMatrixValue(s) { const m = new DOMMatrix(String(s)); this._v = m._v; this.is2D = m.is2D; return this; }
    transformPoint(p) { const v = this._v, { x, y, z, w } = DOMPoint.fromPoint(p); return new DOMPoint(...[0, 1, 2, 3].map(r => v[r] * x + v[4 + r] * y + v[8 + r] * z + v[12 + r] * w)); }
    flipX() { return DOMMatrix.fromMatrix(this)._mul(new DOMMatrix([-1, 0, 0, 1, 0, 0])); }
    flipY() { return DOMMatrix.fromMatrix(this)._mul(new DOMMatrix([1, 0, 0, -1, 0, 0])); }
    get isIdentity() { return this._v.every((v, i) => v === (i % 5 ? 0 : 1)); }
    toFloat32Array() { return new Float32Array(this._v); }
    toFloat64Array() { return new Float64Array(this._v); }
    toJSON() { const o = { is2D: this.is2D, isIdentity: this.isIdentity }; for (const k of [...'abcdef', ...[1, 2, 3, 4].flatMap(c => [1, 2, 3, 4].map(r => 'm' + c + r))]) o[k] = this[k]; return o; }
    toString() { const v = this._v; return this.is2D ? 'matrix(' + [0, 1, 4, 5, 12, 13].map(i => v[i]).join(', ') + ')' : 'matrix3d(' + v.join(', ') + ')'; }
    static fromMatrix(o) {
      const m = new DOMMatrix();
      if (!o) return m;
      if (o instanceof DOMMatrix) { m._v = o._v.slice(); m.is2D = o.is2D; return m; }
      for (const [k, i] of Object.entries({ a: 0, b: 1, c: 4, d: 5, e: 12, f: 13 })) if (o[k] !== undefined) m._v[i] = +o[k];
      for (let i = 0; i < 16; i++) { const v = o['m' + ((i >> 2) + 1) + (i % 4 + 1)]; if (v !== undefined) { m._v[i] = +v; if (v && ![0, 1, 4, 5, 12, 13].includes(i) && !(v === 1 && i % 5 === 0)) m.is2D = false; } }
      if (o.is2D === false) m.is2D = false;
      return m;
    }
    static fromFloat32Array(a) { return new DOMMatrix(a); }
    static fromFloat64Array(a) { return new DOMMatrix(a); }
  }
  for (let i = 0; i < 16; i++) { const p = { get() { return this._v[i]; }, set(v) { this._v[i] = +v; if (v && ![0, 1, 4, 5, 10, 12, 13, 15].includes(i)) this.is2D = false; }, configurable: true, enumerable: true }; Object.defineProperty(DOMMatrix.prototype, 'm' + ((i >> 2) + 1) + (i % 4 + 1), p); const k = { 0: 'a', 1: 'b', 4: 'c', 5: 'd', 12: 'e', 13: 'f' }[i]; if (k) Object.defineProperty(DOMMatrix.prototype, k, p); }
  for (const n of words('multiply translate scale scale3d rotate rotateFromVector rotateAxisAngle skewX skewY')) DOMMatrix.prototype[n] = function (...a) { return DOMMatrix.fromMatrix(this)[n + 'Self'](...a); };
  DOMMatrix.prototype.inverse = function () { return DOMMatrix.fromMatrix(this).invertSelf(); };
  class DOMQuad { constructor(...p) { [this.p1, this.p2, this.p3, this.p4] = [0, 1, 2, 3].map(i => DOMPoint.fromPoint(p[i])); } getBounds() { const x = [this.p1, this.p2, this.p3, this.p4].map(p => p.x), y = [this.p1, this.p2, this.p3, this.p4].map(p => p.y); return new DOMRect(Math.min(...x), Math.min(...y), Math.max(...x) - Math.min(...x), Math.max(...y) - Math.min(...y)); } static fromRect(r) { const { x = 0, y = 0, width = 0, height = 0 } = r || {}; return new DOMQuad({ x, y }, { x: x + width, y }, { x: x + width, y: y + height }, { x, y: y + height }); } }
  class DOMRect {
    constructor(x, y, w, h) { this.x = x || 0; this.y = y || 0; this.width = w || 0; this.height = h || 0; }
    get left() { return this.x; }
    get top() { return this.y; }
    get right() { return this.x + this.width; }
    get bottom() { return this.y + this.height; }
    toJSON() { const { x, y, width, height, left, top, right, bottom } = this; return { x, y, width, height, left, top, right, bottom }; }
    static fromRect(r) { r = r || {}; return new DOMRect(r.x, r.y, r.width, r.height); }
  }
  // Point draws the page in full: everything is in view.
  // What is seen of an element, told when it goes past a threshold.
  const lookouts = new Set();
  const watch = () => { for (const w of [...lookouts]) w._look(); };
  class IntersectionObserverEntry { constructor(o) { Object.assign(this, o); } }
  class IntersectionObserver {
    constructor(fn, o) {
      if (typeof fn !== 'function') throw new TypeError('not a function');
      o = o || {};
      this._fn = fn; this._seen = new Map(); this._late = [];
      this.root = o.root || null;
      const m = String(o.rootMargin || '0px').trim().split(/\s+/).map(v => { const k = /^(-?[\d.]+)(px|%)?$/.exec(v); if (!k || !k[2] && +k[1]) throw new DOMException('rootMargin must be specified in pixels or percent', 'SyntaxError'); return k[2] === '%' ? '0 ' + k[1] : k[1] + ' 0'; });
      this._more = [m[0], m[1] || m[0], m[2] || m[0], m[3] || m[1] || m[0]].join(' ');
      this.rootMargin = this._more.split(' ').reduce((l, v, i, all) => i % 2 ? l : [...l, +v || !+all[i + 1] ? +v + 'px' : +all[i + 1] + '%'], []).join(' ');
      this.scrollMargin = '0px 0px 0px 0px'; this.delay = 0; this.trackVisibility = false;
      const t = (o.threshold === undefined ? [0] : [].concat(o.threshold)).map(Number).sort((a, b) => a - b);
      if (t.some(v => !(v >= 0 && v <= 1))) throw new RangeError('Threshold values must be numbers between 0 and 1');
      this.thresholds = Object.freeze(t.length ? t : [0]);
    }
    observe(el) {
      if (!(el instanceof Element)) throw new TypeError('not an element');
      if (this._seen.has(el)) return;
      this._seen.set(el, -1); lookouts.add(this);
      if (!this._soon) this._soon = timer(() => { this._soon = 0; this._look(); }, 0, false, []);
    }
    unobserve(el) { this._seen.delete(el); if (!this._seen.size) lookouts.delete(this); }
    disconnect() { this._seen.clear(); this._late = []; lookouts.delete(this); }
    takeRecords() { return this._late.splice(0); }
    _look() {
      if (!this._seen.size) return;
      const all = [...this._seen], root = this.root instanceof Element ? this.root._id : 0;
      const got = ask(23, root + ' ' + this._more + '|' + all.map(([e]) => e.isConnected ? e._id : 0).join(' '));
      const lines = got === null ? null : got.split('|').map(l => l.trim().split(' ').map(Number));
      const rect = (l, i) => l.length >= i + 4 ? new DOMRect(l[i], l[i + 1], l[i + 2] - l[i], l[i + 3] - l[i + 1]) : null;
      const bounds = lines ? rect(lines[0], 0) : new DOMRect(0, 0, view.width, view.height), time = now(), none = new DOMRect(0, 0, 0, 0);
      all.forEach(([el, was], i) => {
        const at = lines ? rect(lines[i + 1], 0) : el.getBoundingClientRect(), part = lines ? rect(lines[i + 1], 4) : at;
        const whole = at ? at.width * at.height : 0, ratio = part ? whole ? Math.min(1, part.width * part.height / whole) : 1 : 0;
        let k = 0;
        if (part) { k = this.thresholds.findIndex(t => t > ratio); if (k < 0) k = this.thresholds.length; }
        if (k === was) return;
        this._seen.set(el, k);
        this._late.push(new IntersectionObserverEntry({ target: el, isIntersecting: k > 0, isVisible: false, intersectionRatio: ratio, boundingClientRect: at || none, intersectionRect: part || none, rootBounds: bounds, time }));
      });
      if (this._late.length) try { this._fn.call(this, this.takeRecords(), this); } catch (e) { uncaught(e); }
    }
  }
  const resizers = new Set();
  class ResizeObserver {
    constructor(fn) { this.fn = fn; this.sizes = new Map(); }
    observe(el) { this.sizes.set(el, ''); resizers.add(this); timer(() => this._look(), 1, false, []); }
    unobserve(el) { this.sizes.delete(el); }
    disconnect() { this.sizes.clear(); resizers.delete(this); }
    _look() {
      const out = [];
      for (const [el, old] of this.sizes) {
        const [, , w, h] = el._box();
        if (old === w + ' ' + h) continue;
        this.sizes.set(el, w + ' ' + h);
        const size = [{ inlineSize: w, blockSize: h }];
        out.push({ target: el, contentRect: new DOMRect(0, 0, w, h), borderBoxSize: size, contentBoxSize: size, devicePixelContentBoxSize: size });
      }
      if (out.length) this.fn(out, this);
    }
  }
  class PerformanceObserver { constructor() { } observe() { } disconnect() { } takeRecords() { return []; } }
  PerformanceObserver.supportedEntryTypes = [];

  // ---- The address and the pages the site itself makes ----

  let visits = [{ url: pageURL, state: null }];
  let visit = 0;
  let moved = false;               // the address changed without a new page
  function travel(n) {
    const to = visits[visit + n];
    if (!n || !to) return;
    const old = pageURL;
    visit += n; pageURL = to.url; moved = true;
    timer(() => {
      window.dispatchEvent(new PopStateEvent('popstate', { state: to.state }));
      if (old.split('#')[0] === pageURL.split('#')[0] && old !== pageURL) window.dispatchEvent(new HashChangeEvent('hashchange', { oldURL: old, newURL: pageURL }));
    }, 0, false, []);
  }
  class History {
    get length() { return visits.length; }
    get state() { return visits[visit].state; }
    pushState(state, _, url) {
      if (url !== undefined && url !== null) { url = resolve(String(url)); if (parseURL(url).origin !== parseURL(pageURL).origin) throw new DOMException('That address is on another site', 'SecurityError'); pageURL = url; }
      visits.splice(++visit, visits.length, { url: pageURL, state: structuredClone(state) }); moved = true;
    }
    replaceState(state, _, url) { if (url !== undefined && url !== null) pageURL = resolve(String(url)); visits[visit] = { url: pageURL, state: structuredClone(state) }; moved = true; }
    back() { travel(-1); }
    forward() { travel(1); }
    go(n) { travel(+n || 0); }
  }
  const history = Object.assign(new History(), { scrollRestoration: 'auto' });
  function setHash(v) {
    const old = pageURL, url = old.split('#')[0] + (String(v).startsWith('#') ? v : '#' + v);
    const name = decodeURIComponent(url.split('#').slice(1).join('#').replace(/%(?![0-9a-f]{2})/gi, '%25'));
    const to = name && (document.getElementById(name) || gather(document, e => e.localName === 'a' && e.attrs.name === name, true)[0]);
    if (to) goes(to._id, 0, 0); else if (!name || name === 'top') window.scrollTo(0, 0);
    if (url === old) return;
    pageURL = url; visits.splice(++visit, visits.length, { url, state: null }); moved = true;
    timer(() => { window.dispatchEvent(new PopStateEvent('popstate', { state: null })); window.dispatchEvent(new HashChangeEvent('hashchange', { oldURL: old, newURL: url })); }, 0, false, []);
  }
  // Leaves for another address; the same page with another #place stays.
  function leave(where) {
    where = resolve(String(where));
    if (/^javascript:/i.test(where)) { if (quiet) return; (0, eval)(decodeURIComponent(where.slice(11))); return; }
    if (where.includes('#') && where.split('#')[0] === pageURL.split('#')[0]) setHash('#' + where.split('#').slice(1).join('#'));
    else go = where;
  }
  class Location { }
  const loc = new Proxy(Object.setPrototypeOf({
    assign: leave, replace: leave, reload() { go = pageURL; }, toString: () => pageURL, get ancestorOrigins() { return list(above ? [above.origin] : []); },
  }, Location.prototype), {
    get: (t, k) => k in t || typeof k === 'symbol' ? k === Symbol.toPrimitive ? () => pageURL : t[k] : parseURL(pageURL)[k],
    set(_, k, v) {
      if (k === 'href') leave(v); else if (k === 'hash') setHash(v);
      else { const u = new URL(pageURL); u[k] = v; leave(u.href); }
      return true;
    },
  });

  // ---- Modules ----

  // The engine asks for a module's name and source through the two functions
  // on the page's window; every file it will ask for is fetched before.
  const sources = new Map();       // address -> source
  const asked = new Map();         // address -> the promise of its source
  let maps = { imports: {}, scopes: {} };
  let inlines = 0;
  function mapped(table, name) {
    if (has(table, name)) return table[name];
    let best = '';
    for (const k in table) if (k.endsWith('/') && name.startsWith(k) && k.length > best.length) best = k;
    return best ? table[best] + name.slice(best.length) : null;
  }
  function moduleURL(from, name) {
    const base = from && /^[a-z]+:/i.test(from) ? from : baseURL || pageURL;
    const full = /^(\.{0,2}\/|[a-z][a-z0-9+.-]*:)/i.test(name) ? resolve(name, base) : null;
    for (const s in maps.scopes) if (base.startsWith(resolve(s))) { const to = mapped(maps.scopes[s], name); if (to) return resolve(to); }
    const to = mapped(maps.imports, name) || (full && mapped(maps.imports, full));
    if (to) return resolve(to);
    if (!full) throw new TypeError("Failed to resolve module specifier '" + name + "'");
    return full;
  }
  // The names a source imports. The words are looked for first, for the
  // engine's regular expressions are slow on a long file.
  const IMPORTS = /\s*(?:[\w$\s{},*]*\bfrom\s*)?(["'])([^"'\n]+)\1/y;
  const wanting = new Map();       // address -> the addresses it imports
  function importsOf(url) {
    let out = wanting.get(url);
    if (out) return out;
    const code = sources.get(url), names = new Set();
    for (const word of ['import', 'export']) {
      for (let at = code.indexOf(word); at >= 0; at = code.indexOf(word, at + 6)) {
        if (at && /[\w$.]/.test(code[at - 1]) || /[\w.(:]/.test(code[at + 6])) continue;
        IMPORTS.lastIndex = at + 6;
        const m = IMPORTS.exec(code);
        if (m) names.add(m[2]);
      }
    }
    // A name that only looked like an import is not a mistake of the page.
    out = [...names].flatMap(n => { try { return [moduleURL(url, n)]; } catch (_) { return []; } });
    wanting.set(url, out);
    return out;
  }
  function fetchSource(url) {
    let p = asked.get(url);
    if (!p) {
      p = sources.has(url) ? Promise.resolve() : fetch(url).then(async r => {
        if (!r.ok) throw new TypeError('Failed to fetch module: ' + url + ' (' + r.status + ')');
        const t = await r.text();
        sources.set(url, /json/.test(r.headers.get('content-type') || '') ? 'export default ' + t : t);
      });
      asked.set(url, p);
    }
    return p;
  }
  async function graph(url, seen) {
    if (seen.has(url)) return;
    seen.add(url);
    await fetchSource(url);
    await Promise.all(importsOf(url).map(u => graph(u, seen).catch(() => { })));
  }
  const importing = async url => { await graph(url, new Set()); return import(url); };
  // `import(…)` in the page's code: the engine wants the source at once.
  // A method may be called `import` too: `import(a, b) { … }`.
  const isMethod = (code, at) => {
    for (let deep = 1, end = Math.min(code.length, at + 400); at < end; at++) {
      const c = code[at];
      if (c === '(') deep++;
      else if (c === ')' && !--deep) return /^\s*\{/.test(code.slice(at + 1, at + 40));
    }
    return false;
  };
  // The address goes by number, which does no harm inside a string.
  const bases = [];
  const dynamic = (code, base) => {
    if (!code.includes('import')) return code;
    let i = bases.indexOf(base);
    if (i < 0) i = bases.push(base) - 1;
    let out = '', done = 0;
    for (let at = code.indexOf('import'); at >= 0; at = code.indexOf('import', at + 6)) {
      let open = at + 6;
      while (/\s/.test(code[open])) open++;
      if (code[open] !== '(' || at && /[\w$.#]/.test(code[at - 1]) || isMethod(code, open + 1)) continue;
      out += code.slice(done, at) + '__import(' + i + ',';
      done = open + 1;
    }
    return out + code.slice(done);
  };
  global.__import = async (base, name) => importing(moduleURL(bases[base], String(name)));
  global.__moduleURL = moduleURL;
  global.__moduleSource = url => {
    if (!sources.has(url)) throw new TypeError('Failed to fetch module: ' + url);
    return dynamic(sources.get(url), url);
  };
  global.__moduleMeta = (meta, url) => { meta.url = url.replace(/#inline\d+$/, ''); meta.resolve = n => moduleURL(url, n); };

  // ---- Scripts ----

  let added = [];                  // scripts Point must fetch
  let addedCount = 0;
  let queue = [];                  // the page's own, in the order they run
  let modules = Promise.resolve(); // the ones that wait for their files
  const kindOf = s => {
    const t = (s.attrs.type || (s.attrs.language ? 'text/' + s.attrs.language : '')).trim().toLowerCase();
    if (t === 'module' || t === 'importmap') return t;
    return !t || /^(text|application)\/(x-)?(java|ecma|j)script/.test(t) ? 'classic' : '';
  };
  function takeMap(s) {
    try { const m = JSON.parse(s.textContent); Object.assign(maps.imports, m.imports); Object.assign(maps.scopes, m.scopes); } catch (e) { report(e); }
  }
  function runCode(code, name, script) {
    const before = document.currentScript;
    document.currentScript = script || null;
    try { execute(dynamic(code, name === 'inline' ? pageURL : name), name); } catch (e) { uncaught(e); } finally { document.currentScript = before; }
  }
  function runModule(s) {
    const src = s.attrs.src ? resolve(s.attrs.src) : '';
    const url = src || (baseURL || pageURL).split('#')[0] + '#inline' + ++inlines;
    if (!src) sources.set(url, s.textContent);
    return importing(url).then(() => later(s, 'load'), e => { uncaught(e); later(s, 'error'); });
  }
  function scriptAdded(s) {
    if (addedCount >= 300) return;
    const kind = kindOf(s);
    s._ran = true;
    if (kind === 'importmap') takeMap(s);
    else if (kind === 'module') { addedCount++; runModule(s); }
    else if (kind !== 'classic' || s.hasAttribute('nomodule')) return;
    else if (s.attrs.src) { addedCount++; added.push(s); }
    else if (s.childNodes.length) runCode(s.textContent, 'inline', s);
    else s._ran = false;
  }
  let quiet = false;               // the user wants no scripts
  function planScripts() {
    if (quiet) { for (const e of gather(document, () => true)) for (const k of keysOf(e.attrs)) if (k.startsWith('on')) delete e.attrs[k]; return; }
    const late = [], last = [];
    for (const s of document.scripts) {
      const kind = kindOf(s);
      s._ran = true;
      if (kind === 'importmap') takeMap(s);
      else if (kind === 'module') late.push(s);
      else if (kind !== 'classic' || s.hasAttribute('nomodule')) continue;
      else if (s.attrs.src && s.hasAttribute('async')) last.push(s);
      else if (s.attrs.src && s.hasAttribute('defer')) late.push(s);
      else queue.push(s);
    }
    queue.push(...late, ...last);
  }

  // ---- Clicks, keys and what they do by themselves ----

  const mouse = (type, more) => new (type.startsWith('pointer') ? PointerEvent : MouseEvent)(type, Object.assign({ bubbles: true, cancelable: true, composed: true, isTrusted: true, view: window, detail: type === 'click' ? 1 : 0 }, spot, more));
  let edited = null;               // the field typed in since its last "change"
  let under = null;                // what the pointer is over
  const spot = {};                 // where the pointer is
  function settleEdit(next) {
    const e = edited;
    if (!e || e === next) return;
    edited = null;
    e.dispatchEvent(new Event('change', { bubbles: true }));
  }
  // Whether the keys go to what is chosen in the page.
  const writes = () => { const h = hostOf(selection.focusNode), f = document._focus; return !!h && !!f && h.contains(f) && (f === h || !isControl(f)); };
  function focus(el) {
    const old = document._focus || null;
    if (old === el) return;
    settleEdit(el);
    document._focus = el;
    const tell = (n, a, b, other) => { n.dispatchEvent(new FocusEvent(a, { relatedTarget: other, composed: true, view: window })); n.dispatchEvent(new FocusEvent(b, { relatedTarget: other, bubbles: true, composed: true, view: window })); };
    if (old) tell(old, 'blur', 'focusout', el);
    if (el && hostOf(el) === el && !(selection._live && el.contains(selection._live._sc))) { const to = nearest(el, 0); selection.collapse(to[0], to[1]); }
    if (el) tell(el, 'focus', 'focusin', old);
  }
  const focusable = el => el.closest('a[href],button,input,select,textarea,[tabindex]') || hostOf(el);
  const takesFocus = el => { const h = hostOf(el); return h && !el.closest('button,input,select,textarea') ? h : focusable(el); };
  const ticked = el => el instanceof HTMLInputElement && (el.type === 'checkbox' || el.type === 'radio');
  const changedByUser = el => { el.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, isTrusted: true })); el.dispatchEvent(new Event('change', { bubbles: true, isTrusted: true })); };
  // A script's own click(): the event, then what the element does.
  function activate(el) {
    if (el.disabled && isControl(el)) return;
    const was = el.checked;
    if (ticked(el)) el.checked = el.type === 'radio' || !was;
    if (!el.dispatchEvent(mouse('click'))) { if (ticked(el)) el.checked = was; return; }
    if (ticked(el) && el.checked !== was) changedByUser(el);
    if (follow(el)) return;
    const a = el.closest('a[href]'), b = el.closest('button,input');
    if (a && !a.attrs.target) leave(a.href); else if (a) aim(a.href, a.attrs.target);
    else if (b && b.form && b.type === 'submit') b.form.requestSubmit(b);
  }
  // What the page does by itself at a click; true when that is all.
  function follow(el) {
    const near = el.closest('summary,label,a[href],button,input');
    if (!near) return false;
    if (near.type === 'file' && near.localName === 'input') { near.showPicker(); return true; }
    if (near.localName === 'summary') { const d = near.parentNode; if (d.localName === 'details') { d.toggleAttribute('open'); d.dispatchEvent(new Event('toggle')); } return true; }
    if (near.localName === 'label') { const c = near.control; if (c && c !== el && (ticked(c) || c.type === 'file')) { activate(c); return true; } if (c) focus(c); return false; }
    if (near.localName === 'a') {
      const to = near.attrs.href.trim();
      if (/^javascript:/i.test(to)) { try { leave(to); } catch (e) { uncaught(e); } return true; }
      if (to.startsWith('#') || (to.includes('#') && resolve(to).split('#')[0] === pageURL.split('#')[0])) { setHash('#' + resolve(to).split('#').slice(1).join('#')); return true; }
      return false;
    }
    if (near.type === 'reset' && near.form) { near.form.reset(); return true; }
    const d = near.attrs.commandfor || near.attrs.popovertarget;
    const target = d && document.getElementById(d);
    if (target) { if (target.localName === 'dialog') { if (target.open) target.close(); else target.showModal(); } else target.toggleAttribute('data-popover-open'); return true; }
    return false;
  }
  const CODES = { Enter: 13, Escape: 27, Tab: 9, Backspace: 8, Delete: 46, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, PageUp: 33, PageDown: 34, End: 35, Home: 36, ' ': 32 };
  function key(el, name, more) {
    const o = { key: name, code: name, keyCode: CODES[name] ? CODES[name] : name.length === 1 ? name.toUpperCase().charCodeAt(0) : 0, bubbles: true, cancelable: true, composed: true, isTrusted: true, view: window };
    Object.assign(o, more);
    o.which = o.keyCode;
    let on = el.dispatchEvent(new KeyboardEvent('keydown', o));
    if (on) on = el.dispatchEvent(new KeyboardEvent('keypress', o));
    return [on, () => el.dispatchEvent(new KeyboardEvent('keyup', o))];
  }

  // ---- The page for Point ----

  // Frameworks keep their handlers on the element, and listen on a container.
  const HANDLERS = /^on(Click|MouseDown|MouseUp|PointerDown|PointerUp)$/;
  function clickable(n) {
    if (n.onclick || n.attrs.onclick || n.onmousedown || n.onpointerdown || n.__click || n.$$click || n.__mousedown || n.__pointerdown) return true;
    if (n._on) for (const t of CLICKS) if (n._on[t] && n._on[t].length) return !keysOf(n).some(k => k.startsWith('_reactListening') || k.startsWith('__reactContainer'));
    for (const k in n) { if (!has(n, k)) break; if (k.startsWith('__reactProps$')) { for (const p in n[k]) if (HANDLERS.test(p)) return true; break; } }
    return false;
  }
  // A drawing, with the symbols it takes from elsewhere in the page or from
  // other files put inside it.
  const symbols = new Map();       // the address of a file → what it holds
  function symbol(ref, svg) {
    const [file, id] = ref.split('#');
    if (!id) return null;
    if (!file) return document.getElementById(id);
    const url = resolve(file);
    const got = symbols.get(url);
    if (Array.isArray(got)) { got.push(svg); return null; }
    if (got !== undefined) return got && got.get(id) || null;
    symbols.set(url, [svg]);
    const come = m => { const all = symbols.get(url); symbols.set(url, m); for (const e of all) touch(e); };
    fetch(url).then(r => r.ok ? r.text() : '').then(t => {
      const m = new Map();
      for (const n of parseHTML(t, new SVGElement('svg'))) if (n instanceof Element) for (const e of [n, ...gather(n, e => !!e.attrs.id)]) if (!m.has(e.attrs.id)) m.set(e.attrs.id, e);
      come(m);
    }).catch(() => come(null));
    return null;
  }
  function drawing(svg) {
    let text = serialize(svg);
    if (!text.includes('<use')) return text;
    const inside = new Set(gather(svg, e => !!e.attrs.id).map(e => e.attrs.id));
    let defs = '';
    const look = (top, deep) => {
      for (const u of gather(top, e => e.localName === 'use')) {
        const ref = u.attrs.href || u.attrs['xlink:href'] || '', id = ref.split('#')[1];
        if (!id || inside.has(id) || deep > 4) continue;
        const e = symbol(ref, svg);
        if (!e) continue;
        inside.add(id);
        defs += serialize(e);
        look(e, deep + 1);
      }
    };
    look(svg, 0);
    text = text.replace(/(<use\b[^>]*?\shref=")[^"#]+#/g, '$1#').replace(/(<use\b[^>]*?\sxlink:href=")[^"#]+#/g, '$1#');
    return defs ? text.replace(/<\/svg>$/, '<defs>' + defs + '</defs></svg>') : text;
  }
  const listens = n => !!n && !!n._on && [...CLICKS].some(t => n._on[t] && n._on[t].length);
  let sent = new Set();            // the elements Point has
  let everywhere = false;          // whether someone above listens for clicks
  let old = null;                  // what changed and all around it: the rest is not told again
  // A child of `of`: its number alone when Point has it there, as it is.
  const child = (of, k, inside, host) => {
    if (!(k instanceof Element)) return k._data;
    const there = old && of._told && of._told.has(k._id);
    shownNow.add(k._id);
    if (there && !old.has(k) && of._deep === inside) return k._id;
    const before = old;
    if (!there) old = null;
    const d = host ? shaded(k, host, inside) : dump(k, inside);
    old = before;
    return d;
  };
  let shownNow = new Set(), bare = false, told = new Set();
  // The children `from` shows, which Point will know after.
  function children(of, from, inside, host) {
    const before = shownNow, out = [];
    shownNow = new Set();
    for (const k of from) if (!(k instanceof Comment)) out.push(child(of, k, inside, host));
    of._told = shownNow; of._deep = inside; shownNow = before;
    return out;
  }
  // The element whose shadow root has `n`.
  const home = n => { const r = n.getRootNode(); return r instanceof ShadowRoot ? r.host : null; };
  function dump(node, inside, host) {
    if (node instanceof Text) return node._data;
    const tag = node.localName, empty = bare;
    bare = false;
    if (tag === 'script' || tag === 'template' || tag === 'noscript') return [tag, {}, [], 0];
    const attrs = {};
    for (const k in node.attrs) if (!(k[0] === 'o' && k[1] === 'n') && k !== 'data-jc' && k !== 'srcdoc') attrs[k] = node.attrs[k];
    if (node === document.fullscreenElement) attrs['data-full'] = '';
    const id = node._id;
    if (tag === 'iframe') attrs['data-film'] = 'film:' + id;
    sent.add(id); byId.set(id, node); told.add(id);
    const own = clickable(node);
    if (own || inside || node instanceof Control || tag === 'summary' || ((everywhere || tag === 'a' || tag === 'label') && (tag === 'a' || tag === 'label' || attrs.role === 'button' || attrs.tabindex !== undefined || attrs['data-action'] !== undefined)))
      { attrs['data-jc'] = String(id); byId.set(id, node); }
    if (tag === 'svg') { return ['svg', attrs, [drawing(node)], id]; }
    if (tag === 'canvas') { if (node._made) attrs['data-film'] = 'film:' + id; return [tag, attrs, [], id]; }
    if (node instanceof HTMLImageElement) node._dump(attrs);
    if (node instanceof HTMLInputElement) { if (ticked(node)) { if (node.checked) attrs.checked = ''; else delete attrs.checked; } else if (node.type === 'file') { const f = node.files; attrs.value = f.length > 1 ? f[0].name + ' +' + (f.length - 1) : f.length ? f[0].name : ''; } else if (node._value !== undefined) attrs.value = node._value; }
    else if (tag === 'textarea') return [tag, attrs, [node.value], id];
    else if (tag === 'option') { if (node.selected) attrs.selected = ''; else delete attrs.selected; }
    else if (tag === 'style') return [tag, attrs, [node._sheet && node.sheet ? node._sheet.text : node.textContent], id];
    else if (tag === 'video' || tag === 'audio') { delete attrs.src; if (node._m.shown || node._m.known && !attrs.poster) attrs['data-film'] = 'film:' + id; return [tag, attrs, [], id]; }
    const deep = inside || (own && node.parentNode !== document.body);
    if (node.shadow) {
      attrs['data-shadow'] = '';
      const styles = (node.shadow._sheets || []).map(s => ['style', { 'data-scope': tag }, [s.text], 0]);
      return [tag, attrs, [...styles, ...children(node, node.shadow.childNodes, deep, node)], id];
    }
    return [tag, attrs, empty ? [] : children(node, node.childNodes, deep, host || null), id];
  }
  // A piece of a shadow root: its slots show the host's own children.
  function shaded(node, host, inside) {
    if (!(node instanceof Element)) return dump(node, inside);
    if (node.localName === 'slot') {
      const given = node.assignedNodes();
      sent.add(node._id); byId.set(node._id, node); told.add(node._id);
      return ['slot', Object.assign({}, node.attrs), given.length ? children(node, given, inside, home(host)) : children(node, node.childNodes, inside, host), node._id];
    }
    const kids = node.childNodes;
    if (node.shadow || node instanceof Control || /^(svg|canvas|style|video|audio|script|template)$/.test(node.localName)) {
      const d = dump(node, inside, host);
      if (node.localName === 'style') d[1]['data-scope'] = host.localName;
      return d;
    }
    bare = true;
    const d = dump(node, inside);
    const deep = inside || clickable(node);
    d[2] = children(node, kids, deep, host);
    return d;
  }
  let looks = '';                  // the styles in the head, as Point has them
  const headLooks = () => {
    const h = document.head;
    return (document._sheets || []).map(s => s.text).join('\n') + (h ? gather(h, e => e.localName === 'style' || e.localName === 'link').map(e => e.localName === 'link' ? (e.attrs.rel || '') + (e.attrs.href || '') + (e.attrs.media || '') + e.hasAttribute('disabled') : e._sheet && e.sheet ? e._sheet.text : e.textContent).join('\n') : '');
  };
  // What changed, as the smallest pieces that hold it; null for all of it.
  function pieces() {
    if (tints.size > 400) return null;
    for (const n of tints.keys()) if (n.localName === 'link' || n.localName === 'style') return null;
    if (!sent.size || changed.size >= 400) return null;
    const head = document.head, body = document.body, html = document.documentElement;
    const out = new Set();
    for (let n of changed) {
      if (n === document) { if (headLooks() !== looks) return null; continue; }
      if (!n.isConnected) continue;
      if (head && head.contains(n)) { if (headLooks() !== looks) return null; continue; }
      let piece = null;
      for (let e = n; e; e = e.parentNode || (e instanceof ShadowRoot ? e.host : null)) {
        if (!(e instanceof Element)) continue;
        // A picture and a list go as one.
        if (e._ns || e.localName === 'select' || !sent.has(e._id)) { piece = null; if (sent.has(e._id) && !(e._ns && e.localName !== 'svg')) piece = e; } else if (!piece) piece = e;
      }
      if (!piece || piece === html) return null;
      out.add(piece);
    }
    const all = [...out].filter(p => { for (let n = p.parentNode; n; n = n.parentNode || (n instanceof ShadowRoot ? n.host : null)) if (out.has(n)) return false; return true; });
    if (all.length > 200) return null;
    old = new Set();
    const hosts = new Set();
    const mark = (e, slots) => {
      for (; e; e = e.parentNode || (e instanceof ShadowRoot ? e.host : null)) {
        // What it is given is shown in its slots.
        const more = slots && e.shadow && !hosts.has(e);
        if (!more && old.has(e)) return;
        old.add(e);
        if (more) { hosts.add(e); for (const s of gather(e.shadow, k => k.localName === 'slot')) mark(s, true); }
        slots = !!e.parentNode && !!e.parentNode.shadow;
      }
    };
    for (const n of changed) mark(n, true);
    return all;
  }
  // What changed in the document since Point last knew, put in `out`.
  function flush(out, whole) {
    const some = whole ? null : pieces();
    everywhere = [window, document, document.body, document.documentElement].some(listens) || !!document.body && document.body.childNodes.some(n => n instanceof Element && (listens(n) || keysOf(n).some(k => k.startsWith('__reactContainer') || k.startsWith('_reactListening'))));
    if (some) {
      const light = [], whole = [];
      told = new Set();
      // The element whose shadow root shows `n`, unless `n` is given to it.
      for (const n of some) {
        let inside = false;
        for (let e = n.parentNode; e && e !== document.body; e = e.parentNode || (e instanceof ShadowRoot ? e.host : null)) if (e instanceof Element && clickable(e) && e.parentNode !== document.body) { inside = true; break; }
        const host = home(n);
        whole.push([n._id, host ? shaded(n, host, inside) : dump(n, inside)]);
      }
      old = null;
      for (const [n, names] of tints) if (n.isConnected && sent.has(n._id) && !told.has(n._id)) { const o = {}; for (const k of names) o[k] = k in n.attrs ? n.attrs[k] : null; light.push([n._id, 0, o]); }
      if (whole.length || light.length) out.patch = whole.concat(light);
    } else {
      { const kept = [...waited].map(id => [id, byId.get(id)]); byId.clear(); sent.clear(); for (const [id, e] of kept) if (e) byId.set(id, e); }
      looks = headLooks();
      const top = document.childNodes.filter(k => k instanceof Element).map(k => dump(k, false));
      const sheets = (document._sheets || []).map(s => ['style', {}, [s.text], 0]);
      if (sheets.length && top[0]) top[0][2].unshift(...sheets);
      out.dom = top;
    }
    dirty = false; changed = new Set(); tints = new Map();
  }
  // Asks Point how the page looks now, told first of what changed: a page
  // that changes and measures without end gets old measures after a while.
  let spent = 0;
  const waited = new Set();        // scripts on their way
  function ask(what, about) {
    measured = true;
    if (dirty && spent < 3000) {
      const start = Date.now(), out = {};
      flush(out, false);
      if (out.dom || out.patch) host(4, toText(out));
      const got = host(what, String(about));
      spent += Date.now() - start;
      return got ? fromUtf8(got) : null;
    }
    const got = host(what, String(about));
    return got ? fromUtf8(got) : null;
  }
  function state(whole) {
    const out = { fetch: fetches, errors: errors.splice(0), go, next: 0, title: document.title };
    fetches = []; go = null;
    tell2d(); measures.clear();
    for (const m of medias) m._sync();
    if (fullTurn !== null) { out.full = fullTurn; fullTurn = null; }
    for (const f of framesAll) f._sync();
    if (frameDo.length) out.frames = frameDo.splice(0);
    if (toCopy !== null) { out.copy = toCopy; toCopy = null; }
    const live = selection._live, a = live && placeOf(selection.anchorNode, selection.anchorOffset), b = a && placeOf(selection.focusNode, selection.focusOffset);
    const mark = b ? toText([a, b, writes()]) : '';
    if (mark !== marked) { marked = mark; out.caret = mark ? JSON.parse(mark) : false; }
    if (mails.length) out.mail = mails.splice(0);
    if (ups.length) out.up = ups.splice(0).pop();
    if (acting.length) out.play = acting.splice(0);
    if (films.length) out.films = films.splice(0);
    if (errands.length) out.errands = errands.splice(0);
    if (post) { out.post = post; post = null; }
    if (choosing) { out.choose = [choosing.multiple, choosing.attrs.accept || '']; chooser = choosing; choosing = null; }
    if (scrolls.length) out.scroll = scrolls.splice(0);
    if (windows.length) { out.open = windows; windows = []; }
    if (said.length) { out.say = said; said = []; }
    if (moved) { out.url = pageURL; out.at = visit; out.of = visits.length; moved = false; }
    if (cookies.length) { out.cookies = cookies; cookies = []; }
    if (local.changed) { out.local = Object.fromEntries(local.map); local.changed = false; }
    if (session.changed) { out.session = Object.fromEntries(session.map); session.changed = false; }
    if (timers.length) { let at = Infinity; for (const t of timers) at = Math.min(at, t.at); out.next = Math.max(50, at - Date.now()); }
    out.scripts = added.map(s => ({ src: resolve(s.attrs.src), id: s._id }));
    for (const s of added) { byId.set(s._id, s); waited.add(s._id); }
    added = [];
    if (dirty || whole) flush(out, whole);
    spent = 0;
    out.places = measured;
    return toText(out);
  }

  // ---- Everything else a page expects to find ----

  class DOMException extends Error {
    constructor(message, name) { super(message); Object.defineProperty(this, 'name', { value: name || 'Error', configurable: true }); }
    get code() { return { NotFoundError: 8, NotSupportedError: 9, SyntaxError: 12, AbortError: 20, QuotaExceededError: 22 }[this.name] || 0; }
  }
  // A copy for `to`, another global object (a worker's) or this one's; what is
  // in `moved` goes there itself.
  function structuredClone(v, seen, to, moved) {
    to = to || window;
    seen = seen instanceof Map ? seen : new Map();
    const kind = v !== null && typeof v === 'object' ? Object.prototype.toString.call(v).slice(8, -1) : '';
    const of = x => structuredClone(x, seen, to, moved);
    if (v === null || typeof v !== 'object') { if (typeof v === 'function' || typeof v === 'symbol') throw new DOMException('The object could not be cloned', 'DataCloneError'); return v; }
    if (seen.has(v)) return seen.get(v);
    if (v instanceof Date) return new Date(+v);
    if (kind === 'RegExp') return new to.RegExp(v.source, v.flags);
    if (v instanceof ArrayBuffer) { const b = moved && moved.includes(v) ? v.transfer() : v.slice(0); seen.set(v, b); return b; }
    if (ArrayBuffer.isView(v)) { const b = new v.constructor(of(v.buffer), v.byteOffset, v instanceof DataView ? v.byteLength : v.length); seen.set(v, b); return b; }
    if (v instanceof Node) throw new DOMException('The object could not be cloned', 'DataCloneError');
    const keep = o => { seen.set(v, o); return o; };
    if (v instanceof Map) { const o = keep(new Map()); for (const [a, b] of v) o.set(of(a), of(b)); return o; }
    if (v instanceof Set) { const o = keep(new Set()); for (const a of v) o.add(of(a)); return o; }
    if (kind === 'Error' || v instanceof Error) { const o = keep(new (/^(Eval|Range|Reference|Syntax|Type|URI)Error$/.test(v.name) ? to[v.name] : to.Error)(v.message)); o.stack = v.stack; return o; }
    if (v instanceof ImageData) return new ImageData(v.data.slice(), v.width, v.height);
    if (v instanceof ImageBitmap) return moved && moved.includes(v) ? v : v._copy();
    if (v instanceof DOMMatrix) return DOMMatrix.fromMatrix(v);
    if (v instanceof Blob || v instanceof MessagePort || v instanceof CryptoKey || v instanceof OffscreenCanvas) return v;
    if (v instanceof EventTarget || v instanceof Response || v instanceof ReadableStream) throw new DOMException('The object could not be cloned', 'DataCloneError');
    const o = keep(Array.isArray(v) ? new to.Array(v.length) : new to.Object());
    for (const k of keysOf(v)) o[k] = of(v[k]);
    return o;
  }
  class MessagePort extends EventTarget {
    postMessage(data, passed) {
      if (this._far) { mailTo(this._far[0], data, '*', this._far[1], Array.isArray(passed) ? passed : passed && passed.transfer); return; }
      const other = this._other;
      if (!other) return;
      const moved = Array.isArray(passed) ? passed : passed && passed.transfer || [];
      data = structuredClone(data, null, other._home, moved);
      const come = () => timer(() => atHome(other._home, () => other.dispatchEvent(new MessageEvent('message', { data, ports: moved.filter(p => p instanceof MessagePort) }))), 0, false, []);
      if (other._held) other._held.push(come); else come();
    }
    // What comes before somebody listens waits.
    start() { const all = this._held; this._held = null; if (all) for (const f of all) f(); }
    get onmessage() { return this._hears || null; }
    set onmessage(f) { this._hears = f; this.start(); if (atWork) this._home = atWork.g; }
    close() { }
  }
  class MessageChannel { constructor() { this.port1 = new MessagePort(); this.port2 = new MessagePort(); this.port1._held = []; this.port2._held = []; this.port1._other = this.port2; this.port2._other = this.port1; } }
  const channels = new Set();
  class BroadcastChannel extends EventTarget {
    constructor(name) { super(); this.name = String(name); channels.add(this); }
    postMessage(data) {
      if (!channels.has(this)) throw new DOMException('The channel is closed', 'InvalidStateError');
      for (const c of channels) if (c !== this && c.name === this.name) { const copy = structuredClone(data, null, c._home); timer(() => { if (channels.has(c)) atHome(c._home, () => c.dispatchEvent(new MessageEvent('message', { data: copy, origin: window.origin }))); }, 0, false, []); }
    }
    close() { channels.delete(this); }
  }

  // ---- indexedDB ----
  // Everything in memory, in order; what changed goes to the disk a little
  // after its transaction, a file for each store.

  const badData = (s, name) => { throw new DOMException(s, name || 'DataError'); };
  // A key as it is kept: a number, a string, a Date, bytes, a list of them.
  function keyOf(v, deep) {
    if (typeof v === 'string' || typeof v === 'number' && v === v) return v;
    if (v instanceof Date && +v === +v) return new Date(+v);
    if (v instanceof ArrayBuffer || ArrayBuffer.isView(v)) return bytesOf(v).slice().buffer;
    if (Array.isArray(v) && (deep || 0) < 100) return listOf(v, x => keyOf(x, (deep || 0) + 1));
    return badData('The parameter is not a valid key.');
  }
  const rankOf = k => typeof k === 'number' ? 0 : k instanceof Date ? 1 : typeof k === 'string' ? 2 : Array.isArray(k) ? 4 : 3;
  function order(a, b) {
    const r = rankOf(a), s = rankOf(b);
    if (r !== s) return r < s ? -1 : 1;
    if (r === 1) { a = +a; b = +b; }
    if (r < 3) return a < b ? -1 : a > b ? 1 : 0;
    if (r === 3) { a = new Uint8Array(a); b = new Uint8Array(b); }
    for (let i = 0; i < a.length && i < b.length; i++) { const c = r === 3 ? a[i] - b[i] : order(a[i], b[i]); if (c) return c < 0 ? -1 : 1; }
    return a.length < b.length ? -1 : a.length > b.length ? 1 : 0;
  }
  const alongPath = (v, path) => { for (const p of path === '' ? [] : path.split('.')) { if (v === undefined || v === null) return undefined; v = v[p]; } return v; };
  const fromPath = (v, path) => Array.isArray(path) ? path.map(p => alongPath(v, p)) : alongPath(v, path);
  // The first of `list` (rows [key, primary]) not before `key` (and `main`).
  function seek(list, key, main, after) {
    let a = 0, b = list.length;
    while (a < b) {
      const m = a + b >> 1;
      let c = order(list[m][0], key);
      if (!c && main !== undefined) c = order(list[m][1], main);
      if (c < 0 || after && !c) a = m + 1; else b = m;
    }
    return a;
  }
  class IDBKeyRange {
    constructor(lower, upper, lowerOpen, upperOpen) { Object.assign(this, { lower, upper, lowerOpen: !!lowerOpen, upperOpen: !!upperOpen }); }
    static only(k) { k = keyOf(k); return new IDBKeyRange(k, k); }
    static lowerBound(k, open) { return new IDBKeyRange(keyOf(k), undefined, open, true); }
    static upperBound(k, open) { return new IDBKeyRange(undefined, keyOf(k), true, open); }
    static bound(a, b, x, y) { a = keyOf(a); b = keyOf(b); const c = order(a, b); if (c > 0 || !c && (x || y)) badData('The lower key is greater than the upper key.'); return new IDBKeyRange(a, b, x, y); }
    includes(k) { k = keyOf(k); const a = this.lower === undefined ? 1 : order(k, this.lower), b = this.upper === undefined ? -1 : order(k, this.upper); return (a > 0 || !a && !this.lowerOpen) && (b < 0 || !b && !this.upperOpen); }
  }
  const ALL = new IDBKeyRange(undefined, undefined, true, true);
  const rangeOf = q => q === undefined || q === null ? ALL : q instanceof IDBKeyRange ? q : IDBKeyRange.only(q);
  const rowsIn = (list, r) => [r.lower === undefined ? 0 : seek(list, r.lower, undefined, r.lowerOpen), r.upper === undefined ? list.length : seek(list, r.upper, undefined, !r.upperOpen)];
  const listNames = all => { const o = [...all].map(String).sort(); return Object.defineProperties(o, { contains: { value: n => o.includes(String(n)) }, item: { value: i => i in o ? o[i] : null } }); };

  // The data: name -> { name, version, stores: name -> { path, auto, next, rows, indexes }, open, queue }
  const bases_ = new Map();
  const kept = name => { const b = host(11, name); if (!b) return null; try { return JSON.parse(plainText(b)); } catch (_) { return null; } };
  const keepAs = (name, v) => { if (!host(12, name + '\0' + (v === null ? '' : toText(v)))) report('indexedDB: not saved'); };
  let allNames = null;             // name -> version, of those on the disk
  const known = () => allNames || (allNames = new Map(kept('list') || []));
  const newStore = (path, auto) => ({ path, auto, next: 1, rows: [], indexes: new Map() });
  function indexRows(store, ix) {
    ix.rows = [];
    for (const [k, v] of store.rows) for (const x of indexKeys(ix, v)) ix.rows.push([x, k]);
    ix.rows.sort((a, b) => order(a[0], b[0]) || order(a[1], b[1]));
  }
  function indexKeys(ix, v) {
    let k; try { k = fromPath(v, ix.path); } catch (_) { return []; }
    if (ix.many && Array.isArray(k)) { const out = []; for (const x of k) { try { const y = keyOf(x); if (!out.some(o => !order(o, y))) out.push(y); } catch (_) { } } return out; }
    try { return [keyOf(k)]; } catch (_) { return []; }
  }
  function baseOf(name) {
    let b = bases_.get(name);
    if (b) return b;
    b = { name, version: 0, stores: new Map(), open: new Set(), going: [], dirty: new Set(), shape: false, asks: [], timer: 0 };
    if (known().has(name)) {
      const about = kept('db\0' + name);
      if (about) {
        b.version = about.version;
        for (const [n, path, auto, next, indexes] of about.stores) {
          const s = newStore(path, auto);
          s.next = next;
          s.rows = (kept('st\0' + name + '\0' + n) || []).map(([k, v]) => [unpacked(k), unpacked(v)]);
          for (const [i, p, unique, many] of indexes) { const ix = { path: p, unique, many }; indexRows(s, ix); s.indexes.set(i, ix); }
          b.stores.set(n, s);
        }
      }
    }
    bases_.set(name, b);
    return b;
  }
  function saveBase(b) {
    if (b.timer) return;
    b.timer = timer(() => {
      b.timer = 0;
      if (bases_.get(b.name) !== b) return;
      for (const n of b.dirty) keepAs('st\0' + b.name + '\0' + n, b.stores.has(n) ? b.stores.get(n).rows.map(([k, v]) => [packed(k), packed(v)]) : null);
      b.dirty.clear();
      keepAs('db\0' + b.name, { version: b.version, stores: [...b.stores].map(([n, s]) => [n, s.path, s.auto, s.next, [...s.indexes].map(([i, x]) => [i, x.path, x.unique, x.many])]) });
      if (known().get(b.name) !== b.version) { known().set(b.name, b.version); keepAs('list', [...known()]); }
    }, 300, false, []);
  }

  class IDBRequest extends EventTarget {
    constructor(source, tx) { super(); Object.assign(this, { source: source || null, transaction: tx || null, readyState: 'pending', onsuccess: null, onerror: null }); Object.defineProperties(this, { _up: { value: tx }, _home: { value: atWork ? atWork.g : undefined } }); }
    get result() { if (this.readyState === 'pending') badData('The request has not finished.', 'InvalidStateError'); return this._result; }
    get error() { if (this.readyState === 'pending') badData('The request has not finished.', 'InvalidStateError'); return this._error || null; }
    _tell(event) { return atHome(this._home, () => this.dispatchEvent(event)); }
    _good(v) { this.readyState = 'done'; this._result = v; this._error = null; this._tell(new Event('success')); }
    _bad(e) { this.readyState = 'done'; this._result = undefined; this._error = e; return this._tell(new Event('error', { bubbles: true, cancelable: true })); }
  }
  class IDBOpenDBRequest extends IDBRequest { constructor() { super(); this.onblocked = this.onupgradeneeded = null; } }
  class IDBVersionChangeEvent extends Event { constructor(type, o) { super(type, o); this.oldVersion = o && o.oldVersion || 0; this.newVersion = o && o.newVersion !== undefined ? o.newVersion : null; } }

  class IDBTransaction extends EventTarget {
    constructor(db, names, mode) {
      super();
      Object.assign(this, { db, mode, objectStoreNames: listNames(names), error: null, onabort: null, oncomplete: null, onerror: null });
      for (const [k, value] of Object.entries({ _up: db, _home: db._home, _todo: [], _undo: [], _touched: new Set(), _made: new Map() })) Object.defineProperty(this, k, { value });
      this._end = false; this._on_ = false;
      Object.defineProperties(this, { _end: { enumerable: false }, _on_: { enumerable: false } });
      db._base.going.push(this);
      timer(() => this._go(), 0, false, []);
    }
    get durability() { return 'default'; }
    // Whether those before it leave it the way.
    _free() {
      for (const t of this.db._base.going) {
        if (t === this) return true;
        if ((this.mode !== 'readonly' || t.mode !== 'readonly') && t.objectStoreNames.some(n => this.objectStoreNames.includes(n))) return false;
      }
      return true;
    }
    _go() {
      if (this._end || this._on_ || !this._free()) return;
      this._on_ = true;
      const step = () => {
        if (this._end) return;
        const next = this._todo.shift();
        if (!next) { if (this._hold) return; this.commit(); return; }
        const [r, f] = next;
        let v, wrong = null;
        try { v = f(); } catch (e) { wrong = e; }
        if (!wrong) r._good(v);
        else if (r._bad(wrong) !== false && !this._end) this._abort(wrong);
        timer(step, 0, false, []);
      };
      this._step = step;
      step();
    }
    _ask(source, f) {
      if (this._end) badData('The transaction has finished.', 'TransactionInactiveError');
      const r = new IDBRequest(source, this);
      this._todo.push([r, f]);
      return r;
    }
    _write() { if (this.mode === 'readonly') badData('The transaction is read-only.', 'ReadOnlyError'); }
    _close() {
      this._end = true;
      const b = this.db._base;
      b.going.splice(b.going.indexOf(this), 1);
      for (const t of b.going.slice()) t._go();
    }
    objectStore(name) {
      name = String(name);
      if (this._end) badData('The transaction has finished.', 'InvalidStateError');
      const s = this.db._base.stores.get(name);
      if (!s || !this.objectStoreNames.includes(name) && this.mode !== 'versionchange') badData("'" + name + "' is not in this transaction.", 'NotFoundError');
      let o = this._made.get(name);
      if (!o || o._s !== s) this._made.set(name, o = new IDBObjectStore(this, name, s));
      return o;
    }
    commit() {
      if (this._end) return;
      if (this._todo.length) return;
      const b = this.db._base;
      this._close();
      if (this._touched.size || this.mode === 'versionchange') { for (const n of this._touched) b.dirty.add(n); saveBase(b); }
      atHome(this._home, () => this.dispatchEvent(new Event('complete')));
      if (this._after) this._after(true);
    }
    abort() { if (this._end) badData('The transaction has finished.', 'InvalidStateError'); this._abort(null); }
    _abort(e) {
      for (const f of this._undo.reverse()) f();
      const left = this._todo.splice(0);
      this.error = e; this._close();
      timer(() => {
        for (const [r] of left) r._bad(new DOMException('The transaction was aborted.', 'AbortError'));
        atHome(this._home, () => this.dispatchEvent(new Event('abort', { bubbles: true })));
        if (this._after) this._after(false);
      }, 0, false, []);
    }
  }

  // What stores and indexes have in common: rows in order.
  class Rows {
    _look(q, f) { const r = rangeOf(q); this._alive(); return this.transaction_()._ask(this, () => f(rowsIn(this._rows(), r))); }
    _alive() { }
    get(q) { if (!arguments.length) throw new TypeError('A key is wanted'); if (q === undefined) badData('No key.'); return this._look(q, ([a, b]) => a < b ? this._copy(a) : undefined); }
    getKey(q) { if (!arguments.length) throw new TypeError('A key is wanted'); if (q === undefined) badData('No key.'); return this._look(q, ([a, b]) => a < b ? this._main(a) : undefined); }
    count(q) { return this._look(q, ([a, b]) => Math.max(0, b - a)); }
    getAll(q, n) { return this._look(q, ([a, b]) => { const out = [], end = n ? Math.min(b, a + n) : b; for (let i = a; i < end; i++) out.push(this._copy(i)); return out; }); }
    getAllKeys(q, n) { return this._look(q, ([a, b]) => { const out = [], end = n ? Math.min(b, a + n) : b; for (let i = a; i < end; i++) out.push(this._main(i)); return out; }); }
    openCursor(q, way) { return this._cursor(q, way, true); }
    openKeyCursor(q, way) { return this._cursor(q, way, false); }
    _cursor(q, way, full) {
      way = way || 'next';
      if (!/^(next|prev)(unique)?$/.test(way)) throw new TypeError('Not a direction: ' + way);
      const c = new (full ? IDBCursorWithValue : IDBCursor)(this, rangeOf(q), way, full);
      return c.request = this.transaction_()._ask(this, () => c._move(1));
    }
  }
  const copyOut = v => structuredClone(v, null, atWork ? atWork.g : undefined);
  class IDBObjectStore extends Rows {
    constructor(tx, name, s) { super(); Object.assign(this, { name, transaction: tx, keyPath: s.path, autoIncrement: s.auto }); Object.defineProperty(this, '_s', { value: s }); Object.defineProperty(this, '_ix', { value: new Map() }); }
    transaction_() { return this.transaction; }
    _alive() { if (this.transaction.db._base.stores.get(this.name) !== this._s) badData('The store has been deleted.', 'InvalidStateError'); }
    get indexNames() { return listNames(this._s.indexes.keys()); }
    _rows() { return this._s.rows; }
    _copy(i) { return copyOut(this._s.rows[i][1]); }
    _main(i) { return copyOut(this._s.rows[i][0]); }
    add(v, k) { return this._put(v, k, true); }
    put(v, k) { return this._put(v, k, false); }
    _put(v, k, fresh, at) {
      const s = this._s, tx = this.transaction;
      this._alive();
      if (tx._end) badData('The transaction has finished.', 'TransactionInactiveError');
      tx._write();
      v = structuredClone(v);
      if (s.path !== null) {
        if (k !== undefined) badData('The store has keys of its own.');
        const own = fromPath(v, s.path);
        if (own === undefined && s.auto) { if (typeof v !== 'object' || !v) badData('No place for the key.'); }
        else k = keyOf(own);
      } else if (k !== undefined) k = keyOf(k);
      else if (!s.auto) badData('The store needs a key.');
      return tx._ask(at || this, () => {
        if (k === undefined) {
          k = s.next++;
          if (s.path !== null) { const p = s.path.split('.'), last = p.pop(); let o = v; for (const x of p) o = o[x] = o[x] || {}; o[last] = k; }
        } else if (s.auto && typeof k === 'number' && k >= s.next) s.next = Math.floor(k) + 1;
        const i = seek(s.rows, k), old = i < s.rows.length && !order(s.rows[i][0], k) ? s.rows[i] : null;
        if (old && fresh) badData('Key already exists in the object store.', 'ConstraintError');
        for (const [n, ix] of s.indexes) if (ix.unique) for (const x of indexKeys(ix, v)) { const j = seek(ix.rows, x); if (j < ix.rows.length && !order(ix.rows[j][0], x) && order(ix.rows[j][1], k)) badData("Index '" + n + "' has that key already.", 'ConstraintError'); }
        if (old) this._out(i);
        this._in_([k, v], i);
        return copyOut(k);
      });
    }
    _in_(row, i, quiet) {
      const s = this._s;
      s.rows.splice(i, 0, row);
      for (const ix of s.indexes.values()) for (const x of indexKeys(ix, row[1])) ix.rows.splice(seek(ix.rows, x, row[0]), 0, [x, row[0]]);
      if (!quiet) { this.transaction._touched.add(this.name); this.transaction._undo.push(() => this._out(seek(s.rows, row[0]), true)); }
    }
    _out(i, quiet) {
      const s = this._s, row = s.rows[i];
      s.rows.splice(i, 1);
      for (const ix of s.indexes.values()) for (const x of indexKeys(ix, row[1])) { const j = seek(ix.rows, x, row[0]); if (j < ix.rows.length && !order(ix.rows[j][1], row[0])) ix.rows.splice(j, 1); }
      if (!quiet) { this.transaction._touched.add(this.name); this.transaction._undo.push(() => this._in_(row, seek(s.rows, row[0]), true)); }
    }
    delete(q) {
      if (q === undefined || q === null) badData('No key.');
      this.transaction._write();
      return this._look(q, ([a, b]) => { for (let i = b - 1; i >= a; i--) this._out(i); });
    }
    clear() {
      const s = this._s, tx = this.transaction;
      this._alive(); tx._write();
      return tx._ask(this, () => {
        const rows = s.rows, all = [...s.indexes.values()].map(ix => [ix, ix.rows]);
        s.rows = []; for (const [ix] of all) ix.rows = [];
        tx._touched.add(this.name); tx._undo.push(() => { s.rows = rows; for (const [ix, r] of all) ix.rows = r; });
      });
    }
    createIndex(name, path, o) {
      const tx = this.transaction, s = this._s;
      if (tx.mode !== 'versionchange') badData('Only while the version changes.', 'InvalidStateError');
      name = String(name); o = o || {};
      if (s.indexes.has(name)) badData("There is an index '" + name + "' already.", 'ConstraintError');
      const ix = { path: Array.isArray(path) ? path.map(String) : String(path), unique: !!o.unique, many: !!o.multiEntry };
      indexRows(s, ix);
      s.indexes.set(name, ix);
      tx._undo.push(() => s.indexes.delete(name));
      if (ix.unique && ix.rows.some((r, i) => i && !order(r[0], ix.rows[i - 1][0]))) tx._todo.push([new IDBRequest(this, tx), () => badData('The keys are not unique.', 'ConstraintError')]);
      return this.index(name);
    }
    deleteIndex(name) {
      const tx = this.transaction, ix = this._s.indexes.get(name = String(name));
      if (tx.mode !== 'versionchange') badData('Only while the version changes.', 'InvalidStateError');
      if (!ix) badData("No index '" + name + "'.", 'NotFoundError');
      this._s.indexes.delete(name); this._ix.delete(name);
      tx._undo.push(() => { indexRows(this._s, ix); this._s.indexes.set(name, ix); });
    }
    index(name) {
      const ix = this._s.indexes.get(name = String(name));
      if (!ix) badData("No index '" + name + "'.", 'NotFoundError');
      let o = this._ix.get(name);
      if (!o) this._ix.set(name, o = new IDBIndex(this, name, ix));
      return o;
    }
  }
  class IDBIndex extends Rows {
    constructor(store, name, ix) { super(); Object.assign(this, { name, objectStore: store, keyPath: ix.path, unique: ix.unique, multiEntry: ix.many }); Object.defineProperty(this, '_x', { value: ix }); }
    transaction_() { return this.objectStore.transaction; }
    _rows() { return this._x.rows; }
    _copy(i) { const rows = this.objectStore._s.rows; return copyOut(rows[seek(rows, this._x.rows[i][1])][1]); }
    _main(i) { return copyOut(this._x.rows[i][1]); }
  }
  class IDBCursor {
    constructor(source, range, direction, full) { Object.assign(this, { source, direction, key: undefined, primaryKey: undefined, request: null }); for (const [k, value] of Object.entries({ _range: range, _full: full, _at: { row: null, ready: false } })) Object.defineProperty(this, k, { value }); }
    // `n` rows on, or to the first not before `key` (and `main`).
    _move(n, key, main) {
      const list = this.source._rows(), byIndex = this.source instanceof IDBIndex, back = this.direction[0] === 'p', once = this.direction.endsWith('unique');
      let [a, b] = rowsIn(list, this._range), row = this._at.row, i;
      // In a store a row is [key, value]: only an index has two keys.
      const past = (k, m, after) => seek(list, k, byIndex ? m : undefined, after);
      for (; n > 0; n--) {
        if (!row) i = back ? b - 1 : a;
        else if (back) i = (once ? seek(list, row[0]) : past(row[0], row[1], false)) - 1;
        else i = once ? seek(list, row[0], undefined, true) : past(row[0], row[1], true);
        if (key !== undefined && n === 1) i = back ? Math.min(i, past(key, main, true) - 1) : Math.max(i, past(key, main, false));
        if (i < a || i >= b) { this._at.row = null; this._at.over = true; return null; }
        if (back && once) i = Math.max(a, seek(list, list[i][0]));
        row = list[i];
      }
      this._at.row = byIndex ? row : [row[0], undefined]; this._at.ready = true;
      this.key = copyOut(row[0]); this.primaryKey = copyOut(byIndex ? row[1] : row[0]);
      if (this._full) this.value = this.source._copy(i);
      return this;
    }
    _go(n, key, main) {
      if (!this._at.ready) badData('The cursor is being moved, or is at the end.', 'InvalidStateError');
      const tx = this.source.transaction_();
      if (tx._end) badData('The transaction has finished.', 'TransactionInactiveError');
      this._at.ready = false; this.request.readyState = 'pending';
      tx._todo.push([this.request, () => this._move(n, key, main)]);
    }
    continue(key) {
      if (key !== undefined) { key = keyOf(key); const c = order(key, this.key); if (this.direction[0] === 'p' ? c >= 0 : c <= 0) badData('The key is not further on.'); }
      this._go(1, key);
    }
    continuePrimaryKey(key, main) { this._go(1, keyOf(key), keyOf(main)); }
    advance(n) { if (!(n > 0)) throw new TypeError('Not a count'); this._go(n); }
    _store() { return this.source instanceof IDBIndex ? this.source.objectStore : this.source; }
    update(v) { if (!this._full || !this._at.ready) badData('No value here.', 'InvalidStateError'); const s = this._store(); if (s._s.path !== null && order(keyOf(fromPath(v, s._s.path)), this.primaryKey)) badData('The key may not change.'); return s._put(v, s._s.path === null ? this.primaryKey : undefined, false, this); }
    delete() { if (!this._full || !this._at.ready) badData('No value here.', 'InvalidStateError'); return this._store().delete(this.primaryKey); }
  }
  class IDBCursorWithValue extends IDBCursor { }
  class IDBDatabase extends EventTarget {
    constructor(b) { super(); this.onabort = this.onclose = this.onerror = this.onversionchange = null; Object.defineProperties(this, { _base: { value: b }, _home: { value: atWork ? atWork.g : undefined }, _shut: { value: false, writable: true }, _tx: { value: null, writable: true } }); this.name = b.name; this.version = b.version; }
    get objectStoreNames() { return listNames(this._base.stores.keys()); }
    transaction(names, mode) {
      if (this._shut) badData('The connection is closed.', 'InvalidStateError');
      if (this._tx) badData('The version is changing.', 'InvalidStateError');
      names = typeof names === 'string' ? [names] : [...new Set(listOf(names, String))];
      if (!names.length) badData('No stores.', 'InvalidAccessError');
      for (const n of names) if (!this._base.stores.has(n)) badData("No object store '" + n + "'.", 'NotFoundError');
      if (mode !== undefined && mode !== 'readonly' && mode !== 'readwrite') throw new TypeError('Not a mode: ' + mode);
      return new IDBTransaction(this, names, mode || 'readonly');
    }
    createObjectStore(name, o) {
      const tx = this._tx, b = this._base;
      if (!tx || tx._end) badData('Only while the version changes.', 'InvalidStateError');
      name = String(name); o = o || {};
      if (b.stores.has(name)) badData("There is a store '" + name + "' already.", 'ConstraintError');
      const path = o.keyPath === undefined || o.keyPath === null ? null : Array.isArray(o.keyPath) ? o.keyPath.map(String) : String(o.keyPath);
      b.stores.set(name, newStore(path, !!o.autoIncrement));
      tx._touched.add(name); tx._undo.push(() => b.stores.delete(name));
      tx.objectStoreNames = this.objectStoreNames;
      return tx.objectStore(name);
    }
    deleteObjectStore(name) {
      const tx = this._tx, b = this._base, s = b.stores.get(name = String(name));
      if (!tx || tx._end) badData('Only while the version changes.', 'InvalidStateError');
      if (!s) badData("No object store '" + name + "'.", 'NotFoundError');
      b.stores.delete(name); tx._touched.add(name); tx._undo.push(() => b.stores.set(name, s));
      tx.objectStoreNames = this.objectStoreNames;
    }
    close() { this._shut = true; this._base.open.delete(this); timer(() => nextAsk(this._base), 0, false, []); }
  }
  // Opening and deleting, one at a time for each base.
  function nextAsk(b) {
    const a = b.asks[0];
    if (!a || a.busy) return;
    const change = !!a.gone || (a.version || b.version || 1) > b.version;
    if (change && b.open.size) {
      if (!a.told) {
        a.told = true;
        const o = { oldVersion: b.version, newVersion: a.gone ? null : a.version };
        for (const d of [...b.open]) atHome(d._home, () => d.dispatchEvent(new IDBVersionChangeEvent('versionchange', o)));
        if (b.open.size) a.r._tell(new IDBVersionChangeEvent('blocked', o));
      }
      if (b.open.size || b.going.length) return;
    }
    a.busy = true;
    const done = () => { b.asks.shift(); timer(() => nextAsk(b), 0, false, []); };
    if (a.gone) {
      const old = b.version;
      for (const n of b.stores.keys()) keepAs('st\0' + b.name + '\0' + n, null);
      if (known().delete(b.name)) { keepAs('db\0' + b.name, null); keepAs('list', [...known()]); }
      b.stores.clear(); b.version = 0; b.dirty.clear(); clearTimer(b.timer); b.timer = 0;
      a.r.readyState = 'done'; a.r._result = undefined;
      a.r._tell(new IDBVersionChangeEvent('success', { oldVersion: old, newVersion: null }));
      return done();
    }
    const version = a.version || b.version || 1;
    if (version < b.version) { a.r._bad(new DOMException('The requested version (' + version + ') is less than the existing version (' + b.version + ').', 'VersionError')); return done(); }
    const db = atHome(a.r._home, () => new IDBDatabase(b));
    b.open.add(db);
    const good = () => { a.r.readyState = 'done'; a.r._result = db; a.r._error = null; a.r.transaction = null; a.r._tell(new Event('success')); done(); };
    if (version === b.version) return good();
    const old = b.version;
    b.version = db.version = version;
    const tx = db._tx = new IDBTransaction(db, [...b.stores.keys()], 'versionchange');
    tx._undo.push(() => { b.version = db.version = old; });
    tx._after = ok => { db._tx = null; if (ok && !db._shut) return good(); b.open.delete(db); a.r._bad(new DOMException('The connection was closed.', 'AbortError')); done(); };
    a.r.readyState = 'done'; a.r._result = db; a.r.transaction = tx;
    a.r._tell(new IDBVersionChangeEvent('upgradeneeded', { oldVersion: old, newVersion: version }));
  }
  class IDBFactory {
    open(name, version) {
      if (version !== undefined && !(Math.floor(version) >= 1)) throw new TypeError('Not a version');
      return this._ask(name, { version: version === undefined ? 0 : Math.floor(version) });
    }
    deleteDatabase(name) { return this._ask(name, { gone: true }); }
    _ask(name, a) {
      a.r = new IDBOpenDBRequest();
      timer(() => { const b = baseOf(String(name)); b.asks.push(a); nextAsk(b); }, 0, false, []);
      return a.r;
    }
    databases() { return Promise.resolve([...new Map([...known(), ...[...bases_.values()].filter(b => b.version).map(b => [b.name, b.version])])].map(([name, version]) => ({ name, version }))); }
    cmp(a, b) { return order(keyOf(a), keyOf(b)); }
  }
  const indexedDB = new IDBFactory();

  // ---- Workers ----
  // A worker has a global object of its own in the same engine, and works when
  // the page rests: it is apart, not alongside.

  // An answer at once: the page waits. Null when there is none.
  function waitFor(url, o) {
    if (blobs.has(url)) return { status: 200, url, headers: { 'content-type': blobs.get(url).type }, bytes: blobs.get(url)._held.bytes };
    const b = host(10, toText(Object.assign({ url, method: 'GET' }, o)));
    if (!b) return null;
    let at = 0;
    const line = () => { const end = b.indexOf(10, at), s = plainText(b.subarray(at, end)); at = end + 1; return s; };
    const status = +line(), from = line(), headers = {};
    for (let s; (s = line());) { const i = s.indexOf(': '); headers[s.slice(0, i)] = s.slice(i + 2); }
    return { status, url: from, headers, bytes: b.slice(at) };
  }
  let atWork = null;               // the worker whose code runs
  const homes = new WeakMap();     // its global object -> the worker
  function atHome(home, f) {
    const staff = home && homes.get(home), was = atWork;
    if (home && !staff) return;
    atWork = staff || null;
    try { return f(); } catch (e) { uncaught(e); } finally { atWork = was; }
  }
  class WorkerGlobalScope extends EventTarget { }
  class DedicatedWorkerGlobalScope extends WorkerGlobalScope { }
  class SharedWorkerGlobalScope extends WorkerGlobalScope { }
  // The same objects on both sides: what comes from here is what it says there.
  const SHARED = words('Map Set WeakMap WeakSet Date ArrayBuffer DataView Int8Array Uint8Array Uint8ClampedArray Int16Array Uint16Array Int32Array Uint32Array Float32Array Float64Array BigInt64Array BigUint64Array');
  const TOOLS = words('Event EventTarget MessageEvent ErrorEvent CustomEvent CloseEvent ProgressEvent PromiseRejectionEvent DOMException Blob File FileReader FileList FormData URL URLSearchParams Headers Response AbortController AbortSignal EventSource TextEncoder TextDecoder TextEncoderStream TextDecoderStream ReadableStream WritableStream TransformStream CompressionStream DecompressionStream crypto Crypto SubtleCrypto CryptoKey performance btoa atob MessageChannel MessagePort BroadcastChannel ImageData OffscreenCanvas OffscreenCanvasRenderingContext2D CanvasGradient CanvasPattern TextMetrics createImageBitmap ImageBitmap Path2D DOMMatrix DOMMatrixReadOnly DOMPoint DOMPointReadOnly DOMRect DOMRectReadOnly DOMQuad indexedDB IDBFactory IDBDatabase IDBTransaction IDBObjectStore IDBIndex IDBCursor IDBCursorWithValue IDBRequest IDBOpenDBRequest IDBKeyRange IDBVersionChangeEvent navigator console clearTimeout clearInterval cancelAnimationFrame isSecureContext crossOriginIsolated origin');
  function staff(url, o, owner, shared) {
    const g = realm(), run = g.__script;
    delete g.__script;
    const me = {
      g, alive: true, waiting: [],
      failed(e) {
        const event = new ErrorEvent('error', { message: 'Uncaught ' + String(e && e.name || 'Error') + ': ' + String(e && e.message || e), error: null, filename: url, cancelable: true });
        const was = atWork; atWork = null;
        try { if (owner.dispatchEvent(event) !== false) report(e); } finally { atWork = was; }
      },
      // Something to do there: once its script has run.
      give(f) { if (me.waiting) me.waiting.push(f); else timer(() => { if (me.alive) atHome(g, f); }, 0, false, []); },
      stop() { me.alive = false; me.waiting = []; homes.delete(g); for (const t of timers.filter(t => t.home === g)) clearTimer(t.id); },
    };
    homes.set(g, me);
    const from = /^(blob|data):/.test(url) ? baseURL || pageURL : url;
    const put = (name, value) => Object.defineProperty(g, name, { value, writable: true, configurable: true, enumerable: false });
    for (const n of SHARED) put(n, globalThis[n]);
    for (const n of TOOLS) if (n in window) put(n, window[n]);
    const later = (fn, ms, every, args) => { const id = timer(() => { if (me.alive) atHome(g, () => typeof fn === 'function' ? fn(...args) : g.eval(String(fn))); }, ms, every, []); timers[timers.length - 1].home = g; return id; };
    const near = x => x instanceof Request ? x : resolve(String(x), from);
    const load = (u, name) => {
      const known = sources.get(u);
      let text = known;
      if (known === undefined) {
        const r = /^data:/.test(u) ? dataOf(u) : waitFor(u, { any: true });
        if (!r || r.status >= 400) throw new DOMException("Failed to load '" + name + "'", 'NetworkError');
        text = plainText(r.bytes);
      }
      run(dynamic(text, u), u);
    };
    const at = parseURL(url) || {};
    const all = {
      self: g, name: String(o.name || ''),
      location: Object.assign(Object.create({ toString() { return url; } }), { href: url, origin: window.origin, protocol: at.protocol, host: at.host, hostname: at.hostname, port: at.port, pathname: at.pathname, search: at.search, hash: at.hash }),
      onerror: null, onunhandledrejection: null, close() { me.stop(); },
      setTimeout: (f, ms, ...a) => later(f, ms, false, a), setInterval: (f, ms, ...a) => later(f, ms, true, a), requestAnimationFrame: f => later(() => f(now()), 16, false, []),
      queueMicrotask: f => { Promise.resolve().then(() => atHome(g, f)); }, reportError: e => me.failed(e),
      structuredClone: (v, w) => structuredClone(v, null, g, w && w.transfer),
      fetch: (i, init) => fetch(near(i), init), Request: class extends Request { constructor(i, init) { super(near(i), init); } },
      XMLHttpRequest: class extends XMLHttpRequest { open(m, u, ...r) { super.open(m, near(u), ...r); } },
      WebSocket: class extends WebSocket { constructor(u, p) { super(near(u).replace(/^http/, 'ws'), p); } }, Worker: class extends Worker { constructor(u, w) { super(near(u), w); } },
      importScripts(...urls) { if (o.type === 'module') throw new TypeError('Module scripts do not import scripts'); for (const u of urls) load(near(u), u); },
      WorkerGlobalScope, __import: window.__import, __moduleURL: window.__moduleURL, __moduleSource: window.__moduleSource, __moduleMeta: window.__moduleMeta,
    };
    const home = c => class extends c { constructor(...a) { super(...a); this._home = g; } };
    all.BroadcastChannel = home(BroadcastChannel);
    if (shared) Object.assign(all, { onconnect: null, SharedWorkerGlobalScope });
    else Object.assign(all, { onmessage: null, onmessageerror: null, DedicatedWorkerGlobalScope,
      postMessage(data, passed) {
        const moved = Array.isArray(passed) ? passed : passed && passed.transfer || [];
        data = structuredClone(data, null, null, moved);
        timer(() => { if (me.alive || !me.dropped) atHome(owner._home, () => owner.dispatchEvent(new MessageEvent('message', { data, ports: moved.filter(p => p instanceof MessagePort) }))); }, 0, false, []);
      } });
    for (const n in all) put(n, all[n]);
    Object.setPrototypeOf(g, (shared ? SharedWorkerGlobalScope : DedicatedWorkerGlobalScope).prototype);
    const begin = () => { const list = me.waiting; me.waiting = null; for (const f of list) me.give(f); };
    const fail = e => { if (me.alive) { owner.dispatchEvent(new Event('error', { cancelable: true })); report(e); } me.stop(); };
    // Ahead of time, so that the page does not wait for them.
    const ahead = text => Promise.all([...text.matchAll(/importScripts\s*\(([^)]{1,2000})\)/g)].flatMap(m => [...m[1].matchAll(/(["'`])([^"'`$]+)\1/g)]).map(m => near(m[2])).filter(u => !blobs.has(u)).map(u => fetchSource(u).catch(() => { asked.delete(u); })));
    if (o.type === 'module') graph(url, new Set()).then(() => me.alive && atHome(g, () => g.eval('u => import(u)')(url))).then(begin, fail);
    else fetch(url).then(async r => {
      if (!r.ok) throw new TypeError('Failed to load the worker ' + url + ' (' + r.status + ')');
      const text = await r.text();
      await ahead(text);
      if (!me.alive) return;
      atHome(g, () => run(dynamic(text, from), url));
      begin();
    }).catch(fail);
    return me;
  }
  const workerURL = url => {
    const u = resolve(String(url));
    if (!/^(blob|data):/.test(u) && parseURL(u).origin !== parseURL(pageURL).origin) throw new DOMException("Script at '" + u + "' cannot be accessed from origin '" + window.origin + "'", 'SecurityError');
    return u;
  };
  let workers = 0;
  class Worker extends EventTarget {
    constructor(url, o) {
      super();
      if (++workers > 64) throw new DOMException('Too many workers', 'QuotaExceededError');
      this._home = atWork ? atWork.g : undefined;
      Object.defineProperty(this, '_staff', { value: staff(workerURL(url), o || {}, this, false) });
    }
    postMessage(data, passed) {
      const me = this._staff, moved = Array.isArray(passed) ? passed : passed && passed.transfer || [];
      data = structuredClone(data, null, me.g, moved);
      me.give(() => me.g.dispatchEvent(new MessageEvent('message', { data, ports: moved.filter(p => p instanceof MessagePort) })));
    }
    terminate() { if (this._staff.alive) workers--; this._staff.dropped = true; this._staff.stop(); }
  }
  const sharedWorkers = new Map();
  class SharedWorker extends EventTarget {
    constructor(url, o) {
      super();
      const u = workerURL(url), name = typeof o === 'string' ? o : o && o.name || '';
      let me = sharedWorkers.get(u + ' ' + name);
      if (!me) sharedWorkers.set(u + ' ' + name, me = staff(u, typeof o === 'object' && o || { name }, this, true));
      const c = new MessageChannel();
      this.port = c.port1; c.port2._home = me.g;
      me.give(() => me.g.dispatchEvent(new MessageEvent('connect', { data: '', ports: [c.port2], source: c.port2 })));
    }
  }
  // Random bytes from the system, taken ahead; what is not there yet is of
  // the engine, on a system too old to give any.
  let chance = new Uint8Array(0), chances = 0;
  class Crypto { }
  const crypto = Object.assign(new Crypto(), {
    subtle: new SubtleCrypto(),
    getRandomValues(a) {
      const b = new Uint8Array(a.buffer, a.byteOffset, a.byteLength);
      if (b.length > 65536) throw new DOMException('Too many at once', 'QuotaExceededError');
      for (let i = 0; i < b.length; i++) {
        if (chances >= chance.length) { chance = host(1, '4096') || chance; chances = 0; }
        b[i] = chances < chance.length ? chance[chances] : Math.random() * 256;
        if (chances < chance.length) chance[chances++] = 0;
      }
      return a;
    },
    randomUUID() { const h = [...this.getRandomValues(new Uint8Array(16))]; h[6] = h[6] & 15 | 64; h[8] = h[8] & 63 | 128; const s = h.map(b => b.toString(16).padStart(2, '0')).join(''); return s.replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, '$1-$2-$3-$4-$5'); },
  });
  const marks = [];
  const performance = {
    now, timeOrigin: started, timing: { navigationStart: started, loadEventEnd: started, domContentLoadedEventEnd: started, responseStart: started }, navigation: { type: 0 }, memory: undefined,
    mark(name) { const m = { name, entryType: 'mark', startTime: now(), duration: 0, detail: null }; marks.push(m); return m; },
    measure(name) { return { name, entryType: 'measure', startTime: 0, duration: 0, detail: null }; },
    getEntries: () => marks, getEntriesByName: n => marks.filter(m => m.name === n), getEntriesByType: t => t === 'mark' ? marks : t === 'navigation' ? [{ type: 'navigate', name: pageURL, entryType: 'navigation', startTime: 0, duration: 0, responseStart: 0, activationStart: 0 }] : [],
    clearMarks() { marks.length = 0; }, clearMeasures() { }, setResourceTimingBufferSize() { }, addEventListener() { }, removeEventListener() { }, toJSON: () => ({}),
  };
  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  function btoa(s) {
    s = String(s);
    const out = [];
    for (let i = 0; i < s.length; i += 3) {
      const a = s.charCodeAt(i), b = s.charCodeAt(i + 1) || 0, c = s.charCodeAt(i + 2) || 0;
      if (a > 255 || b > 255 || c > 255) throw new DOMException('The string contains characters outside of the Latin1 range', 'InvalidCharacterError');
      const n = a << 16 | b << 8 | c;
      out.push(B64[n >> 18], B64[n >> 12 & 63], i + 1 < s.length ? B64[n >> 6 & 63] : '=', i + 2 < s.length ? B64[n & 63] : '=');
    }
    return out.join('');
  }
  function atob(s) {
    const out = [];
    let buf = 0, bits = 0;
    for (const c of String(s).replace(/[\s=]/g, '')) {
      const v = B64.indexOf(c);
      if (v < 0) throw new DOMException('The string to be decoded is not correctly encoded', 'InvalidCharacterError');
      buf = (buf << 6 | v) & 0xffffff; bits += 6;
      if (bits >= 8) { bits -= 8; out.push(String.fromCharCode(buf >> bits & 255)); }
    }
    return out.join('');
  }
  const pixels = s => { const m = /^(-?[\d.]+)([a-z%]*)$/i.exec(s.trim()), k = m && { '': 1, px: 1, em: 16, rem: 16, ex: 8, ch: 8, pt: 4 / 3, pc: 16, in: 96, cm: 96 / 2.54, mm: 96 / 25.4, q: 96 / 101.6, vw: view.width / 100, svw: view.width / 100, dvw: view.width / 100, lvw: view.width / 100, '%': view.width / 100, vh: view.height / 100, svh: view.height / 100, dvh: view.height / 100, lvh: view.height / 100, vmin: Math.min(view.width, view.height) / 100, vmax: Math.max(view.width, view.height) / 100 }[m[2].toLowerCase()]; return m && k ? m[1] * k : NaN; };
  function mediaMatches(q) {
    return String(q).split(',').some(one => {
      one = one.trim().toLowerCase();
      const not = /^not\s/.test(one);
      const ok = one.replace(/^(not|only)\s+/, '').split(/\sand\s/).every(p => {
        p = p.trim().replace(/^\(|\)$/g, '');
        if (p === '' || p === 'all' || p === 'screen') return true;
        const range = /^(width|height)\s*(<=|>=|<|>|=)\s*(.+)$/.exec(p);
        if (range) { const a = view[range[1]], b = pixels(range[3]); return { '<=': a <= b, '>=': a >= b, '<': a < b, '>': a > b, '=': a === b }[range[2]]; }
        const twice = /^([^<>=]+)(<=?)\s*(width|height)\s*(<=?)(.+)$/.exec(p);
        if (twice) { const a = pixels(twice[1]), b = view[twice[3]], c = pixels(twice[5]); return (twice[2] === '<' ? a < b : a <= b) && (twice[4] === '<' ? b < c : b <= c); }
        const [k, v] = p.split(':').map(x => x.trim());
        const dense = v && /^([\d.]+)(dppx|x|dpi|dpcm)$/.exec(v), sharp = dense ? dense[1] / { dppx: 1, x: 1, dpi: 96, dpcm: 96 / 2.54 }[dense[2]] : +v;
        const ratio = v && /^([\d.]+)(?:\s*\/\s*([\d.]+))?$/.exec(v), shape = ratio ? ratio[1] / (ratio[2] || 1) : 0, now = view.width / view.height;
        switch (k) {
          case 'min-resolution': case '-webkit-min-device-pixel-ratio': return 1 >= sharp;
          case 'max-resolution': case '-webkit-max-device-pixel-ratio': return 1 <= sharp;
          case 'resolution': case '-webkit-device-pixel-ratio': return sharp === 1;
          case 'min-aspect-ratio': return now >= shape;
          case 'max-aspect-ratio': return now <= shape;
          case 'width': case 'height': return v === undefined || view[k] === pixels(v);
          case 'color': return true;
          case 'prefers-contrast': case 'forced-colors': case 'prefers-reduced-transparency': case 'inverted-colors': return v === 'no-preference' || v === 'none';
          case 'display-mode': return v === 'browser';
          case 'scripting': return v === 'enabled';
          case 'update': return v === 'fast';
          case 'color-gamut': return v === 'srgb';
          case 'min-width': return view.width >= pixels(v);
          case 'max-width': return view.width <= pixels(v);
          case 'min-height': return view.height >= pixels(v);
          case 'max-height': return view.height <= pixels(v);
          case 'orientation': return (v === 'landscape') === view.width >= view.height;
          case 'prefers-reduced-motion': return v === 'no-preference';
          case 'prefers-color-scheme': return v === (view.dark ? 'dark' : 'light');
          case 'hover': case 'any-hover': return v !== 'none';
          case 'pointer': case 'any-pointer': return v !== 'coarse' && v !== 'none';
          default: return false;
        }
      });
      return ok !== not;
    });
  }
  // Those that someone listens to.
  const queries = new Set();
  const MediaQueryListEvent = kind('MediaQueryListEvent', Event, { media: '', matches: false });
  class MediaQueryList extends EventTarget {
    constructor(q) { super(); this.media = q; this._was = mediaMatches(q); this._chg = null; }
    get matches() { return mediaMatches(this.media); }
    get onchange() { return this._chg; }
    set onchange(f) { this._chg = typeof f === 'function' ? f : null; queries.add(this); }
    addEventListener(...a) { super.addEventListener(...a); queries.add(this); }
    addListener(f) { this.addEventListener('change', f); }
    removeListener(f) { this.removeEventListener('change', f); }
    _look() {
      const is = this.matches;
      if (is === this._was) return;
      this._was = is;
      const e = new MediaQueryListEvent('change', { media: this.media, matches: is });
      this.dispatchEvent(e);
      if (this._chg) try { this._chg.call(this, e); } catch (x) { uncaught(x); }
    }
  }
  const matchMedia = q => new MediaQueryList(String(q));
  const INLINE = new Set(words('a abbr b bdi bdo br cite code data dfn em i kbd label mark q s samp small span strong sub sup time u var'));
  const USUAL = { position: 'static', opacity: '1', overflow: 'visible', 'overflow-x': 'visible', 'overflow-y': 'visible', visibility: 'visible', float: 'none', transform: 'none', 'font-size': '16px', 'line-height': 'normal', 'z-index': 'auto', 'transition-duration': '0s', 'transition-delay': '0s', 'transition-property': 'all', 'animation-duration': '0s', 'animation-delay': '0s', 'animation-name': 'none', 'box-sizing': 'border-box', direction: 'ltr', color: 'rgb(0, 0, 0)', 'background-color': 'rgba(0, 0, 0, 0)', 'pointer-events': 'auto', cursor: 'auto', 'text-align': 'start' };
  // Point works the styles out by itself: here is what the element says of
  // its own, its size, and the usual values for the rest.
  function getComputedStyle(el, pseudo) {
    if (!(el instanceof Element)) throw new TypeError('not an element');
    const own = el.style, part = /before/.test(pseudo || '') ? 1 : /after/.test(pseudo || '') ? 2 : 0;
    const value = k => {
      if (!el.isConnected) return '';
      const got = ask(6, el._id + ' ' + part + ' ' + k);
      if (got !== null) return got;
      if (part) return USUAL[k] || '';
      const v = own && own.getPropertyValue(k);
      if (v && !/^(width|height)$/.test(k)) return v;
      if (k === 'display') return el.hidden || /^(script|style|head|template)$/.test(el.localName) ? 'none' : INLINE.has(el.localName) ? 'inline' : 'block';
      if (k === 'width' || k === 'height') return el._box()[k === 'width' ? 2 : 3] + 'px';
      if (/^(margin|padding)(-|$)|^border.*width$|^(top|left|right|bottom)$/.test(k)) return '0px';
      if (k.startsWith('--')) { for (let n = el; n instanceof Element; n = n.parentNode) { const x = n.style.getPropertyValue(k); if (x) return x; } return ''; }
      return USUAL[k] || '';
    };
    return new Proxy(Object.setPrototypeOf({ getPropertyValue: k => value(k), getPropertyPriority: () => '', item: () => '', length: 0 }, CSSStyleDeclaration.prototype), { get: (t, k) => k in t || typeof k === 'symbol' ? t[k] : value(dashed(k)) });
  }
  const CSS = { supports: (a, b) => !/subgrid|container|anchor|masonry/.test(a + (b || '')), escape: s => String(s).replace(/[^\w\u0080-\uffff-]/g, c => '\\' + c).replace(/^\d/, c => '\\3' + c + ' ') };

  // Numbers, dates and words as people write them; the engine has no Intl.
  const WORDS = {
    en: { group: ',', point: '.', months: words('January February March April May June July August September October November December'), days: words('Sunday Monday Tuesday Wednesday Thursday Friday Saturday'), and: 'and', or: 'or' },
    it: { group: '.', point: ',', months: words('gennaio febbraio marzo aprile maggio giugno luglio agosto settembre ottobre novembre dicembre'), days: words('domenica lunedì martedì mercoledì giovedì venerdì sabato'), and: 'e', or: 'o' },
    de: { group: '.', point: ',', months: words('Januar Februar März April Mai Juni Juli August September Oktober November Dezember'), days: words('Sonntag Montag Dienstag Mittwoch Donnerstag Freitag Samstag'), and: 'und', or: 'oder' },
    pt: { group: '.', point: ',', months: words('janeiro fevereiro março abril maio junho julho agosto setembro outubro novembro dezembro'), days: words('domingo segunda-feira terça-feira quarta-feira quinta-feira sexta-feira sábado'), and: 'e', or: 'ou' },
  };
  let language = 'en-US';
  class Format {
    constructor(l, o) { l = Array.isArray(l) ? l[0] : l; this.locale = l ? String(l) : language; this.o = o || {}; this.w = WORDS[this.locale.slice(0, 2)] || WORDS.en; if (has(this, 'format')) return; if (this._format) this.format = v => this._format(v); }
    resolvedOptions() { return Object.assign({ locale: this.locale, timeZone: 'UTC', numberingSystem: 'latn', calendar: 'gregory' }, this.o); }
    static supportedLocalesOf(l) { return [].concat(l || []); }
    static [Symbol.hasInstance](v) { return typeof v === 'object' && v !== null && this.prototype.isPrototypeOf(v); }
  }
  const MONEY = { EUR: '€', USD: '$', GBP: '£', JPY: '¥', CNY: 'CN¥', INR: '₹', BRL: 'R$', KRW: '₩' };
  class NumberFormat extends Format {
    _format(v) {
      const o = this.o, w = this.w;
      if (typeof v === 'bigint') v = Number(v);
      v = +v;
      if (!isFinite(v)) return isNaN(v) ? 'NaN' : v < 0 ? '-∞' : '∞';
      let tail = '';
      if (o.style === 'percent') { v *= 100; tail = this.locale.startsWith('en') ? '%' : '%'; }
      if (o.notation === 'compact') { const a = Math.abs(v), i = a >= 1e9 ? 3 : a >= 1e6 ? 2 : a >= 1e3 ? 1 : 0; v /= 10 ** (3 * i); tail = ['', 'K', 'M', 'B'][i]; }
      const cur = o.style === 'currency';
      let most = o.maximumFractionDigits, least = o.minimumFractionDigits;
      if (least === undefined) least = cur && o.currency !== 'JPY' && (most === undefined || most >= 2) ? 2 : 0;
      if (most === undefined) most = Math.max(least, cur ? least : o.style === 'percent' ? 0 : o.notation === 'compact' ? (Math.abs(v) < 100 ? 1 : 0) : 3);
      if (o.maximumSignificantDigits) { v = +v.toPrecision(Math.min(21, o.maximumSignificantDigits)); most = 20 > most ? Math.max(most, (String(v).split('.')[1] || '').length) : most; }
      let [i, f = ''] = Math.abs(v).toFixed(Math.min(20, most)).split('.');
      while (f.length > least && f.endsWith('0')) f = f.slice(0, -1);
      i = i.padStart(o.minimumIntegerDigits || 1, '0');
      if (o.useGrouping !== false && (i.length > 4 || w === WORDS.en)) i = i.replace(/\B(?=(\d{3})+$)/g, w.group);
      let s = i + (f ? w.point + f : '') + tail;
      if (cur) { const c = o.currencyDisplay === 'code' ? o.currency : MONEY[o.currency] || o.currency; s = w === WORDS.en ? c + s : s + '\u00a0' + c; }
      if (o.style === 'unit') s += ' ' + (o.unit || '');
      const minus = v < 0 && /[1-9]/.test(s);
      return (minus ? '-' : o.signDisplay === 'always' ? '+' : '') + s;
    }
    formatToParts(v) { return [{ type: 'literal', value: this._format(v) }]; }
  }
  class DateTimeFormat extends Format {
    formatToParts(v) {
      const d = v === undefined ? new Date() : new Date(v), o = Object.assign({}, this.o), w = this.w, en = w === WORDS.en;
      if (isNaN(d)) throw new RangeError('Invalid time value');
      const utc = o.timeZone === 'UTC' ? 'getUTC' : 'get';
      const g = k => d[utc + k]();
      if (o.dateStyle) Object.assign(o, { full: { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' }, long: { day: 'numeric', month: 'long', year: 'numeric' }, medium: { day: 'numeric', month: 'short', year: 'numeric' }, short: { day: 'numeric', month: 'numeric', year: '2-digit' } }[o.dateStyle]);
      if (o.timeStyle) Object.assign(o, { hour: '2-digit', minute: '2-digit' }, o.timeStyle === 'short' ? {} : { second: '2-digit' });
      if (!['weekday', 'year', 'month', 'day', 'hour', 'minute', 'second'].some(k => o[k])) Object.assign(o, { day: 'numeric', month: 'numeric', year: 'numeric' });
      const p = (n, how) => how === '2-digit' ? String(n).padStart(2, '0').slice(-2) : String(n);
      const out = [];
      const lit = s => { if (out.length) out.push({ type: 'literal', value: s }); };
      const named = o.month === 'long' || o.month === 'short' || o.month === 'narrow';
      const month = named ? w.months[g('Month')].slice(0, o.month === 'long' ? 99 : 3) : p(g('Month') + 1, o.month);
      if (o.weekday) out.push({ type: 'weekday', value: w.days[g('Day')].slice(0, o.weekday === 'long' ? 99 : 3) });
      if (o.weekday && (o.day || o.month)) lit(en ? ', ' : ' ');
      const day = o.day && { type: 'day', value: p(g('Date'), o.day) }, mon = o.month && { type: 'month', value: month };
      const first = (en ? [mon, day] : [day, mon]).filter(Boolean);
      first.forEach((x, i) => { if (i) lit(named ? ' ' : '/'); out.push(x); });
      if (o.year) { if (first.length) lit(named ? (en && o.day ? ', ' : ' ') : '/'); out.push({ type: 'year', value: p(g('FullYear'), o.year) }); }
      if (o.hour || o.minute || o.second) {
        if (out.length) lit(', ');
        const half = o.hour12 !== undefined ? o.hour12 : o.hourCycle ? /^h1[12]/.test(o.hourCycle) : en;
        const h = g('Hours');
        const time = [];
        if (o.hour) time.push({ type: 'hour', value: p(half ? h % 12 || 12 : h, half ? o.hour : '2-digit') });
        if (o.minute) time.push({ type: 'minute', value: p(g('Minutes'), '2-digit') });
        if (o.second) time.push({ type: 'second', value: p(g('Seconds'), '2-digit') });
        time.forEach((x, i) => { if (i) lit(':'); out.push(x); });
        if (o.hour && half) { lit(' '); out.push({ type: 'dayPeriod', value: h < 12 ? 'AM' : 'PM' }); }
      }
      return out;
    }
    _format(v) { return this.formatToParts(v).map(p => p.value).join(''); }
    formatRange(a, b) { return this._format(a) + ' – ' + this._format(b); }
  }
  class PluralRules extends Format { select(n) { return this.o.type === 'ordinal' && this.w === WORDS.en ? (n % 10 === 1 && n % 100 !== 11 ? 'one' : n % 10 === 2 && n % 100 !== 12 ? 'two' : n % 10 === 3 && n % 100 !== 13 ? 'few' : 'other') : n === 1 ? 'one' : 'other'; } }
  class Collator extends Format {
    constructor(l, o) {
      super(l, o);
      const fold = s => { s = String(s).normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase(); return s; };
      this.compare = (a, b) => {
        let x = fold(a), y = fold(b);
        if (this.o.numeric) { const pad = s => s.replace(/\d+/g, n => n.padStart(12, '0')); x = pad(x); y = pad(y); }
        if (x !== y) return x < y ? -1 : 1;
        if (this.o.sensitivity === 'base' || a === b) return 0;
        // Then the accents, then small letters before capitals.
        x = String(a).toLowerCase(); y = String(b).toLowerCase();
        return x !== y ? (x < y ? -1 : 1) : a > b ? -1 : 1;
      };
    }
  }
  const PAST = { en: [n => 'in ' + n, n => n + ' ago'], it: [n => 'tra ' + n, n => n + ' fa'], de: [n => 'in ' + n, n => 'vor ' + n], pt: [n => 'em ' + n, n => 'há ' + n] };
  const UNITS = { it: { second: 'secondo secondi', minute: 'minuto minuti', hour: 'ora ore', day: 'giorno giorni', week: 'settimana settimane', month: 'mese mesi', quarter: 'trimestre trimestri', year: 'anno anni' }, de: { second: 'Sekunde Sekunden', minute: 'Minute Minuten', hour: 'Stunde Stunden', day: 'Tag Tagen', week: 'Woche Wochen', month: 'Monat Monaten', quarter: 'Quartal Quartalen', year: 'Jahr Jahren' }, pt: { second: 'segundo segundos', minute: 'minuto minutos', hour: 'hora horas', day: 'dia dias', week: 'semana semanas', month: 'mês meses', quarter: 'trimestre trimestres', year: 'ano anos' } };
  const NEAR = { en: { '-1': 'yesterday', 0: 'today', 1: 'tomorrow' }, it: { '-1': 'ieri', 0: 'oggi', 1: 'domani' }, de: { '-1': 'gestern', 0: 'heute', 1: 'morgen' }, pt: { '-1': 'ontem', 0: 'hoje', 1: 'amanhã' } };
  class RelativeTimeFormat extends Format {
    constructor(l, o) { super(l, o); this.format = (n, unit) => {
      unit = String(unit).replace(/s$/, '');
      const key = PAST[this.locale.slice(0, 2)] ? this.locale.slice(0, 2) : 'en', a = Math.abs(n);
      if (this.o.numeric === 'auto' && unit === 'day' && has(NEAR[key], n)) return NEAR[key][n];
      const u = UNITS[key] ? UNITS[key][unit].split(' ')[a === 1 ? 0 : 1] : unit + (a === 1 ? '' : 's');
      return PAST[key][n < 0 || Object.is(n, -0) ? 1 : 0](new NumberFormat(l).format(a) + ' ' + u);
    }; }
  }
  class ListFormat extends Format { _format(l) { l = [...l]; const w = this.o.type === 'disjunction' ? this.w.or : this.w.and; return l.length < 2 ? l.join('') : l.slice(0, -1).join(', ') + ' ' + w + ' ' + l[l.length - 1]; } }
  class DisplayNames extends Format { of(c) { return c; } }
  class Segmenter extends Format { segment(s) { const all = this.o.granularity === 'word' ? s.split(/(\s+|[.,;:!?])/).filter(Boolean) : [...s]; let index = 0; return all.map(segment => { const o = { segment, index, input: s, isWordLike: /\w/.test(segment) }; index += segment.length; return o; }); } }
  class Locale { constructor(l) { this.baseName = String(l); [this.language, this.region] = this.baseName.split('-'); } maximize() { return this; } minimize() { return this; } toString() { return this.baseName; } }
  if (typeof Intl === 'undefined' || !global.Intl.DateTimeFormat) {
    // They are also called without `new`.
    const both = c => new Proxy(c, { apply: (t, _, a) => new t(...a) });
    global.Intl = { NumberFormat: both(NumberFormat), DateTimeFormat: both(DateTimeFormat), PluralRules, Collator: both(Collator), RelativeTimeFormat, ListFormat, DisplayNames, Segmenter, Locale, getCanonicalLocales: l => [].concat(l || []), supportedValuesOf: () => [] };
    const over = (o, k, f) => Object.defineProperty(o, k, { value: f, writable: true, configurable: true });
    const day = { day: 'numeric', month: 'numeric', year: 'numeric' }, hour = { hour: 'numeric', minute: '2-digit', second: '2-digit' };
    const any = (o, keys) => !!o && keys.some(k => o[k]);
    const DAY = words('weekday year month day dateStyle'), HOUR = words('hour minute second timeStyle');
    over(Date.prototype, 'toLocaleDateString', function (l, o) { return new DateTimeFormat(l, any(o, DAY) ? o : Object.assign({}, day, o)).format(this); });
    over(Date.prototype, 'toLocaleTimeString', function (l, o) { return new DateTimeFormat(l, any(o, HOUR) ? o : Object.assign({}, hour, o)).format(this); });
    over(Date.prototype, 'toLocaleString', function (l, o) { return new DateTimeFormat(l, any(o, [...DAY, ...HOUR]) ? o : Object.assign({}, day, hour, o)).format(this); });
    over(Number.prototype, 'toLocaleString', function (l, o) { return new NumberFormat(l, o).format(+this); });
    const compare = new Collator().compare;
    over(String.prototype, 'localeCompare', function (s, l, o) { return o ? new Collator(l, o).compare(String(this), s) : compare(String(this), s); });
  }

  // ---- The window ----

  class Window extends EventTarget { }
  const document = new Document();
  const window = global;
  // Libraries look for these names to learn which events there are.
  for (const to of [Element.prototype, Document.prototype, Window.prototype])
    for (const n of words('click dblclick mousedown mouseup mousemove mouseover mouseout mouseenter mouseleave pointerdown pointerup pointermove pointerover pointerout pointerenter pointerleave pointercancel touchstart touchmove touchend touchcancel keydown keyup keypress focus blur input change submit reset invalid select scroll wheel contextmenu drag dragstart dragend dragover dragenter dragleave drop load error abort resize toggle close cancel transitionend animationstart animationend animationiteration play pause ended timeupdate canplay loadeddata loadedmetadata volumechange copy cut paste'))
      if (!('on' + n in to)) to['on' + n] = null;
  for (const n of words('hashchange popstate beforeunload unload pageshow pagehide message messageerror online offline storage unhandledrejection rejectionhandled')) Window.prototype['on' + n] = null;
  try { Object.setPrototypeOf(global, Window.prototype); } catch (_) { }
  // Called without the window before them, too.
  for (const n of ['addEventListener', 'removeEventListener', 'dispatchEvent']) window[n] = EventTarget.prototype[n].bind(window);
  Object.defineProperty(window, 'location', { get: () => loc, set: leave, configurable: true });
  for (const [n, get] of Object.entries({ localStorage: () => local.proxy, sessionStorage: () => session.proxy, innerWidth: () => view.width, innerHeight: () => view.height, outerWidth: () => view.width, outerHeight: () => view.height, scrollX: () => view.left || 0, scrollY: () => view.scroll || 0, pageYOffset: () => view.scroll || 0, pageXOffset: () => view.left || 0, scrollY: () => view.scroll || 0, pageYOffset: () => view.scroll || 0, screen: () => ({ width: view.width, height: view.height, availWidth: view.width, availHeight: view.height, colorDepth: 24, pixelDepth: 24, orientation: { type: 'landscape-primary', angle: 0, addEventListener() { } } }) }))
    Object.defineProperty(window, n, { get, set() { }, configurable: true, enumerable: true });
  class Navigator { }
  const phone = /Android/.test(AGENT_NAME);
  const navigator = Object.assign(new Navigator(), {
    userAgent: AGENT_NAME, appVersion: AGENT_NAME.slice(8), appName: 'Netscape', appCodeName: 'Mozilla', product: 'Gecko', productSub: '20030107', vendor: '', vendorSub: '', language, languages: [language], onLine: true, cookieEnabled: true, doNotTrack: null, webdriver: false, hardwareConcurrency: 2, deviceMemory: 4, maxTouchPoints: phone ? 5 : 0, pdfViewerEnabled: false, plugins: list([]), mimeTypes: list([]),
    platform: /Windows/.test(AGENT_NAME) ? 'Win32' : /Mac/.test(AGENT_NAME) ? 'MacIntel' : phone ? 'Linux armv8l' : 'Linux x86_64',
    sendBeacon: (url, body) => { if (parseURL(resolve(url)).origin === parseURL(pageURL).origin) fetch(url, { method: 'POST', body }).catch(() => { }); return true; }, vibrate: () => false, javaEnabled: () => false,
    clipboard: { writeText: t => { toCopy = String(t); return Promise.resolve(); }, readText: () => Promise.reject(new DOMException('Not allowed', 'NotAllowedError')), write: async items => { for (const i of items) if (i.types.includes('text/plain')) toCopy = await (await i.getType('text/plain')).text(); } },
    permissions: { query: () => Promise.resolve(Object.assign(new EventTarget(), { state: 'denied' })) },
    geolocation: { getCurrentPosition(_, no) { if (no) timer(() => no({ code: 1, message: 'Not allowed' }), 1, false, []); }, watchPosition: () => 0, clearWatch() { } },
    mediaDevices: { enumerateDevices: () => Promise.resolve([]), getUserMedia: () => Promise.reject(new DOMException('Not allowed', 'NotAllowedError')), addEventListener() { } },
    storage: { estimate: () => Promise.resolve({ quota: 3000000, usage: 0 }), persist: () => Promise.resolve(false), persisted: () => Promise.resolve(false) },
    locks: { request: (n, o, f) => Promise.resolve((f || o)({ name: n })) },
  });
  function Image(w, h) { const e = make('img'); if (w !== undefined) e.width = w; if (h !== undefined) e.height = h; return e; }
  Image.prototype = HTMLImageElement.prototype;
  function Audio(src) { const e = make('audio'); if (src) e.src = src; return e; }
  function Option(t, v, d, s) { const e = make('option'); if (t !== undefined) e.textContent = t; if (v !== undefined) e.value = v; if (d) e.setAttribute('selected', ''); if (s) e._selected = true; return e; }
  class Attr { }
  // Of XPath, the one question libraries ask: whose attributes' names begin so.
  class XPathEvaluator {
    createExpression(text) {
      const starts = [...String(text).matchAll(/starts-with\(name\(\), *["']([^"']+)["']\)/g)].map(m => m[1]);
      return { evaluate(root) { const found = starts.length ? gather(root, e => e !== root && keysOf(e.attrs).some(k => starts.some(b => k.startsWith(b)))) : []; let i = 0; return { iterateNext: () => found[i++] || null, snapshotLength: found.length, snapshotItem: n => found[n] || null, singleNodeValue: found[0] || null }; } };
    }
    evaluate(text, root) { return this.createExpression(text).evaluate(root); }
  }
  class NodeList { static [Symbol.hasInstance](v) { return Array.isArray(v) && typeof v.item === 'function'; } }
  NodeList.prototype.forEach = Array.prototype.forEach;
  class HTMLCollection { static [Symbol.hasInstance](v) { return Array.isArray(v) && typeof v.namedItem === 'function'; } }
  const cookieStore = new EventTarget();
  {
    const all = () => document.cookie.split(/; */).filter(Boolean).map(c => { const i = c.indexOf('='); return { name: i < 0 ? '' : c.slice(0, i), value: c.slice(i + 1) }; });
    const named = (o, v) => typeof o === 'object' && o ? o : { name: o, value: v };
    Object.assign(cookieStore, {
      onchange: null,
      getAll: async o => { const n = named(o).name; return n === undefined ? all() : all().filter(c => c.name === String(n)); },
      get: async o => all().find(c => c.name === String(named(o).name)) || null,
      set: async (o, v) => { const c = named(o, v); document.cookie = `${c.name}=${c.value}; path=${c.path || '/'}; SameSite=${c.sameSite || 'Strict'}` + (c.domain ? `; domain=${c.domain}` : '') + (c.expires != null ? `; expires=${new Date(c.expires).toUTCString()}` : ''); },
      delete: async o => { const c = named(o); document.cookie = `${c.name}=; path=${c.path || '/'}; max-age=0` + (c.domain ? `; domain=${c.domain}` : ''); },
    });
  }
  Object.assign(window, kinds, interfaces, {
    cookieStore,
    window, self: window, top: window, parent: window, frames: window, globalThis: window, closed: false, opener: null, name: '', length: 0, origin: '', isSecureContext: true, crossOriginIsolated: false, frameElement: null, event: undefined, devicePixelRatio: 1, screenX: 0, screenY: 0, screenLeft: 0, screenTop: 0,
    document, EventTarget, Animation, KeyframeEffect, AnimationEffect: KeyframeEffect, DocumentTimeline: class DocumentTimeline { }, Window, Node, Element, HTMLElement, SVGElement, SVGSVGElement: SVGElement, SVGGraphicsElement: SVGElement, SVGPathElement: SVGElement, MathMLElement: SVGElement, CharacterData, Text, Comment, CDATASection: Text, DocumentFragment: Fragment, ShadowRoot, Document, HTMLDocument: Document, XMLDocument: Document, DocumentType: class DocumentType { }, Attr, XPathEvaluator, XPathResult: { ORDERED_NODE_ITERATOR_TYPE: 5, ORDERED_NODE_SNAPSHOT_TYPE: 7, FIRST_ORDERED_NODE_TYPE: 9 }, NodeList, HTMLCollection, NamedNodeMap: class NamedNodeMap { }, DOMTokenList, DOMException, DOMRect, DOMRectReadOnly: DOMRect, DOMParser, XMLSerializer, Range, Selection, DataTransfer, DataTransferItem, DataTransferItemList, StaticRange: Range, NodeFilter, TreeWalker, NodeIterator: TreeWalker,
    CSSStyleDeclaration, CSSStyleSheet, StyleSheet: CSSStyleSheet, CSSRule, CSSStyleRule, CSSGroupingRule, CSSMediaRule, CSSSupportsRule, CSSKeyframesRule, CSSFontFaceRule, CSSImportRule, CSS, customElements, CustomElementRegistry: class CustomElementRegistry { },
    MediaSource, SourceBuffer, MediaError, TextTrack, CanvasRenderingContext2D, OffscreenCanvasRenderingContext2D, ImageBitmapRenderingContext, CanvasGradient, CanvasPattern, TextMetrics, Path2D, ImageData, ImageBitmap, createImageBitmap, OffscreenCanvas, MediaStream, DOMMatrix, DOMMatrixReadOnly: DOMMatrix, WebKitCSSMatrix: DOMMatrix, DOMPoint, DOMPointReadOnly: DOMPoint, DOMQuad, Image, Audio, Option,
    visualViewport: Object.defineProperties(new EventTarget(), { width: { get: () => view.width }, height: { get: () => view.height }, pageTop: { get: () => view.scroll || 0 }, pageLeft: { get: () => view.left || 0 }, offsetTop: { value: 0 }, offsetLeft: { value: 0 }, scale: { value: 1 } }),
    MutationObserver, IntersectionObserver, ResizeObserver, PerformanceObserver, IntersectionObserverEntry, MediaQueryList, MediaQueryListEvent,
    setTimeout: (f, ms, ...a) => timer(f, ms, false, a), setInterval: (f, ms, ...a) => timer(f, ms, true, a), clearTimeout: clearTimer, clearInterval: clearTimer,
    requestAnimationFrame: frame, cancelAnimationFrame: clearTimer,
    requestIdleCallback: f => timer(() => f({ didTimeout: false, timeRemaining: () => 10 }), 1, false, []), cancelIdleCallback: clearTimer,
    queueMicrotask: f => { Promise.resolve().then(() => { try { f(); } catch (e) { uncaught(e); } }); }, reportError: uncaught,
    fetch, Headers, Request, Response, AbortController, AbortSignal, XMLHttpRequest, XMLHttpRequestEventTarget: EventTarget, WebSocket, EventSource, FormData, URL, URLSearchParams, Blob, File, FileReader, FileList: class FileList { }, DataTransfer: class DataTransfer { constructor() { this.items = []; this.files = list([]); this.types = []; } setData() { } getData() { return ''; } },
    TextEncoder, TextDecoder, TextEncoderStream, TextDecoderStream, ReadableStream, WritableStream, TransformStream, btoa, atob, structuredClone: v => structuredClone(v), MessageChannel, MessagePort, BroadcastChannel, Worker, SharedWorker,
    indexedDB, IDBFactory, IDBDatabase, IDBTransaction, IDBObjectStore, IDBIndex, IDBCursor, IDBCursorWithValue, IDBRequest, IDBOpenDBRequest, IDBKeyRange, IDBVersionChangeEvent,
    Storage, History, Location, Navigator, navigator, history, performance, crypto, Crypto, SubtleCrypto, CryptoKey, matchMedia, getComputedStyle, getSelection: () => selection,
    scrollTo(x, y) { const o = typeof x === 'object' && x ? x : { left: x, top: y }; const el = document.documentElement, most = i => el ? Math.max(0, el._box()[2 + i] - (i ? view.height : view.width)) : 0;
      const to = (v, old, i) => v === undefined ? old || 0 : +v > 0 ? Math.min(+v, el && host(5, String(el._id)) ? most(i) : +v) : 0;
      const left = to(o.left, view.left, 0), top = to(o.top, view.scroll, 1);
      if (left === (view.left || 0) && top === (view.scroll || 0)) return;
      view.left = left; view.scroll = top;
      goes(0, left, top);
    },
    scroll(x, y) { window.scrollTo(x, y); },
    scrollBy(x, y) { const o = typeof x === 'object' && x ? x : { left: x, top: y }; window.scrollTo((view.left || 0) + (+o.left || 0), (view.scroll || 0) + (+o.top || 0)); },
    focus() { }, blur() { }, close() { }, stop() { }, print() { }, moveTo() { }, resizeTo() { }, postMessage(data) { timer(() => window.dispatchEvent(new MessageEvent('message', { data, origin: parseURL(pageURL).origin, source: window })), 0, false, []); },
    open(url, name) { if (url) { if (name === '_self') leave(url); else windows.push(resolve(String(url))); }
      const w = { closed: false, focus() { }, blur() { }, close() { w.closed = true; }, postMessage() { }, opener: window };
      return name === '_self' ? window : Object.defineProperty(w, 'location', { get: () => ({ set href(v) { windows.push(resolve(String(v))); }, replace(v) { windows.push(resolve(String(v))); } }), set(v) { windows.push(resolve(String(v))); } }); }, alert(t) { said.push(String(t === undefined ? '' : t)); }, confirm: t => !!host(2, String(t === undefined ? '' : t)), prompt(t, v) { const b = host(3, String(t === undefined ? '' : t) + '\0' + (v === undefined ? '' : v)); return b ? plainText(b) : null; },
    console: Object.fromEntries(words('log info debug warn trace group groupCollapsed groupEnd table dir dirxml time timeEnd timeLog count countReset assert clear').map(n => [n, () => { }])),
  });
  window.console.error = (...a) => report(a.map(x => x instanceof Error ? x.name + ': ' + x.message : typeof x === 'object' ? '[object]' : x).join(' '));

  function loaded() {
    if (document.readyState !== 'loading') return;
    const step = s => { document.readyState = s; document.dispatchEvent(new Event('readystatechange')); };
    step('interactive');
    for (const e of gather(document, e => e.localName === 'link')) if (!e._ran && e.attrs.href && /\b(stylesheet|preload)\b/i.test(e.attrs.rel || '')) { e._ran = true; later(e, 'load'); }
    document.dispatchEvent(new Event('DOMContentLoaded', { bubbles: true }));
    timer(() => { step('complete'); window.dispatchEvent(new Event('load')); window.dispatchEvent(new kinds.PageTransitionEvent('pageshow')); }, 1, false, []);
  }

  window.__turn = turn;
  window.__page = {
    // The page as the server sent it. Returns the scripts it will need, so
    // that they can be fetched together.
    load(html, url, o) {
      o = o || {};
      pageURL = url; visits = [{ url, state: null }];
      Object.assign(view, o.view);
      above = o.frame || null;
      if (above) {
        const w = to => farWindow(to, { location: { get: () => ({ get href() { return denied(); }, set href(v) { if (touched) ups.push(resolve(String(v))); }, replace(v) { if (touched) ups.push(resolve(String(v))); }, toString: denied }), set(v) { if (touched) ups.push(resolve(String(v))); } } });
        const p = w('parent'), t = above.deep ? w('top') : p;
        p.parent = p.top = t.parent = t.top = t; if (above.deep) p.parent = t;
        window.parent = p; Object.defineProperty(window, 'top', { get: () => t, configurable: true }); window.name = above.name || '';
      }
      if (o.language) { language = o.language; navigator.language = language; navigator.languages = [language, language.slice(0, 2)]; }
      quiet = !!o.quiet;
      local = storage(o.local); session = storage(o.session); jar = o.cookies || {};
      window.origin = above && above.own || parseURL(url).origin;
      parseInto(document, html);
      document.readyState = 'loading';
      const base = gather(document, e => e.localName === 'base' && e.attrs.href, true)[0];
      if (base) baseURL = resolve(base.attrs.href, url);
      // An element with an id is also a name for the page's scripts.
      for (const e of gather(document, e => e.attrs.id !== undefined)) {
        const n = e.attrs.id;
        if (n && !(n in window)) Object.defineProperty(window, n, { get: () => document.getElementById(n) || undefined, set(value) { Object.defineProperty(window, n, { value, writable: true, configurable: true, enumerable: true }); }, configurable: true });
      }
      planScripts();
      for (const i of gather(document, e => e instanceof HTMLImageElement)) i._load();
      dirty = true;
      return toText([...queue.filter(s => s.attrs.src), ...gather(document, e => e.localName === 'link' && e.attrs.rel === 'modulepreload')].map(s => resolve(s.attrs.src || s.attrs.href)));
    },
    // Runs the next of the page's scripts. "" when there are no more, else
    // the address of the one whose source must be passed to `source`.
    step() {
      const s = queue[0];
      if (!s) return '""';
      if (kindOf(s) === 'module') { queue.shift(); modules = modules.then(() => runModule(s)); return 'true'; }
      if (s.attrs.src) return toText(resolve(s.attrs.src));
      queue.shift();
      runCode(s.textContent, 'inline', s);
      return 'true';
    },
    source(code) {
      const s = queue.shift();
      if (code === null) { s.dispatchEvent(new Event('error')); return ''; }
      runCode(code, resolve(s.attrs.src), s);
      later(s, 'load');
      return '';
    },
    // Keeps a file fetched ahead, for the modules that will want it.
    keep(url, code) { sources.set(url, code); return ''; },
    ready() { modules = modules.then(loaded); return ''; },
    run(code, name) { runCode(code, name); return ''; },
    // `state` after `run`: what waited for a timer has gone on meanwhile.
    state, run() { runTimers(); return ''; }, tick() { runTimers(); return state(); },
    pictured(url, w, h, open) { pictured(url, w, h, open); return ''; },
    blobPicture(url) { blobPicture(url); return ''; },
    // Without `body`, its bytes are in `__in`.
    answer(id, status, body, headers, url) { if (body === null) { body = __in; delete window.__in; } answer(id, status, body, headers, url); return ''; },
    // What was typed and ticked since the last time.
    values(texts, checks) {
      for (const [at, v] of texts) {
        const el = byId.get(at);
        if (!el || el.value === v) continue;
        frames = 0;
        focus(el);
        if (el instanceof HTMLSelectElement) { for (const o of el.options) o._selected = o.value === v; touch(el); changedByUser(el); continue; }
        const last = v.slice(-1) || 'Backspace', [, up] = key(el, last);
        el._value = v; touch(el);
        edited = el;
        el.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, data: last, inputType: 'insertText', isTrusted: true, view: window }));
        up();
      }
      for (const [at, on] of checks) { const el = byId.get(at); if (el && el.checked !== on) { el._checked = on; touch(el); } }
      return '';
    },
    click(id) {
      const el = byId.get(id);
      touched = true;
      let proceed = true;
      frames = 0;
      if (el && !(isControl(el) && el.disabled)) {
        for (const t of ['pointerover', 'mouseover', 'pointerdown']) el.dispatchEvent(mouse(t));
        if (el.dispatchEvent(mouse('mousedown'))) {
          const to = takesFocus(el);
          focus(to);
          if (!hostOf(el) && !(to && isControl(to))) selection.removeAllRanges();
        }
        for (const t of ['pointerup', 'mouseup']) el.dispatchEvent(mouse(t));
        const was = ticked(el) && el.checked;
        if (ticked(el)) el.checked = el.type === 'radio' || !was;
        proceed = el.dispatchEvent(mouse('click'));
        if (ticked(el)) { if (!proceed) el.checked = was; else if (el.checked !== was) changedByUser(el); }
        else if (proceed) {
          if (follow(el)) proceed = false;
          const b = el.closest('button,input');
          if (proceed && b && b.form && b.type === 'submit')
            proceed = b.form.dispatchEvent(new SubmitEvent('submit', { bubbles: true, cancelable: true, submitter: b, isTrusted: true }));
        }
      }
      return toText({ proceed });
    },
    // A click and all that follows from it: links, forms, boxes to tick.
    press(id, x, y, apart) {
      const el = byId.get(id);
      if (!el) return '';
      Object.assign(spot, { clientX: x, clientY: y, pageX: x, pageY: y + (view.scroll || 0) });
      if (!JSON.parse(this.click(id)).proceed) return '';
      const near = el.closest('a[href],button,input');
      if (!near) return '';
      if (near.localName === 'a') {
        if (hostOf(near)) return '';
        const to = resolve(near.attrs.href.trim());
        if (apart) windows.push(to); else aim(to, near.attrs.target);
      } else if (near.form && (near.type === 'submit' || near.type === 'image')) {
        if (near.form.hasAttribute('novalidate') || near.form.checkValidity()) near.form._send(near);
      }
      return '';
    },
    // Enter in a field sends its form, unless the page has other plans.
    submit(id) {
      const el = byId.get(id);
      if (!el || !JSON.parse(this.enter(id)).proceed) return '';
      const f = el.form;
      if (!f || !(el instanceof HTMLInputElement)) return '';
      const by = f.elements.find(e => (e.localName === 'button' || e.localName === 'input') && e.type === 'submit' && !e.disabled);
      if (by) this.press(by._id, 0, 0); else f.requestSubmit();
      return '';
    },
    // The pointer is over another element (0: none).
    over(id, x, y) {
      Object.assign(spot, { clientX: x, clientY: y, pageX: x, pageY: y + (view.scroll || 0) });
      const to = byId.get(id) || null, from = under && under.isConnected ? under : null;
      if (to !== from) {
        const path = e => { const p = []; for (; e; e = e.parentNode || (e instanceof ShadowRoot ? e.host : null)) if (e instanceof Element) p.push(e); return p; };
        const a = path(from), b = path(to);
        const one = (e, t, more) => { e.dispatchEvent(mouse('pointer' + t, more)); e.dispatchEvent(mouse('mouse' + t, more)); };
        if (from) one(from, 'out', { relatedTarget: to });
        for (const e of a) if (!b.includes(e)) one(e, 'leave', { relatedTarget: to, bubbles: false });
        if (to) one(to, 'over', { relatedTarget: from });
        for (const e of b.reverse()) if (!a.includes(e)) one(e, 'enter', { relatedTarget: from, bubbles: false });
        under = to;
      }
      if (to) { to.dispatchEvent(mouse('pointermove')); to.dispatchEvent(mouse('mousemove')); }
      return '';
    },
    // What happened to the animations and transitions of the page.
    stirred(all) {
      for (const [id, type, name, after, part] of all) {
        const el = byId.get(id);
        if (!el) continue;
        const animation = type.startsWith('animation');
        const e = new (animation ? AnimationEvent : TransitionEvent)(type, Object.assign({ bubbles: true, cancelable: !animation, elapsedTime: after, pseudoElement: ['', '::before', '::after'][part] }, animation ? { animationName: name } : { propertyName: name }));
        el.dispatchEvent(e);
      }
      return '';
    },
    // What happened to a film; what its controls are used for.
    film(id, e) {
      for (const m of medias) if (m._id === id) {
        if (e.e === 'part') { const b = m._source && m._source.sourceBuffers.find(b => b._part === e.part); if (b) b._done(e); } else m._event(e);
      }
      return '';
    },
    filmDo(id, what, v) {
      touched = true;
      for (const m of medias) if (m._id === id) {
        if (what === 'play') { if (m.paused) m.play().catch(() => { }); else m.pause(); }
        else if (what === 'seek') m.currentTime = v * (m.duration || 0);
        else if (what === 'mute') m.muted = !m.muted;
        else if (what === 'full') { if (document.fullscreenElement) document.exitFullscreen(); else m.requestFullscreen(); }
      }
      return '';
    },
    leaveFull() { document.exitFullscreen(); return ''; },
    // A key that no field takes. False when the page used it.
    key(name, code, mods) {
      const el = document._focus && document._focus.isConnected ? document._focus : document.body || document.documentElement;
      frames = 0;
      if (!el) return 'true';
      touched = true;
      const [on, up] = key(el, name, Object.assign({ code }, mods));
      const did = on && typed(name, mods);
      up();
      return String(on && !did);
    },
    // How far the page, or an element of it, was scrolled.
    scrolled(id, x, y) {
      frames = 0;
      if (id) tops.set(id, [x, y]); else { view.scroll = y; view.left = x; }
      tellScroll(id);
      return '';
    },
    blur() { frames = 0; focus(null); return ''; },
    focused() { const e = document._focus; return String(e && e.isConnected ? e._id : 0); },
    // The caret goes to a place, or what is chosen reaches there.
    put(id, ix, at, more) {
      const to = placeIn(id, ix, at);
      if (!to) return '';
      if (more && selection._live) selection.extend(to[0], to[1]);
      else { const h = hostOf(to[0]); if (h) focus(h); selection.collapse(to[0], to[1]); }
      return '';
    },
    word() { selection.modify('move', 'left', 'word'); selection.modify('extend', 'right', 'word'); return ''; },
    unpick() { selection.removeAllRanges(); return ''; },
    paste(text) { paste(text); return ''; },
    copy() { return String(clip('copy')); },
    // Enter in a field.
    enter(id) {
      const el = byId.get(id);
      let proceed = true;
      frames = 0;
      if (el) { focus(el); const [on, up] = key(el, 'Enter'); proceed = on; settleEdit(null); up(); }
      return toText({ proceed });
    },
    travel(n) { travel(n); return ''; },
    // The files chosen: each with its bytes in `__in`, then that they are all.
    file(name, type, lastModified) { chosen.push(new File([__in], name, { type, lastModified })); delete window.__in; return ''; },
    chosen() {
      const el = chooser, all = chosen;
      chooser = null; chosen = [];
      if (!el) return '';
      if (!all.length) { el.dispatchEvent(new Event('cancel', { bubbles: true })); return ''; }
      el.files = all;
      changedByUser(el);
      return '';
    },
    // The bytes request `id` sends, left in `__out`.
    line(n, e) { const l = lines.get(n); if (l) l._hears(e); },
    sum(id, good) {
      const w = sums.get(id); sums.delete(id);
      if (w) good ? w[0](window.__in.slice().buffer) : w[1](new DOMException('The operation failed', 'OperationError'));
    },
    // A letter from another page; `port`: for one end of a channel.
    mail(from, data, origin, port) {
      const source = from === 'parent' ? window.parent : from === 'top' ? window.top : aimed.has(from) ? aimed.get(from).contentWindow : null;
      const got = [];
      let v;
      try { const [a, b] = JSON.parse(data); v = unpacked(a, from); b.forEach(p => unpacked(p, from, got)); } catch (e) { uncaught(e); return ''; }
      const to = port ? ports.get(port) : window;
      if (to) to.dispatchEvent(new MessageEvent('message', port ? { data: v, ports: got } : { data: v, origin, source, ports: got }));
      return '';
    },
    // A click in a frame counts as one here.
    framePressed() { touched = true; return ''; },
    frameLoaded(id) { const e = aimed.get(id); if (e) e.dispatchEvent(new Event('load')); return ''; },
    frameFull(id, on) { const e = aimed.get(id); if (e && on) setFull(e); else if (document.fullscreenElement === e) setFull(null); return ''; },
    body(id) { window.__out = bodies.get(id); bodies.delete(id); return ''; },
    boxes(more) {
      const { width, height, dark } = view;
      Object.assign(view, more);
      if (width !== view.width || height !== view.height || dark !== view.dark) {
        frames = 0;
        for (const q of [...queries]) q._look();
        if (width !== view.width || height !== view.height) {
          window.dispatchEvent(new UIEvent('resize', { view: window }));
          window.visualViewport.dispatchEvent(new Event('resize'));
          for (const e of gather(document, e => e.localName === 'img' && e.isConnected && (e.attrs.srcset || e.parentNode && e.parentNode.localName === 'picture'), false)) { const was = e._pic && e._pic.url; e._load(); if (e._pic.url !== was) touch(e); }
        }
      }
      for (const r of resizers) { try { r._look(); } catch (e) { uncaught(e); } }
      watch();
      return '';
    },
    scriptDone(id, code) {
      const s = byId.get(id);
      waited.delete(id);
      if (!s) return '';
      if (code === null) s.dispatchEvent(new Event('error'));
      else { runCode(code, resolve(s.attrs.src), s); s.dispatchEvent(new Event('load')); }
      return '';
    },
  };
  for (const n of ['__turn', '__page', '__import', '__moduleURL', '__moduleSource', '__moduleMeta']) Object.defineProperty(window, n, { value: window[n], enumerable: false, configurable: true });
})(globalThis);
