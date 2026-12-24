// What the agent's browser tools run inside a page. The app evaluates this file as an expression
// and calls it with a command and its arguments; the answer is always a JSON string.
//
// One call works on a "root": the top page, or (on macOS) a frame of another site. Frames of the
// same site, open shadow roots and code editors inside a root are read and used from here.
(function (cmd, a) {
  'use strict';
  const W = window;
  const D = document;
  const answer = (o) => JSON.stringify(o);
  // A frame its parent can read is handled from the parent.
  try {
    if (W !== W.parent && W.parent.document) return answer({ skip: true });
  } catch (_) {
    /* another site's frame: a root of its own */
  }
  if (!W.__opencue) {
    Object.defineProperty(W, '__opencue', { value: { els: [], base: 0, last: null, cur: null, priv: new WeakSet(), files: [], pick: null, veil: null } });
  }
  const S = W.__opencue;
  const MAX_TEXT = 400000;
  const MAX_NODES = 120000;
  const MAX_ELS = 3000;

  const viewOf = (el) => el.ownerDocument.defaultView || W;
  const squash = (s) => String(s || '').trim().replace(/\s+/g, ' ');

  // ---------- code editors ----------

  /** The editor drawn by `el`, if it is one: how to read it, write it and focus it. */
  function editorOf(el) {
    const c = el.classList;
    if (!c || !c.length) return null;
    try {
      if (el.CodeMirror && el.CodeMirror.getValue) {
        const cm = el.CodeMirror;
        return { get: () => cm.getValue(), set: (t) => cm.setValue(t), focus: () => cm.focus() };
      }
      if (c.contains('cm-editor')) {
        const box = el.querySelector('.cm-content');
        const view = ['cmView', 'cmTile'].map((k) => box && box[k])
          .map((v) => v && (v.view || (v.root && v.root.view)))
          .find((v) => v && v.state && v.dispatch);
        if (view) {
          return {
            get: () => view.state.doc.toString(),
            set: (t) => view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: t } }),
            focus: () => view.focus(),
          };
        }
        return {
          get: () => [...el.querySelectorAll('.cm-line')].map((l) => l.textContent).join('\n'),
          box,
          focus: () => box && box.focus(),
          partial: true,
        };
      }
      if (c.contains('monaco-editor')) {
        const api = viewOf(el).monaco && viewOf(el).monaco.editor;
        const ed = api && api.getEditors && api.getEditors().find((e) => {
          const n = e.getDomNode && e.getDomNode();
          return n && (n === el || el.contains(n) || n.contains(el));
        });
        if (ed && ed.getModel && ed.getModel()) {
          return { get: () => ed.getModel().getValue(), set: (t) => ed.getModel().setValue(t), focus: () => ed.focus() };
        }
        const top = (l) => parseFloat(l.style.top) || 0;
        return {
          get: () => [...el.querySelectorAll('.view-line')].sort((p, q) => top(p) - top(q))
            .map((l) => l.textContent.replace(/\u00a0/g, ' ')).join('\n'),
          box: el.querySelector('textarea, .native-edit-context'),
          focus: () => { const t = el.querySelector('textarea, .native-edit-context'); if (t) t.focus(); },
          partial: true,
        };
      }
      if (c.contains('ace_editor') && el.env && el.env.editor) {
        const ed = el.env.editor;
        return { get: () => ed.getValue(), set: (t) => ed.setValue(t, 1), focus: () => ed.focus() };
      }
    } catch (_) {
      /* an editor we can't talk to is read like any other part of the page */
    }
    return null;
  }

  /** JupyterLab only draws the cells in view; when its model is reachable, read them all. */
  function notebookOf(el) {
    if (!el.classList || !el.classList.contains('jp-Notebook')) return null;
    try {
      const w = viewOf(el);
      const app = w.jupyterapp || w.jupyterlab;
      const panel = app && app.shell && app.shell.currentWidget;
      if (!panel || !panel.node || !panel.node.contains(el)) return null;
      const cells = panel.context.model.toJSON().cells;
      return Array.isArray(cells) ? cells : null;
    } catch (_) {
      return null;
    }
  }

  const src = (s) => (Array.isArray(s) ? s.join('') : String(s || ''));

  // ---------- reading ----------

  const SKIP = /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|HEAD|META|LINK|TITLE|OBJECT|EMBED)$/;
  const USE = 'a[href],button,input,textarea,select,summary,[role=button],[role=link],[role=tab],[role=checkbox],[role=radio],[role=switch],[role=menuitem],[role=menuitemcheckbox],[role=menuitemradio],[role=option],[role=treeitem],[role=combobox],[role=textbox],[role=searchbox],[role=slider],[onclick],[contenteditable=""],[contenteditable=true],[contenteditable=plaintext-only]';

  /** Passwords, one-time codes, card details and what the user filled in through a secure form: the
   * agent never reads or writes them. Once private, a field stays so ("show password" makes it text). */
  function secret(el) {
    if (el.tagName !== 'INPUT' && el.tagName !== 'TEXTAREA') return false;
    if (S.priv.has(el)) return true;
    const yes = el.type === 'password' || /password|one-time-code|cc-(number|csc|exp)/i.test(el.getAttribute('autocomplete') || '');
    if (yes) S.priv.add(el);
    return yes;
  }
  const REFUSED = 'Refused: that field is private. Use browser_credentials, so the user fills it in.';

  /** Everything that matches, in shadow roots and frames of the same site too. */
  function deep(selector) {
    const out = [];
    const look = (root) => {
      out.push(...root.querySelectorAll(selector));
      for (const n of root.querySelectorAll('*')) {
        if (n.shadowRoot) look(n.shadowRoot);
        else if (n.tagName === 'IFRAME' || n.tagName === 'FRAME') {
          let inner = null;
          try { inner = n.contentDocument; } catch (_) { /* another site */ }
          if (inner) look(inner);
        }
      }
    };
    look(D);
    return out;
  }

  /** What a field is called on the page. */
  function nameOf(el) {
    const label = el.labels && el.labels.length ? el.labels[0].innerText : '';
    const by = (el.getAttribute('aria-labelledby') || '').split(/\s+/).map((id) => id && el.getRootNode().getElementById && el.getRootNode().getElementById(id)).filter(Boolean).map((n) => n.innerText).join(' ');
    return squash(el.getAttribute('aria-label')) || squash(by) || squash(label) || squash(el.getAttribute('placeholder')) || squash(el.title) || squash(el.name);
  }

  const TEXTUAL = /^(text|email|tel|password|number|search|url)$/;
  /** Tells a field from the others, to find it again if the page draws it anew. */
  const sigOf = (el) => JSON.stringify([el.name, el.id, el.getAttribute('autocomplete'), nameOf(el)]);

  function describe(el, editor) {
    const tag = el.tagName.toLowerCase();
    if (editor) return 'code editor "' + squash(editor.get()).slice(0, 80) + '"';
    const role = el.getAttribute('role');
    let kind = tag;
    if (tag === 'input') kind += '[' + (el.type || 'text') + ']';
    else if (role && role !== tag) kind += '[' + role + ']';
    let own = '';
    if (tag === 'select') own = [...el.selectedOptions].map((o) => o.label).join(', ');
    else if (tag !== 'input' && tag !== 'textarea') own = el.innerText;
    const img = el.querySelector && el.querySelector('img[alt]');
    const name = squash(own) || nameOf(el) || squash(img ? img.alt : '');
    let out = kind + ' "' + name.slice(0, 80) + '"';
    if (tag === 'a') out += ' -> ' + String(el.href || '').slice(0, 100);
    if ((tag === 'input' && !/^(checkbox|radio|submit|button|file|image|reset)$/.test(el.type)) || tag === 'textarea') {
      if (secret(el)) out += ' (private, ' + (el.value ? 'filled in' : 'empty') + ')';
      else if (el.value) out += ' = "' + squash(el.value).slice(0, 80) + '"';
    }
    if (tag === 'select') out += ' options: ' + [...el.options].slice(0, 12).map((o) => squash(o.label)).join(' | ').slice(0, 200);
    if (el.checked === true || el.getAttribute('aria-checked') === 'true') out += ' (checked)';
    if (el.getAttribute('aria-expanded')) out += el.getAttribute('aria-expanded') === 'true' ? ' (open)' : ' (closed)';
    if (el.getAttribute('aria-selected') === 'true') out += ' (selected)';
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') out += ' (disabled)';
    return out;
  }

  /** The page as text, plus the things that can be used, in the order they appear. */
  function read(withEls) {
    let text = '';
    let nodes = 0;
    const els = [];
    const lines = [];
    const frames = [];
    const full = () => text.length >= MAX_TEXT || nodes >= MAX_NODES;
    const nl = (n) => {
      if (!text) return;
      const have = /\n*$/.exec(text.slice(-2))[0].length;
      if (have < n) text = text.replace(/[ \t]+$/, '') + '\n'.repeat(n - have);
    };
    const add = (el, editor) => {
      if (!withEls || els.length >= MAX_ELS) return;
      lines.push('[' + (a.base + els.length) + '] ' + describe(el, editor));
      els.push(el);
    };
    const kids = (n, ctx) => { for (const c of n.childNodes) { if (full()) return; visit(c, ctx); } };

    function visit(n, ctx) {
      if (full()) return;
      nodes++;
      if (n.nodeType === 3) {
        if (ctx.hidden) return;
        if (ctx.pre) { text += n.data; return; }
        const t = n.data.replace(/\s+/g, ' ');
        if (t === ' ' && /(^|\s)$/.test(text.slice(-1))) return;
        text += /\s$/.test(text.slice(-1)) ? t.replace(/^ /, '') : t;
        return;
      }
      if (n.nodeType !== 1 || SKIP.test(n.tagName) || (S.cur && n === S.cur.host)) return;
      const tag = n.tagName;
      const st = viewOf(n).getComputedStyle(n);
      if (st.display === 'none') return;
      if (tag === 'BR') { text += '\n'; return; }
      const hidden = st.visibility === 'hidden' || st.visibility === 'collapse';
      const r = n.getBoundingClientRect();
      const seen = !hidden && r.width > 0 && r.height > 0;

      if (tag === 'IFRAME' || tag === 'FRAME') {
        if (!seen) return;
        let inner = null;
        try { inner = n.contentDocument; } catch (_) { /* another site */ }
        if (inner && inner.body) {
          nl(2);
          kids(inner.body, { pre: false, hidden: false, inside: false, cursor: '' });
          nl(2);
        } else if (r.width > 20 && r.height > 20 && n.src) {
          frames.push(n.src);
        }
        return;
      }
      const cells = seen && notebookOf(n);
      if (cells) {
        nl(2);
        cells.forEach((c, i) => {
          text += '[cell ' + (i + 1) + ', ' + c.cell_type + ']\n' + src(c.source) + '\n';
          for (const o of c.outputs || []) {
            const t = src(o.text) || src(o.data && o.data['text/plain']) || (o.ename ? o.ename + ': ' + o.evalue : '');
            if (t) text += '[output]\n' + t.slice(0, 4000) + '\n';
          }
          text += '\n';
        });
        // The cells on screen can still be clicked and written to.
        const keep = text;
        kids(n, ctx);
        text = keep;
        return;
      }
      const editor = seen && editorOf(n);
      if (editor) {
        nl(1);
        const t = editor.get();
        text += '```\n' + t.replace(/\s+$/, '') + '\n```' + (editor.partial ? ' (only the lines on screen: scroll for more)' : '');
        nl(1);
        add(n, editor);
        return;
      }
      const pointer = st.cursor === 'pointer' && ctx.cursor !== 'pointer' && !ctx.inside;
      const use = seen && !(tag === 'INPUT' && n.type === 'hidden') && (n.matches(USE) || pointer);
      if (use) add(n, null);
      if (/^(INPUT|SELECT|TEXTAREA|BUTTON)$/.test(tag) && /\S$/.test(text)) text += ' ';
      if (tag === 'SELECT' || tag === 'INPUT') return;
      if (tag === 'TEXTAREA') {
        if (seen && !secret(n) && n.value.length > 80) { nl(1); text += n.value; nl(1); }
        return;
      }
      if (tag === 'IMG') { if (seen && squash(n.alt)) text += '[image: ' + squash(n.alt).slice(0, 120) + ']'; return; }
      if (tag === 'SVG' || tag === 'svg' || tag === 'CANVAS') return;

      const inner = {
        pre: /^(pre|pre-wrap|break-spaces|pre-line)$/.test(st.whiteSpace),
        hidden,
        inside: ctx.inside || use,
        cursor: st.cursor,
      };
      const block = !/^(inline|contents|ruby)/.test(st.display) && st.display !== 'table-cell';
      const head = /^H([1-6])$/.exec(tag);
      if (block) nl(head || tag === 'P' ? 2 : 1);
      if (head) text += '#'.repeat(+head[1]) + ' ';
      if (tag === 'LI') text += '- ';
      if (st.display === 'table-cell' && text && !/[\n\t]$/.test(text)) text += '\t';
      if (n.shadowRoot) kids(n.shadowRoot, inner);
      else if (tag === 'SLOT' && n.assignedNodes({ flatten: true }).length) {
        for (const c of n.assignedNodes({ flatten: true })) visit(c, inner);
      } else kids(n, inner);
      if (block) nl(head || tag === 'P' ? 2 : 1);
    }

    if (D.body) visit(D.body, { pre: false, hidden: false, inside: false, cursor: '' });
    // Places for files are usually out of sight, behind a button of the page's own.
    if (withEls) for (const f of deep('input[type=file]')) if (!els.includes(f) && !f.disabled) { add(f, null); lines[lines.length - 1] += ' (out of sight)'; }
    if (withEls) { S.els = els; S.base = a.base; }
    text = text.replace(/[ \t]+\n/g, '\n').replace(/\n{3,}/g, '\n\n').trim();
    const root = D.scrollingElement || D.documentElement;
    return {
      url: location.href,
      title: D.title,
      text,
      cut: full(),
      elements: lines,
      frames,
      below: root ? Math.max(0, Math.round(root.scrollHeight - root.scrollTop - W.innerHeight)) : 0,
      above: root ? Math.round(root.scrollTop) : 0,
    };
  }

  // ---------- pointing ----------

  /** The middle of an element, counted from the top left of this root. */
  function middle(el) {
    const r = el.getBoundingClientRect();
    let x = r.left + r.width / 2;
    let y = r.top + r.height / 2;
    for (let w = viewOf(el); w !== W && w.frameElement; w = w.parent) {
      const f = w.frameElement;
      const fr = f.getBoundingClientRect();
      x += fr.left + f.clientLeft;
      y += fr.top + f.clientTop;
    }
    return { x, y };
  }

  /** What is at a point, inside shadow roots and frames of the same site too. */
  function at(x, y) {
    let doc = D;
    let el = null;
    for (let i = 0; i < 20; i++) {
      const hit = doc.elementFromPoint(x, y);
      if (!hit || hit === el) return el;
      el = hit;
      if (el.shadowRoot) { doc = el.shadowRoot; continue; }
      if (el.tagName === 'IFRAME' || el.tagName === 'FRAME') {
        let inner = null;
        try { inner = el.contentDocument; } catch (_) { /* another site */ }
        if (!inner) return el;
        const r = el.getBoundingClientRect();
        x -= r.left + el.clientLeft;
        y -= r.top + el.clientTop;
        doc = inner;
        continue;
      }
      return el;
    }
    return el;
  }

  /** The agent's own pointer, drawn over the page. It never takes clicks and the page can't look
   * inside it. */
  function cursor(x, y) {
    let c = S.cur;
    if (!c || !c.host.isConnected) {
      const svg = 'http://www.w3.org/2000/svg';
      const host = D.createElement('div');
      host.setAttribute('aria-hidden', 'true');
      host.style.cssText = 'all:initial;position:fixed;left:0;top:0;width:0;height:0;z-index:2147483647;pointer-events:none';
      const root = host.attachShadow({ mode: 'closed' });
      const move = D.createElement('div');
      const still = W.matchMedia && W.matchMedia('(prefers-reduced-motion: reduce)').matches;
      move.style.cssText = 'position:absolute;left:0;top:0;pointer-events:none;will-change:transform' + (still ? '' : ';transition:transform .32s cubic-bezier(.2,.8,.2,1)');
      const ring = D.createElement('div');
      ring.style.cssText = 'position:absolute;left:-16px;top:-16px;width:32px;height:32px;border-radius:50%;box-sizing:border-box;border:2px solid ' + a.color + ';opacity:0';
      const icon = D.createElementNS(svg, 'svg');
      icon.setAttribute('width', '22');
      icon.setAttribute('height', '24');
      icon.setAttribute('viewBox', '0 0 22 24');
      icon.style.cssText = 'position:absolute;left:-2px;top:-2px;overflow:visible;filter:drop-shadow(0 1px 2px rgba(0,0,0,.35))';
      const p = D.createElementNS(svg, 'path');
      p.setAttribute('d', 'M2 2 L2 18.5 L6.6 14.6 L9.6 21.4 L12.8 20 L9.9 13.4 L16 13 Z');
      p.setAttribute('fill', a.color);
      p.setAttribute('stroke', '#fff');
      p.setAttribute('stroke-width', '1.6');
      p.setAttribute('stroke-linejoin', 'round');
      icon.appendChild(p);
      const tag = D.createElement('div');
      tag.textContent = String(a.name || '').slice(0, 24);
      tag.style.cssText = 'position:absolute;left:15px;top:19px;font:600 11px/1 system-ui,sans-serif;color:#fff;background:' + a.color + ';padding:4px 7px;border-radius:8px;white-space:nowrap;box-shadow:0 0 0 1px rgba(255,255,255,.85),0 1px 4px rgba(0,0,0,.3);display:' + (a.name ? 'block' : 'none');
      move.append(ring, icon, tag);
      root.appendChild(move);
      c = S.cur = { host, move, ring };
      move.style.transform = 'translate(' + W.innerWidth / 2 + 'px,' + W.innerHeight / 2 + 'px)';
      D.documentElement.appendChild(host);
      void move.offsetWidth;
    }
    c.move.style.transform = 'translate(' + x + 'px,' + y + 'px)';
    return c;
  }

  function press(x, y) {
    const c = cursor(x, y);
    if (c.ring.animate) c.ring.animate([{ opacity: 0.9, transform: 'scale(.3)' }, { opacity: 0, transform: 'scale(1.5)' }], { duration: 450, easing: 'ease-out' });
  }

  /** The element a call is about: by its number in the last snapshot, or by a point. */
  function target() {
    if (a.index !== undefined && a.index !== null) {
      const el = S.els[a.index - S.base];
      if (!el || a.index < S.base) return { missing: true };
      if (!el.isConnected) return { error: 'Element ' + a.index + ' is no longer on the page. Take a new snapshot.' };
      return { el };
    }
    if (typeof a.x === 'number' && typeof a.y === 'number') {
      const el = at(a.x, a.y);
      return el ? { el, x: a.x, y: a.y } : { error: 'There is nothing at ' + a.x + ', ' + a.y + ' (the page is ' + W.innerWidth + ' x ' + W.innerHeight + ').' };
    }
    return { error: 'Say which element with `index` (from the last snapshot).' };
  }

  function show(el) {
    const m = middle(el);
    if (m.x < 0 || m.y < 40 || m.x > W.innerWidth || m.y > W.innerHeight - 40) {
      el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
      return middle(el);
    }
    return m;
  }

  // ---------- acting ----------

  function mouse(el, x, y, double) {
    const w = viewOf(el);
    const r = el.getBoundingClientRect();
    const base = { bubbles: true, cancelable: true, composed: true, view: w, clientX: x === undefined ? r.left + r.width / 2 : x, clientY: y === undefined ? r.top + r.height / 2 : y, button: 0 };
    const send = (type, more) => {
      const Kind = type.startsWith('pointer') && w.PointerEvent ? w.PointerEvent : w.MouseEvent;
      return el.dispatchEvent(new Kind(type, Object.assign({ pointerId: 1, pointerType: 'mouse', isPrimary: true }, base, more)));
    };
    send('pointerover'); send('mouseover'); send('pointermove'); send('mousemove');
    for (let n = 1; n <= (double ? 2 : 1); n++) {
      send('pointerdown', { buttons: 1, detail: n });
      if (send('mousedown', { buttons: 1, detail: n })) {
        const f = el.closest('a[href],button,input,textarea,select,summary,[tabindex],[contenteditable=""],[contenteditable=true]');
        if (f && f.focus) f.focus({ preventScroll: true });
      }
      send('pointerup', { detail: n });
      send('mouseup', { detail: n });
      if (typeof el.click === 'function') el.click();
      else send('click', { detail: n });
    }
    if (double) send('dblclick', { detail: 2 });
  }

  function fire(el) {
    const w = viewOf(el);
    el.dispatchEvent(new w.Event('input', { bubbles: true }));
    el.dispatchEvent(new w.Event('change', { bubbles: true }));
  }

  /** Puts text where the caret is, the way typing would (undo and the page's own handlers work). */
  function insert(el, text) {
    const doc = el.ownerDocument;
    if (doc.execCommand && doc.execCommand('insertText', false, text)) return true;
    if (typeof el.setRangeText === 'function' && el.selectionStart !== null) {
      el.setRangeText(text, el.selectionStart, el.selectionEnd, 'end');
      fire(el);
      return true;
    }
    return false;
  }

  function writeInto(el, text, append) {
    const w = viewOf(el);
    const proto = el.tagName === 'TEXTAREA' ? w.HTMLTextAreaElement.prototype : w.HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, append ? el.value + text : text);
    fire(el);
  }

  function writeEditable(el, text, append) {
    const doc = el.ownerDocument;
    el.focus();
    const sel = viewOf(el).getSelection();
    const range = doc.createRange();
    range.selectNodeContents(el);
    if (append) range.collapse(false);
    sel.removeAllRanges();
    sel.addRange(range);
    if (!(doc.execCommand && doc.execCommand('insertText', false, text))) {
      el.textContent = append ? el.textContent + text : text;
      fire(el);
    }
  }

  /** The element with the keyboard focus, inside shadow roots and frames of the same site too. */
  function focused() {
    let el = D.activeElement;
    for (let i = 0; el && i < 20; i++) {
      if (el.shadowRoot && el.shadowRoot.activeElement) { el = el.shadowRoot.activeElement; continue; }
      if (el.tagName === 'IFRAME' || el.tagName === 'FRAME') {
        try { if (el.contentDocument) { el = el.contentDocument.activeElement; continue; } } catch (_) { /* another site */ }
        return { elsewhere: true };
      }
      break;
    }
    if (!el || el.tagName === 'BODY' || el.tagName === 'HTML') {
      return S.last && S.last.isConnected ? { el: S.last } : { el: el || D.body, none: true };
    }
    return { el };
  }

  const CODES = { Enter: 13, Tab: 9, Escape: 27, Backspace: 8, Delete: 46, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Home: 36, End: 35, PageUp: 33, PageDown: 34, ' ': 32, Insert: 45 };
  const NAMES = { esc: 'Escape', return: 'Enter', space: ' ', spacebar: ' ', del: 'Delete', up: 'ArrowUp', down: 'ArrowDown', left: 'ArrowLeft', right: 'ArrowRight', pgup: 'PageUp', pgdn: 'PageDown' };

  function combo(raw) {
    const out = { ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, key: '' };
    const parts = raw === '+' ? ['+'] : raw.replace(/\+\+$/, '+\u0000').split('+').map((p) => (p === '\u0000' ? '+' : p));
    parts.forEach((p, i) => {
      const k = p.trim().toLowerCase();
      if (i < parts.length - 1) {
        if (/^(ctrl|control)$/.test(k)) out.ctrlKey = true;
        else if (k === 'shift') out.shiftKey = true;
        else if (/^(alt|option)$/.test(k)) out.altKey = true;
        else if (/^(cmd|command|meta|super|win)$/.test(k)) out.metaKey = true;
        else if (/^(mod|cmdorctrl)$/.test(k)) out[/Mac/.test(navigator.platform) ? 'metaKey' : 'ctrlKey'] = true;
        return;
      }
      out.key = NAMES[k] || Object.keys(CODES).find((c) => c.toLowerCase() === k) || (/^f\d{1,2}$/.test(k) ? k.toUpperCase() : p.length === 1 ? p : '');
    });
    if (out.key.length === 1 && out.shiftKey) out.key = out.key.toUpperCase();
    return out.key ? out : null;
  }

  function strike(el, k) {
    const w = viewOf(el);
    const one = k.key.length === 1;
    const F = /^F(\d+)$/.exec(k.key);
    const n = CODES[k.key] || (F ? 111 + +F[1] : one ? k.key.toUpperCase().charCodeAt(0) : 0);
    const code = one && /[a-z]/i.test(k.key) ? 'Key' + k.key.toUpperCase() : one && /\d/.test(k.key) ? 'Digit' + k.key : k.key === ' ' ? 'Space' : k.key;
    const send = (type) => {
      const e = new w.KeyboardEvent(type, Object.assign({ bubbles: true, cancelable: true, composed: true, view: w, code, keyCode: n, which: n }, k));
      if (e.keyCode !== n) {
        Object.defineProperty(e, 'keyCode', { get: () => n });
        Object.defineProperty(e, 'which', { get: () => n });
      }
      return el.dispatchEvent(e);
    };
    let go = send('keydown');
    if (go && (one || k.key === 'Enter') && !k.ctrlKey && !k.metaKey) go = send('keypress');
    if (go) native(el, k);
    send('keyup');
  }

  /** What the browser itself does with a key: pages can't trigger it with their own events. */
  function native(el, k) {
    const doc = el.ownerDocument;
    const mod = k.ctrlKey || k.metaKey;
    const field = el.tagName === 'TEXTAREA' || (el.tagName === 'INPUT' && !/^(checkbox|radio|submit|button|file|image|reset)$/.test(el.type));
    const writing = field || el.isContentEditable;
    if (mod && k.key.toLowerCase() === 'a') {
      if (field) el.select(); else doc.execCommand('selectAll');
      return;
    }
    if (mod || k.altKey) return;
    switch (k.key) {
      case 'Enter':
        if (el.tagName === 'TEXTAREA' || el.isContentEditable) insert(el, '\n');
        else if (field && el.form) { if (el.form.requestSubmit) el.form.requestSubmit(); else el.form.submit(); } else if (!field && el.click && el !== doc.body) el.click();
        return;
      case ' ':
        if (writing) insert(el, ' ');
        else if (el.matches('button,summary,input,[role=button]')) el.click();
        else scrollable(el).scrollBy(0, viewOf(el).innerHeight * 0.85);
        return;
      case 'Tab': {
        const all = [...doc.querySelectorAll('a[href],button,input:not([type=hidden]),textarea,select,summary,[tabindex],[contenteditable=true]')]
          .filter((e) => e.tabIndex >= 0 && !e.disabled && e.getClientRects().length);
        const next = all[(all.indexOf(el) + (k.shiftKey ? -1 : 1) + all.length) % all.length];
        if (next) { next.focus(); S.last = next; }
        return;
      }
      case 'Backspace': if (writing) doc.execCommand('delete'); return;
      case 'Delete': if (writing) doc.execCommand('forwardDelete'); return;
      default:
    }
    if (k.key.length === 1) { if (writing) insert(el, k.key); return; }
    if (writing) {
      const sel = viewOf(el).getSelection();
      const way = { ArrowLeft: ['left', 'character'], ArrowRight: ['right', 'character'], ArrowUp: ['backward', 'line'], ArrowDown: ['forward', 'line'], Home: ['backward', 'lineboundary'], End: ['forward', 'lineboundary'] }[k.key];
      if (way && sel && sel.modify) sel.modify(k.shiftKey ? 'extend' : 'move', way[0], way[1]);
      return;
    }
    const box = scrollable(el);
    const page = viewOf(el).innerHeight * 0.85;
    const by = { ArrowUp: -60, ArrowDown: 60, PageUp: -page, PageDown: page, Home: -1e9, End: 1e9 }[k.key];
    if (by) box.scrollBy({ top: by, behavior: 'instant' });
  }

  // ---------- scrolling ----------

  const canScroll = (el) => {
    if (el.scrollHeight - el.clientHeight < 8) return false;
    return el === (el.ownerDocument.scrollingElement || el.ownerDocument.documentElement) || /(auto|scroll|overlay)/.test(viewOf(el).getComputedStyle(el).overflowY);
  };

  function scrollable(el) {
    for (let n = el; n; n = n.parentElement || (n.getRootNode && n.getRootNode().host) || null) if (canScroll(n)) return n;
    return el.ownerDocument.scrollingElement || el.ownerDocument.documentElement;
  }

  /** The part that scrolls: the page or, in apps where the page itself doesn't, the biggest list. */
  function mainScroller() {
    const root = D.scrollingElement || D.documentElement;
    if (canScroll(root) && viewOf(root).getComputedStyle(root).overflowY !== 'hidden') return root;
    let best = null;
    let area = 0;
    const look = (doc) => {
      for (const n of doc.querySelectorAll('*')) {
        if (n.shadowRoot) look(n.shadowRoot);
        if (n.tagName === 'IFRAME') {
          let inner = null;
          try { inner = n.contentDocument; } catch (_) { /* another site */ }
          if (inner) { const s = inner.scrollingElement; const r = n.getBoundingClientRect(); if (s && canScroll(s) && r.width * r.height > area) { best = s; area = r.width * r.height; } look(inner); }
        }
        if (n.scrollHeight - n.clientHeight < 8 || n.clientHeight < 80) continue;
        const size = n.clientWidth * n.clientHeight;
        if (size > area && canScroll(n)) { best = n; area = size; }
      }
    };
    look(D);
    return best;
  }

  // ---------- commands ----------

  switch (cmd) {
    case 'read':
      return answer(read(!!a.elements));
    case 'has': {
      const t = squash(read(false).text).toLowerCase();
      return answer({ has: t.includes(squash(a.text).toLowerCase()) });
    }
    case 'point': {
      const t = target();
      if (!t.el) return answer(t);
      const m = t.x === undefined ? show(t.el) : t;
      cursor(m.x, m.y);
      return answer({ ok: true });
    }
    case 'click': {
      const t = target();
      if (!t.el) return answer(t);
      const el = t.el;
      if (el.tagName === 'INPUT' && el.type === 'file') return answer({ error: 'That takes files: use browser_upload with its number.' });
      if (el.disabled) return answer({ error: 'That is disabled right now.' });
      const m = t.x === undefined ? show(el) : t;
      press(m.x, m.y);
      const top = at(m.x, m.y);
      const covered = t.x === undefined && top && top !== el && !el.contains(top) && !top.contains(el) && !(top.getRootNode().host && el.contains(top.getRootNode().host));
      const what = squash(describe(el, null)).slice(0, 120);
      const over = covered ? squash(describe(top, null)).slice(0, 80) : '';
      const ed = editorOf(el);
      S.last = el;
      if (ed) ed.focus();
      else if (t.x !== undefined) { const f = middle(el); const r = el.getBoundingClientRect(); mouse(el, r.left + r.width / 2 + (t.x - f.x), r.top + r.height / 2 + (t.y - f.y), a.double); } else mouse(el, undefined, undefined, a.double);
      return answer({ ok: true, say: 'Clicked ' + what + '.' + (over ? ' Something was in front of it (' + over + '): if nothing happened, close that first.' : '') });
    }
    case 'type': {
      const t = target();
      if (!t.el) return answer(t);
      let el = t.el;
      const text = String(a.text === undefined ? '' : a.text);
      const m = t.x === undefined ? show(el) : t;
      press(m.x, m.y);
      const ed = editorOf(el);
      if (!ed && !el.matches('input,textarea,select') && !el.isContentEditable) {
        const inner = el.querySelector('input:not([type=hidden]),textarea,[contenteditable=true],[contenteditable=""]');
        if (inner) el = inner;
        else return answer({ error: 'Nothing can be typed there. Pick a field from the last snapshot.' });
      }
      if (!ed && secret(el)) return answer({ error: REFUSED });
      S.last = el;
      if (ed) {
        ed.focus();
        if (ed.set) ed.set(a.append ? ed.get() + text : text);
        else if (ed.box) { S.last = ed.box; if (ed.box.isContentEditable) writeEditable(ed.box, text, a.append); else { ed.box.focus(); if (!a.append) native(ed.box, { key: 'a', ctrlKey: true }); insert(ed.box, text); } } else return answer({ error: 'This editor can’t be written from here.' });
      } else if (el.tagName === 'SELECT') {
        const want = squash(text).toLowerCase();
        const o = [...el.options].find((p) => squash(p.label).toLowerCase() === want || p.value.toLowerCase() === want) || [...el.options].find((p) => squash(p.label).toLowerCase().includes(want));
        if (!o) return answer({ error: 'No such option. It has: ' + [...el.options].slice(0, 40).map((p) => squash(p.label)).join(' | ') });
        el.value = o.value;
        o.selected = true;
        fire(el);
        return answer({ ok: true, say: 'Chose "' + squash(o.label) + '".' });
      } else if (el.tagName === 'INPUT' && /^(checkbox|radio|submit|button|file|image|reset)$/.test(el.type)) {
        return answer({ error: 'That is not a text field: use browser_click.' });
      } else if (el.isContentEditable) {
        writeEditable(el, text, a.append);
      } else {
        el.focus();
        writeInto(el, text, a.append);
      }
      if (a.submit) strike(el, { key: 'Enter', ctrlKey: false, shiftKey: false, altKey: false, metaKey: false });
      return answer({ ok: true, say: a.submit ? 'Typed and pressed Enter.' : 'Typed.' });
    }
    case 'press': {
      const k = combo(String(a.key || ''));
      if (!k) return answer({ error: 'Unknown key. Use names like Enter, Escape, Tab, ArrowDown, PageDown, a, or Shift+Enter and Control+a.' });
      let el;
      if (a.index !== undefined && a.index !== null) {
        const t = target();
        if (!t.el) return answer(t);
        const m = show(t.el);
        cursor(m.x, m.y);
        const ed = editorOf(t.el);
        if (ed) { ed.focus(); el = focused().el || t.el; } else { if (t.el.focus) t.el.focus({ preventScroll: true }); el = t.el; }
        S.last = el;
      } else {
        const f = focused();
        if (f.elsewhere || (f.none && !a.force)) return answer({ missing: true });
        el = f.el;
      }
      if (secret(el) && (k.key.length === 1 || /^(Backspace|Delete)$/.test(k.key))) return answer({ error: REFUSED });
      const times = Math.min(Math.max(a.times | 0, 1), 50);
      for (let i = 0; i < times && el.isConnected; i++) { strike(el, k); el = focused().el || el; }
      return answer({ ok: true, say: 'Pressed ' + a.key + (times > 1 ? ' ' + times + ' times' : '') + '.' });
    }
    case 'scroll': {
      let box;
      if (a.index !== undefined && a.index !== null) {
        const t = target();
        if (!t.el) return answer(t);
        if (!a.to && !a.direction) { const m = show(t.el); cursor(m.x, m.y); return answer({ ok: true, say: 'Element ' + a.index + ' is in view.' }); }
        box = scrollable(t.el);
      } else {
        box = mainScroller();
        if (!box) return answer(a.force ? { ok: true, say: 'This page doesn’t scroll: all of it is on screen.' } : { missing: true });
      }
      const page = Math.min(box.clientHeight, W.innerHeight) * 0.85 * Math.min(Math.max(+a.pages || 1, 0.1), 20);
      const before = box.scrollTop;
      if (a.to === 'top') box.scrollTo({ top: 0, behavior: 'instant' });
      else if (a.to === 'bottom') box.scrollTo({ top: box.scrollHeight, behavior: 'instant' });
      else box.scrollBy({ top: a.direction === 'up' ? -page : page, behavior: 'instant' });
      const left = Math.max(0, Math.round(box.scrollHeight - box.scrollTop - box.clientHeight));
      const pct = Math.round((box.scrollTop / Math.max(1, box.scrollHeight - box.clientHeight)) * 100);
      const where = left < 4 ? 'at the end' : box.scrollTop < 4 ? 'at the start' : pct + '% of the way down';
      return answer({ ok: true, say: (Math.abs(box.scrollTop - before) < 1 ? 'It did not move: ' : 'Scrolled: ') + where + '.' });
    }

    // ---------- private fields ----------

    case 'where': {
      if (a.index !== undefined && a.index !== null) { const t = target(); if (!t.el) return answer(t); }
      return answer({ origin: location.origin });
    }
    case 'fields': {
      const fields = [];
      for (const i of a.fields) {
        const el = S.els[i - S.base];
        if (!el || i < S.base) return answer(fields.length ? { error: 'Those fields are not in the same form: ask for them one at a time.' } : { missing: true });
        if (!el.isConnected) return answer({ error: 'Element ' + i + ' is no longer on the page. Take a new snapshot.' });
        if (el.tagName !== 'INPUT' || !TEXTUAL.test(el.type)) return answer({ error: 'Element ' + i + ' is not a text field: ' + squash(describe(el, null)).slice(0, 80) });
        if (el.disabled || el.readOnly) return answer({ error: 'Element ' + i + ' can’t be written right now.' });
        fields.push({ index: i, label: nameOf(el).slice(0, 60) || (el.type === 'text' ? 'Field ' + i : el.type), secret: secret(el), sig: sigOf(el) });
      }
      return answer({ origin: location.origin, fields });
    }
    case 'fill': {
      if (location.origin !== a.form.origin) return answer({ missing: true });
      const taken = [];
      for (const f of a.form.fields) {
        let el = S.els[f.index - S.base];
        if (!el || !el.isConnected || el.tagName !== 'INPUT' || !TEXTUAL.test(el.type) || sigOf(el) !== f.sig) {
          el = deep('input').find((e) => TEXTUAL.test(e.type) && !taken.includes(e) && sigOf(e) === f.sig && e.getClientRects().length);
        }
        if (!el || el.disabled || el.readOnly) return answer({ gone: true });
        taken.push(el);
      }
      taken.forEach((el, i) => {
        S.priv.add(el);
        el.focus({ preventScroll: true });
        writeInto(el, a.values[i], false);
        S.last = el;
      });
      return answer({ ok: true });
    }

    // Before a picture is taken, the app says which of these texts show something private: the page
    // is never told what it is.
    case 'texts': {
      const nodes = [];
      const texts = [];
      const look = (root) => {
        const walk = root.ownerDocument || root;
        const it = walk.createTreeWalker(root, 5);
        for (let n = it.currentNode; n && nodes.length < 60000; n = it.nextNode()) {
          if (n.nodeType === 3) { if (n.data.trim() && !(n.parentElement && SKIP.test(n.parentElement.tagName))) { nodes.push(n); texts.push(n.data); } continue; }
          if (n.nodeType !== 1) continue;
          if (n.shadowRoot) look(n.shadowRoot);
          if ((n.tagName === 'INPUT' || n.tagName === 'TEXTAREA') && n.type !== 'hidden') { nodes.push(n); texts.push(secret(n) ? null : n.value || n.placeholder || ''); }
          if (n.tagName === 'IFRAME' || n.tagName === 'FRAME') {
            let inner = null;
            try { inner = n.contentDocument; } catch (_) { /* another site */ }
            if (inner && inner.body) look(inner.body);
            else if (a.frames) { nodes.push(n); texts.push(null); }
          }
        }
      };
      if (D.body) look(D.body);
      S.veil = { nodes, undo: [] };
      return answer({ texts });
    }
    case 'veil': {
      if (!S.veil) return answer({ ok: true });
      for (const i of a.hide) {
        const n = S.veil.nodes[i];
        const el = n && (n.nodeType === 3 ? n.parentElement || n.getRootNode().host : n);
        if (!el) continue;
        const frame = /^I?FRAME$/.test(el.tagName);
        const was = el.getAttribute('style');
        S.veil.undo.push(() => { if (was === null) el.removeAttribute('style'); else el.setAttribute('style', was); });
        const set = (k, v) => el.style.setProperty(k, v, 'important');
        set('transition', 'none');
        if (frame) set('visibility', 'hidden');
        else { set('color', 'transparent'); set('-webkit-text-fill-color', 'transparent'); set('text-shadow', 'none'); set('background-image', 'none'); }
      }
      return answer({ ok: true });
    }
    case 'unveil': {
      if (S.veil) for (const f of S.veil.undo.reverse()) f();
      S.veil = null;
      return answer({ ok: true });
    }

    // ---------- files ----------

    /** Finds what takes the files: a file field, or the page's own button (what it opens is caught
     * in 'attach', a moment later). */
    case 'pick': {
      if (a.origin && location.origin !== a.origin) return answer({ missing: true });
      const isFile = (e) => !!e && e.tagName === 'INPUT' && e.type === 'file';
      let el;
      if (a.index === undefined || a.index === null) {
        const all = deep('input[type=file]').filter((e) => !e.disabled);
        if (!all.length) return answer(a.force ? { error: 'This page has no field for files. Pass the number of the button or area that takes them.' } : { missing: true });
        if (all.length > 1) return answer({ error: 'This page takes files in ' + all.length + ' places: take a snapshot and pass `index`.' });
        el = all[0];
      } else {
        const t = target();
        if (!t.el) return answer(t);
        el = t.el;
        if (!isFile(el)) {
          const inside = (el.control && isFile(el.control) && el.control) || (el.closest('label') && isFile(el.closest('label').control) && el.closest('label').control) || [...el.querySelectorAll('input[type=file]')].pop();
          if (inside) el = inside;
        }
        const m = show(isFile(el) && !el.getClientRects().length ? t.el : el);
        press(m.x, m.y);
      }
      S.files = [];
      S.pick = { el, input: isFile(el) ? el : null, undo: [] };
      if (!S.pick.input) {
        const pick = S.pick;
        for (const w of new Set([W, viewOf(el)])) {
          const proto = w.HTMLInputElement.prototype;
          for (const k of ['click', 'showPicker']) {
            const real = proto[k];
            const own = Object.getOwnPropertyDescriptor(proto, k);
            if (typeof real !== 'function') continue;
            Object.defineProperty(proto, k, { configurable: true, writable: true, value: function () { if (isFile(this)) pick.input = this; else return real.apply(this, arguments); } });
            pick.undo.push(() => { if (own) Object.defineProperty(proto, k, own); else delete proto[k]; });
          }
        }
        mouse(el);
      }
      return answer({ ok: true, wait: !S.pick.input });
    }
    case 'chunk': {
      if (!S.pick) return answer({ missing: true });
      const raw = atob(a.data);
      const bytes = new Uint8Array(raw.length);
      for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
      (S.files[a.file] = S.files[a.file] || []).push(bytes);
      return answer({ ok: true });
    }
    case 'attach': {
      const pick = S.pick;
      if (!pick) return answer({ missing: true });
      S.pick = null;
      pick.undo.forEach((f) => f());
      if (a.cancel) { S.files = []; return answer({ ok: true }); }
      const el = pick.input || pick.el;
      const w = viewOf(el);
      const dt = new w.DataTransfer();
      a.files.forEach((f, i) => dt.items.add(new w.File(S.files[i] || [], f.name, { type: f.mime })));
      S.files = [];
      const names = a.files.map((f) => f.name).join(', ');
      if (pick.input) {
        if (a.files.length > 1 && !el.multiple) return answer({ error: 'That place takes one file at a time.' });
        const takes = squash(el.accept).toLowerCase().split(/\s*,\s*/).filter(Boolean);
        const bad = a.files.filter((f) => takes.length && !takes.some((k) => k === '*/*' || k === '*' || (k[0] === '.' ? f.name.toLowerCase().endsWith(k) : k.endsWith('/*') ? f.mime.startsWith(k.slice(0, -1)) : f.mime === k)));
        if (bad.length) return answer({ error: 'The page doesn’t take ' + bad.map((f) => f.name).join(', ') + ' there: only ' + takes.join(', ') + '.' });
        el.files = dt.files;
        fire(el);
        return answer({ ok: true, say: 'Gave the page ' + names + '.' });
      }
      const m = middle(el);
      const send = (type) => el.dispatchEvent(new w.DragEvent(type, { bubbles: true, cancelable: true, composed: true, dataTransfer: dt, clientX: m.x, clientY: m.y }));
      send('dragenter');
      const took = !send('dragover');
      const dropped = !send('drop');
      if (!took && !dropped) return answer({ error: 'Nothing there asked for a file. If it opened a menu, take a snapshot and choose the option for files; otherwise the user can add it in the pane.' });
      return answer({ ok: true, say: 'Dropped ' + names + ' there.' });
    }
    default:
      return answer({ error: 'unknown command' });
  }
})
