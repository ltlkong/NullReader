// The engines' probe of a live page: run in the engine's isolated world of
// each document of the main frame (never in the page's own world, never in
// a frame of it), it measures what the page's main thread does and shows,
// and answers `__nrProbe.next(v)` with a reading once anything it measures
// moved past version `v`. Nothing here is a clock: a reading is due when
// the page does something (new content, a loader going, the main thread
// idle after work, the document parsed or loaded).
//
// What the page does is marked by one clock, the page's `performance.now()`,
// at the moment the probe hears of it (a change of its DOM, its parse, an
// entry the browser tells of its work), so a reading's times since a mark
// are never negative. The main thread's work it marks is the page's parse
// and its long animation frames; an end of a request of the page's
// activity is work too, which its engine marks (`Activity`): a request
// that is none (a pixel, a prefetch, a font) is no work.
//
// The main thread is idle once the tasks queued ahead ran and, when the
// page did something since it was last idle, once the browser's idle time
// follows that: a browser runs idle callbacks after the frame that draws
// what was done, the page's own callbacks of that frame included (its
// animation frames, its intersection and resize observers). A page that
// did nothing since it was last idle has nothing to draw, and is idle as
// soon as its queued tasks ran: no frame is waited for (a headed browser's
// next frame can come hundreds of milliseconds late).
//
// What it counts as shown, as a loader and as the page's frame are the
// judge's seed's (`probe.yaml`), given as `P` (`probe.rs` writes the call).
//
// A reading's new content is what the page's Markdown writes that the page
// did not show before (2026-12-08: readiness measures what is
// delivered): each text it adds, digits and all; each image by every
// attribute the Markdown reads its address from (`doc_markdown`'s own
// lists, given as `WRITTEN`) and by its alternative text; each link by its
// address, its label being its text. An address is read as written. The
// text a text node or an image's alternative text changes to (a counter
// ticking, a clock) is read with its digits as one, so its ticks are not
// new; a node whose text or children, or an image or a link whose address,
// is put in place `rewrites_animated` times is an animation, not content.
//
// It also tells the walk (`nr_scraper::actions::Walk`, through the engine's sight,
// `sight.rs`) where the window and the loaders stand (`sight()`), and is
// told which loaders the walk brought back (`broughtBack()`): its readings
// count the loaders in the view that were (`brought_back`).
//
// It is told what the page's refused requests left standing on it
// (`leave()`, the interception's `leaves`: CSS selectors), before each
// call once there is any: an element one matches, or one inside it, is
// no loader, for its readings and the walk alike (nothing comes to fill
// it).
//
// On a renderer's page (`RENDERED`, the light engine's) every change of
// the DOM is a reading due, and the probe tells, in order, of the page's
// script elements with an address: each as added, then as run once it
// fired `load` or `error` (heard on the element itself: a renderer may not
// carry either past it), from the `taken`-th on (`next`'s third argument,
// how many the engine has read).
//
// Five patches, each for a renderer's own gap or fault, named where they
// stand: a renderer that is no browser lacks some of the browser APIs the
// probe reads (`requestIdleCallback`, `PerformanceObserver`,
// `checkVisibility`), and the probe then reads the page as the patch says;
// one drops the task the probe posts (`scheduler.postTask`), so every
// renderer's page posts it otherwise, whatever the renderer offers; and
// on the page of a renderer that gives the elements of a shadow tree the
// document's style rules (`UNSCOPED`, as its adaptor says:
// `RenderTool::scopes_styles`), what it hides is read as a browser draws
// it (`drawn`). A browser has all four APIs and takes none of the
// patches. `WRITTEN` says what the page's Markdown writes of an image.
((P, RENDERED, WRITTEN, UNSCOPED) => {
  if (window !== window.top || globalThis.__nrProbe) return;

  const SHOWN_COUNTED = P.shown_counted;
  const LOADER_TEXT = P.loader_text_max;
  const REWRITES_ANIMATED = P.rewrites_animated;
  // The attributes the Markdown reads an image's address from.
  const IMAGE_ADDRESSES = WRITTEN.image_addresses;
  const SEEN_AT_MOST = 50000;
  // How many of the last texts the page shows its content's lower edge is
  // read from (the walk's loaders below): a footer holds dozens, a bar
  // fixed to the window a few.
  const CONTENT_END_TEXTS = 50;
  const DECLARED = P.declared_loaders;
  const NAMED = new RegExp(P.loaders.named, 'i');
  const CONTROLS = P.loaders.controls;
  const FRAME = P.frame;
  const UNSHOWN = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'svg', 'TITLE']);

  let version = 0;
  let dom = 0;
  let pieces = 0;
  const seen = new Set();
  const rewrites = new WeakMap();
  let lastWork = null;
  let busySince = null;
  let idleArmed = false;
  // What the page did (mutations, work, its load), counted; `settled`: the
  // count its last idle moment followed.
  let changes = 0;
  let settled = 0;
  let waiters = [];
  let flushing = false;
  // What a renderer's page tells: its script elements, `['added',
  // address]` and `['ran', address]`.
  const toldItems = [];
  const toldScripts = new WeakSet();

  const now = () => performance.now();

  function bump() {
    version += 1;
    if (waiters.length && !flushing) {
      flushing = true;
      setTimeout(flush, 0);
    }
  }

  function flush() {
    flushing = false;
    const due = waiters.filter((w) => version > w.v);
    if (!due.length) return;
    waiters = waiters.filter((w) => version <= w.v);
    const r = read();
    for (const w of due) w.resolve(told(r, w.taken));
  }

  // A reading with what a renderer's page told from the `taken`-th on.
  function told(r, taken) {
    return RENDERED ? { ...r, told: toldItems.slice(taken || 0) } : r;
  }

  // A script element with an address, once: told as added, and as run
  // when it fires.
  function script(e) {
    if (!e.src || toldScripts.has(e)) return;
    toldScripts.add(e);
    const address = e.src;
    toldItems.push(['added', address]);
    const ran = () => {
      e.removeEventListener('load', ran);
      e.removeEventListener('error', ran);
      toldItems.push(['ran', address]);
      bump();
    };
    e.addEventListener('load', ran);
    e.addEventListener('error', ran);
  }

  function scriptsIn(node) {
    if (node.nodeType !== 1) return;
    if (node.localName === 'script') script(node);
    else if (node.firstElementChild) for (const e of node.getElementsByTagName('script')) script(e);
  }

  // `then` once the main thread ran the tasks queued ahead of it: a task
  // of the lowest priority (`scheduler.postTask`). A patch for a
  // renderer's page, whatever the renderer offers: a task posted behind
  // them by message. A renderer may have `scheduler.postTask` and still
  // drop a task posted from an isolated world, as the probe's is: bound to
  // the isolated world's realm, it is retired unrun when it comes due, its
  // promise never settled (measured 2026-12-07; `readiness.md` names it).
  function afterTasks(then) {
    if (!RENDERED) {
      scheduler.postTask(then, { priority: 'background' });
      return;
    }
    const channel = new MessageChannel();
    channel.port1.onmessage = () => {
      channel.port1.close();
      then();
    };
    channel.port2.postMessage(null);
  }

  // `then` at the main thread's next idle moment (above). A patch for a
  // renderer that lacks `requestIdleCallback`: idle as soon as the queued
  // tasks ran, as a page that did nothing since it was last idle is.
  function atIdle(then) {
    afterTasks(() => {
      const seen = changes;
      if (seen === settled || typeof requestIdleCallback !== 'function') {
        settled = seen;
        then();
        return;
      }
      requestIdleCallback(() => {
        settled = Math.max(settled, seen);
        then();
      });
    });
  }

  function idle() {
    idleArmed = false;
    if (busySince !== null) {
      busySince = null;
      bump();
    }
  }

  function armIdle() {
    if (idleArmed) return;
    idleArmed = true;
    atIdle(idle);
  }

  // The main thread did work: the document, a long frame of the page's
  // scripts. Marked now, as the probe hears of it.
  function work() {
    const at = now();
    changes += 1;
    lastWork = at;
    if (busySince === null) busySince = at;
    armIdle();
  }

  // A piece of content the page shows, by `key`: new content when the
  // document did not show it before.
  function seenFirst(key) {
    if (seen.has(key)) return;
    if (seen.size < SEEN_AT_MOST) seen.add(key);
    pieces += 1;
  }

  // A text the page shows, its spaces collapsed. One a text changed to in
  // place (`inPlace`: a counter ticking, a clock) is read with its digits
  // as one, so its ticks are not new; one added is read digits and all,
  // as the Markdown writes it (a list's next rows may differ in them
  // alone: dates, prices, numbered episodes).
  function piece(text, inPlace) {
    let t = text.replace(/\s+/g, ' ').trim();
    if (!t) return;
    if (inPlace) t = t.replace(/[0-9]+/g, '0');
    seenFirst(t);
  }

  // An address `of` an image or a link, as written: digits and all.
  function address(of, value) {
    const v = value && value.trim();
    if (v) seenFirst(of + ' ' + v);
  }

  // What the Markdown writes of an element besides its text: an image by
  // each address it reads it from and by its alternative text, a link by
  // its address. `inPlace`: its alternative text changed in place.
  function written(e, inPlace) {
    if (e.tagName === 'IMG') {
      for (const name of IMAGE_ADDRESSES) address('img', e.getAttribute(name));
      const alt = e.getAttribute('alt');
      if (alt) piece(alt, inPlace);
    } else if (e.tagName === 'A') {
      address('a', e.getAttribute('href'));
    }
  }

  // Whether the attribute `name` of `e` is one the Markdown writes it by.
  function writes(e, name) {
    if (e.tagName === 'IMG') return name === 'alt' || IMAGE_ADDRESSES.includes(name);
    return e.tagName === 'A' && name === 'href';
  }

  function shownParent(node) {
    for (let e = node.parentElement; e; e = e.parentElement) {
      if (UNSHOWN.has(e.tagName)) return false;
    }
    return true;
  }

  // What a node the page added brings: its texts, and what the Markdown
  // writes of its elements.
  function collect(node) {
    if (node.nodeType === 3) {
      if (shownParent(node)) piece(node.data, false);
      return;
    }
    if (node.nodeType !== 1 || UNSHOWN.has(node.tagName)) return;
    written(node, false);
    const walker = document.createTreeWalker(node, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
      acceptNode: (n) =>
        n.nodeType === 1 && UNSHOWN.has(n.tagName) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
    });
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      if (n.nodeType === 3) piece(n.data, false);
      else written(n, false);
    }
  }

  function rewritten(node) {
    const n = (rewrites.get(node) || 0) + 1;
    rewrites.set(node, n);
    return n >= REWRITES_ANIMATED;
  }

  const observer = new MutationObserver((records) => {
    dom += 1;
    changes += 1;
    const before = pieces;
    let moved = false;
    // The images and links whose address or alternative text changed, each
    // read once a change.
    const rewrote = new Set();
    for (const r of records) {
      if (r.type === 'childList') {
        if (RENDERED) for (const n of r.addedNodes) scriptsIn(n);
        if (r.removedNodes.length) moved = true;
        // Text put in place of a node's text again and again is an
        // animation, not content.
        if (r.target.nodeType === 1 && r.addedNodes.length && r.removedNodes.length && rewritten(r.target)) continue;
        for (const n of r.addedNodes) collect(n);
      } else if (r.type === 'characterData') {
        if (!rewritten(r.target) && shownParent(r.target)) piece(r.target.data, true);
      } else {
        moved = true;
        if (writes(r.target, r.attributeName)) rewrote.add(r.target);
      }
    }
    // An image or a link whose address is put in place again and again (a
    // slideshow, a picture refreshed) is an animation, not content.
    for (const e of rewrote) if (!rewritten(e)) written(e, true);
    if (pieces !== before) {
      // Read again once the main thread is idle: what came may be all.
      armIdle();
      if (busySince === null) busySince = now();
    }
    if (RENDERED || pieces !== before || moved) bump();
  });
  observer.observe(document, {
    subtree: true,
    childList: true,
    characterData: true,
    attributes: true,
    attributeFilter: [
      ...new Set(['class', 'id', 'hidden', 'aria-busy', 'aria-valuenow', 'value', 'role', 'href', 'alt', ...IMAGE_ADDRESSES]),
    ],
  });

  // The page's work the browser tells of as entries (its long animation
  // frames), marked as each callback is heard, never at a time an entry
  // carries: an entry is told after the work it times, and a renderer may
  // time it on another clock (Lightpanda times the end of a request that
  // waited for a connection to its host later again by its wait, in the
  // future). A patch for a renderer that lacks `PerformanceObserver`, or
  // the entry type: its work is timed by the changes and the document's
  // events alone.
  if (
    typeof PerformanceObserver === 'function' &&
    (PerformanceObserver.supportedEntryTypes || []).includes('long-animation-frame')
  ) {
    try {
      new PerformanceObserver(work).observe({ type: 'long-animation-frame', buffered: true });
    } catch (_) {}
  }

  document.addEventListener('DOMContentLoaded', () => {
    work();
    bump();
  });
  window.addEventListener('load', () => {
    changes += 1;
    bump();
  });

  // Whether the browser draws `e` (visible, not transparent). A patch for
  // a renderer that lacks `checkVisibility` (it lays nothing out): every
  // element is shown. On the page of a renderer that gives a shadow tree's
  // elements the document's style rules, as a browser draws it (`drawn`).
  function shownBox(e) {
    if (typeof e.checkVisibility !== 'function') return true;
    if (UNSCOPED) return drawn(e);
    return e.checkVisibility({ visibilityProperty: true, opacityProperty: true });
  }

  // A patch for a renderer that gives the elements of a shadow tree the
  // document's style rules, where a browser gives each tree its own alone
  // (Lightpanda 1.0.7: reddit's `:not(:defined) { visibility: hidden }`
  // hid an undefined wrapper in its app's shadow tree, and with it all the
  // page slotted into it; `readiness.md` names it). What the renderer
  // hides of `e` is read as a browser draws it:
  //
  // - a value hiding it that starts on it (its display; its visibility
  //   where its flat-tree parent's is not hidden; its opacity where its
  //   parent is opaque) stands, but one the document's rules gave an
  //   element of a shadow tree and its own styles do not (`leaked`);
  // - what it has from its flat-tree ancestors is as its parent is drawn;
  // - under a parent drawn, a value its own styles give it hides it
  //   (`own`): what the renderer reads of it there is its parent's.
  //
  // An element neither of a shadow tree nor slotted, nor under one that
  // is, is read as the renderer reads it. Each element is read once a
  // reading.
  function drawn(e) {
    const known = styles().drawn;
    let is = known.get(e);
    if (is === undefined) {
      is = e.checkVisibility({ visibilityProperty: true, opacityProperty: true }) || (shadowed(e) && drawnHidden(e));
      known.set(e, is);
    }
    return is;
  }

  // `e`, which the renderer hides, as a browser draws it (`drawn`).
  function drawnHidden(e) {
    const parent = flatParent(e);
    if (parent === null) return false;
    const style = getComputedStyle(e);
    const invisible = HIDES.visibility(style.visibility);
    const parentInvisible = HIDES.visibility(getComputedStyle(parent).visibility);
    const rendered = e.checkVisibility();
    // Its own opacity is read where it is rendered and its parent opaque.
    const opacityRead = rendered && parent.checkVisibility({ opacityProperty: true });
    if (HIDES.display(style.display)) {
      if (!leaked(e, 'display')) return false;
    } else if (!rendered && style.display !== 'contents' && parent.checkVisibility()) {
      // Not rendered by a style of its own, its parent rendered: a host's
      // child that no slot holds.
      return false;
    }
    if (invisible && !parentInvisible && !leaked(e, 'visibility')) return false;
    if (opacityRead && !e.checkVisibility({ opacityProperty: true }) && !leaked(e, 'opacity')) return false;
    if (!drawn(parent)) return false;
    if (invisible && parentInvisible && own(e, 'visibility')) return false;
    return opacityRead || !own(e, 'opacity');
  }

  // The values that hide an element, by property: not rendered,
  // invisible, transparent.
  const HIDES = {
    display: (v) => v === 'none',
    visibility: (v) => v === 'hidden' || v === 'collapse',
    opacity: (v) => v !== '' && Number.parseFloat(v) === 0,
  };

  // What one reading found of the page's styles, kept for it alone (a
  // reading is made at once, in one task): whether each element is drawn
  // and under a shadow tree, each tree's style sheets and the elements its
  // own rules hide, and each sheet's rules that hide.
  let stylesRead = null;
  function styles() {
    if (stylesRead === null) {
      stylesRead = { drawn: new Map(), shadowed: new Map(), sheets: new Map(), given: new Map(), rules: new Map() };
      queueMicrotask(() => {
        stylesRead = null;
      });
    }
    return stylesRead;
  }

  // Whether `e` is of a shadow tree or slotted, or under one that is.
  function shadowed(e) {
    const known = styles().shadowed;
    let is = known.get(e);
    if (is === undefined) {
      const parent = e.parentElement;
      is = !!e.assignedSlot || (parent ? shadowed(parent) : !!(e.parentNode && e.parentNode.host));
      known.set(e, is);
    }
    return is;
  }

  // `e`'s parent in the flat tree: the slot it is assigned to, else its
  // parent, else the host of the shadow root it is in.
  function flatParent(e) {
    if (e.assignedSlot) return e.assignedSlot;
    if (e.parentElement) return e.parentElement;
    const node = e.parentNode;
    return node && node.host ? node.host : null;
  }

  // Whether the value hiding `e` by `property` is the document's rules'
  // given to an element of a shadow tree: one of them gives it, and none
  // of its own styles does.
  function leaked(e, property) {
    return e.getRootNode() !== document && gives(document, 'own', e, property, false) && !own(e, property);
  }

  // Whether `e`'s own styles give it a value hiding it by `property`: its
  // style attribute, its tree's rules, its shadow root's rules for its
  // host, and the rules for what is slotted of the tree it is slotted
  // into. A rule the probe cannot test on it gives it.
  function own(e, property) {
    if (e.style && HIDES[property](e.style.getPropertyValue(property))) return true;
    const given = givenIn(e.getRootNode(), property);
    if (given === null || given.has(e)) return true;
    if (e.shadowRoot && gives(e.shadowRoot, 'host', e, property, true)) return true;
    return !!e.assignedSlot && gives(e.assignedSlot.getRootNode(), 'slotted', e, property, true);
  }

  // The elements of a tree (`root`: the document or a shadow root) its
  // own rules give a value hiding them by `property`, found once a
  // reading; `null` when one of those rules the probe cannot test.
  function givenIn(root, property) {
    const known = styles().given;
    let byProperty = known.get(root);
    if (byProperty === undefined) {
      byProperty = {};
      known.set(root, byProperty);
    }
    if (!(property in byProperty)) byProperty[property] = findGiven(root, property);
    return byProperty[property];
  }

  function findGiven(root, property) {
    const given = new Set();
    for (const sheet of sheetsOf(root)) {
      for (const [aimed, selector] of hidingRules(sheet)[property]) {
        if (aimed !== 'own') continue;
        if (selector === null) return null;
        try {
          for (const e of root.querySelectorAll(selector)) given.add(e);
        } catch (_) {
          return null;
        }
      }
    }
    return given;
  }

  // Whether a rule of the style sheets of `root` (the document or a shadow
  // root) aimed at `e` as `aim` (`aimOf`) gives it a value hiding it by
  // `property`; one the probe cannot test on it gives `unsure`.
  function gives(root, aim, e, property, unsure) {
    for (const sheet of sheetsOf(root)) {
      for (const [aimed, selector] of hidingRules(sheet)[property]) {
        if (aimed !== aim) continue;
        if (selector === null) {
          if (unsure) return true;
          continue;
        }
        try {
          if (selector === '' || e.matches(selector)) return true;
        } catch (_) {
          if (unsure) return true;
        }
      }
    }
    return false;
  }

  // A tree's style sheets: the document's (a renderer may list a shadow
  // root's style elements' among them, as Lightpanda does), or a shadow
  // root's style elements' and those it adopted.
  function sheetsOf(root) {
    const known = styles().sheets;
    let sheets = known.get(root);
    if (sheets === undefined) {
      const listed =
        root === document
          ? [...document.styleSheets].filter((s) => !s.ownerNode || s.ownerNode.getRootNode() === document)
          : [...root.querySelectorAll('style, link[rel~="stylesheet" i]')].map((e) => e.sheet).filter(Boolean);
      sheets = listed.concat([...(root.adoptedStyleSheets || [])]).filter((s) => !s.disabled);
      known.set(root, sheets);
    }
    return sheets;
  }

  // A sheet's rules that hide, by property, each complex selector of them
  // as its aim (`aimOf`). The rules it lists at its top alone: a renderer
  // may list none inside a grouping rule (Lightpanda lists an `@media`,
  // `@supports` or `@layer` rule with none).
  function hidingRules(sheet) {
    const known = styles().rules;
    let rules = known.get(sheet);
    if (rules === undefined) {
      rules = { display: [], visibility: [], opacity: [] };
      let listed = [];
      try {
        listed = sheet.cssRules;
      } catch (_) {}
      for (const rule of listed) {
        if (!rule.style || typeof rule.selectorText !== 'string') continue;
        for (const property in rules) {
          if (!HIDES[property](rule.style.getPropertyValue(property))) continue;
          for (const complex of complexSelectors(rule.selectorText)) rules[property].push(aimOf(complex));
        }
      }
      known.set(sheet, rules);
    }
    return rules;
  }

  // A selector list's complex selectors, each as written and plain (its
  // escapes and the text of its strings blanked out, as long): split at
  // its commas outside parentheses, brackets and strings.
  function complexSelectors(list) {
    const out = [];
    let plain = '';
    let depth = 0;
    let quote = '';
    let from = 0;
    for (let i = 0; i < list.length; i += 1) {
      let c = list[i];
      if (c === '\\') {
        c = i + 1 < list.length ? '__' : '_';
        i += 1;
      } else if (quote) {
        if (c === quote) quote = '';
        else c = '_';
      } else if (c === '"' || c === "'") {
        quote = c;
      } else if (c === '(' || c === '[') {
        depth += 1;
      } else if (c === ')' || c === ']') {
        depth -= 1;
      } else if (c === ',' && depth === 0) {
        out.push(trimmed(list.slice(from, i), plain));
        plain = '';
        from = i + 1;
        continue;
      }
      plain += c;
    }
    out.push(trimmed(list.slice(from), plain));
    return out;
  }

  // A complex selector and its plain text, both without the white space
  // around it.
  function trimmed(text, plain) {
    const start = plain.length - plain.trimStart().length;
    const end = plain.trimEnd().length;
    return [text.slice(start, end), plain.slice(start, end)];
  }

  // What a complex selector of a tree's sheet is aimed at, and what its
  // target must match: `['host', S]` for `:host(S)` (`''` for `:host`),
  // `['slotted', S]` for `::slotted(S)`, `['own', the selector]` for an
  // element of the tree, `['none', null]` for a pseudo-element (or a
  // part of another tree, `::part()`). `null` for what the probe cannot
  // test: `:host-context()`, `:host` before a combinator, `::slotted()`
  // after another compound.
  function aimOf([text, plain]) {
    if (/::(?!slotted\()|:(?:before|after|first-line|first-letter)$/i.test(plain)) return ['none', null];
    if (plain === ':host') return ['host', ''];
    if (plain.startsWith(':host(') && closing(plain, 5) === plain.length - 1) return ['host', text.slice(6, -1)];
    if (plain.startsWith(':host-context(') && closing(plain, 13) === plain.length - 1) return ['host', null];
    const slotted = plain.indexOf('::slotted(');
    if (slotted !== -1) {
      return ['slotted', slotted === 0 && closing(plain, 9) === plain.length - 1 ? text.slice(10, -1) : null];
    }
    return ['own', plain.includes(':host') ? null : text];
  }

  // Where the parenthesis opened at `at` in `plain` closes, or -1.
  function closing(plain, at) {
    let depth = 0;
    for (let i = at; i < plain.length; i += 1) {
      if (plain[i] === '(') depth += 1;
      else if (plain[i] === ')' && --depth === 0) return i;
    }
    return -1;
  }

  function characters() {
    let shown = 0;
    let content = 0;
    const body = document.body;
    if (!body) return [0, 0];
    const walker = document.createTreeWalker(body, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
      acceptNode: (n) =>
        n.nodeType === 1 && UNSHOWN.has(n.tagName) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
    });
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      if (n.nodeType !== 3) continue;
      const t = n.data.replace(/\s+/g, '');
      if (!t) continue;
      const parent = n.parentElement;
      if (!parent || !shownBox(parent)) continue;
      if (shown < SHOWN_COUNTED) shown = Math.min(SHOWN_COUNTED, shown + t.length);
      if (content < SHOWN_COUNTED && !parent.closest(FRAME)) content = Math.min(SHOWN_COUNTED, content + t.length);
      if (shown >= SHOWN_COUNTED && content >= SHOWN_COUNTED) break;
    }
    return [shown, content];
  }

  // What the browser drew of the page (`nr_scraper::judge::Drawing`): the names of
  // the body and of every element under it in document order (a template's
  // content is no element of the page), and the places of those whose own
  // text it did not draw, as runs: a run's first place, the place after
  // its last.
  function drawing() {
    const body = document.body;
    if (!body) return null;
    const names = [];
    const undrawn = [];
    const walker = document.createTreeWalker(body, NodeFilter.SHOW_ELEMENT);
    for (let e = body; e; e = walker.nextNode()) {
      const at = names.length;
      names.push(e.localName.toLowerCase());
      if (shownBox(e)) continue;
      if (undrawn[undrawn.length - 1] === at) undrawn[undrawn.length - 1] = at + 1;
      else undrawn.push(at, at + 1);
    }
    return { elements: names.join(' '), undrawn };
  }

  function className(e) {
    const c = e.className;
    return typeof c === 'string' ? c : (c && c.baseVal) || '';
  }

  function named(e) {
    if (e.localName.includes('-') && NAMED.test(e.localName)) return true;
    if (e.localName === 'img') return false;
    if (NAMED.test(className(e) + ' ' + e.id)) return true;
    if (e.localName === 'svg') {
      for (const u of e.querySelectorAll('use')) {
        const ref = u.getAttribute('href') || u.getAttribute('xlink:href') || '';
        const at = ref.indexOf('#');
        if (at !== -1 && NAMED.test(ref.slice(at + 1))) return true;
      }
    }
    return false;
  }

  // The loaders the walk took out of the view and brought back
  // (`broughtBack`): they stand for any visitor, while the document does.
  const broughtBack = new WeakSet();

  // What the page's refused requests left standing on it (`leave`): CSS
  // selectors.
  const leftBehind = [];

  // Whether `e` is, or is inside, what a refused request left standing:
  // no loader. A selector the page's engine cannot read matches nothing.
  function left(e) {
    return leftBehind.some((selector) => {
      try {
        return e.closest(selector) !== null;
      } catch (_) {
        return false;
      }
    });
  }

  // The loaders the page has by their markup or their names, wherever
  // they are, but what a refused request left standing.
  function found() {
    const found = new Set(document.body.querySelectorAll(DECLARED));
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT, {
      acceptNode: (n) => (UNSHOWN.has(n.tagName) && n.tagName !== 'svg' ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
    });
    for (let e = walker.nextNode(); e; e = walker.nextNode()) {
      if (found.has(e) || !named(e)) continue;
      // A name is a guess: a loader by name stands for content, and is
      // no control, holds none and shows little.
      if (e.matches(CONTROLS) || e.closest(CONTROLS) || e.querySelector(CONTROLS)) continue;
      if ((e.textContent || '').replace(/\s+/g, ' ').trim().length > LOADER_TEXT) continue;
      found.add(e);
    }
    if (leftBehind.length) for (const e of found) if (left(e)) found.delete(e);
    return found;
  }

  // A loader's box, when it is drawn: a box one pixel wide or high is
  // drawn for a screen reader, not seen.
  function drawnBox(e) {
    const r = e.getBoundingClientRect();
    return r.width > 1 && r.height > 1 ? r : null;
  }

  function inView(r) {
    return r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth;
  }

  // The loaders the page shows: how many by their style, wherever they
  // are (what a tool that lays nothing out can tell), and those drawn,
  // each with its box.
  function loaders() {
    const drawn = [];
    let shown = 0;
    if (!document.body) return { shown, drawn };
    for (const e of found()) {
      if (!shownBox(e)) continue;
      shown += 1;
      const r = drawnBox(e);
      if (r) drawn.push([e, r]);
    }
    return { shown, drawn };
  }

  // The content's lower edge, in the document: the lowest of the last
  // CONTENT_END_TEXTS texts the page shows, read from its end; the
  // lowest, not the last: a bar a page fixes to the window often comes
  // last in its order.
  function contentBottom() {
    const body = document.body;
    if (!body) return 0;
    let bottom = 0;
    let read = 0;
    const range = document.createRange();
    // A walker that shows text only goes into the elements it skips: its
    // last child is the document's last text.
    const backwards = document.createTreeWalker(body, NodeFilter.SHOW_TEXT);
    for (let n = backwards.lastChild(); n && read < CONTENT_END_TEXTS; n = backwards.previousNode()) {
      const parent = n.parentElement;
      if (!parent || !n.data.trim() || !shownParent(n) || !shownBox(parent)) continue;
      read += 1;
      range.selectNodeContents(n);
      bottom = Math.max(bottom, range.getBoundingClientRect().bottom + scrollY);
    }
    return bottom;
  }

  // Where the window stands and where the loaders drawn stand, in the
  // document, for the walk: in the view and not brought back, their
  // count; reaching below it with the page's content lower (a list's
  // loader at the page's very end has none), their count, the highest
  // one's top and the lowest one's bottom; wholly above it, the highest
  // one's top; and the pieces of content seen so far.
  function sight() {
    const root = document.scrollingElement || document.documentElement;
    const { drawn } = loaders();
    const end = drawn.some(([, r]) => r.bottom > innerHeight) ? contentBottom() : 0;
    let unbrought = 0;
    let below = 0;
    let belowTop = Infinity;
    let belowBottom = 0;
    let aboveTop = null;
    for (const [e, r] of drawn) {
      if (r.bottom <= 0) aboveTop = Math.min(aboveTop ?? Infinity, r.top + scrollY);
      if (inView(r) && !broughtBack.has(e)) unbrought += 1;
      if (r.bottom > innerHeight && r.bottom + scrollY < end) {
        below += 1;
        belowTop = Math.min(belowTop, r.top + scrollY);
        belowBottom = Math.max(belowBottom, r.bottom + scrollY);
      }
    }
    return {
      top: scrollY,
      width: innerWidth,
      view: innerHeight,
      height: root ? root.scrollHeight : 0,
      in_view: unbrought,
      below: below > 0 ? [below, belowTop, belowBottom] : [0, 0, 0],
      above_top: aboveTop,
      pieces,
    };
  }

  function read() {
    const at = now();
    const [shown, content] = characters();
    const { shown: loadersShown, drawn } = loaders();
    let back = 0;
    for (const [e, r] of drawn) if (inView(r) && broughtBack.has(e)) back += 1;
    return {
      version,
      dom,
      loaded: document.readyState !== 'loading',
      unidled: busySince !== null,
      busy_ms: busySince === null ? 0 : Math.round(at - busySince),
      since_work_ms: lastWork === null ? null : Math.round(at - lastWork),
      pieces,
      shown,
      content,
      brought_back: back,
      loaders_shown: loadersShown,
    };
  }

  Object.defineProperty(globalThis, '__nrProbe', {
    value: Object.freeze({
      // The next reading past version `v`; with `idle`, the reading once
      // the main thread is next idle, whatever moved. A renderer's page's
      // tells its script elements from the `taken`-th on.
      next: (v, idle, taken) =>
        new Promise((resolve) => {
          if (idle) {
            atIdle(() => resolve(told(read(), taken)));
            return;
          }
          waiters.push({ v, taken, resolve });
          if (version > v && !flushing) {
            flushing = true;
            setTimeout(flush, 0);
          }
        }),
      // What the browser drew of the page as it stands: read in the call
      // that reads the page's HTML, so that it is of that HTML.
      drawing,
      // Where the window and the loaders stand, for the walk.
      sight,
      // The walk took the loaders standing in the view out of it and
      // brought them back: they are brought back from now on, and a
      // reading is due.
      broughtBack: () => {
        for (const [e, r] of loaders().drawn) if (inView(r)) broughtBack.add(e);
        bump();
        return true;
      },
      // What the page's refused requests left standing on it, as told so
      // far: what was not told before makes a reading due.
      leave: (selectors) => {
        let more = false;
        for (const selector of selectors) {
          if (leftBehind.includes(selector)) continue;
          leftBehind.push(selector);
          more = true;
        }
        if (more) bump();
      },
    }),
  });
})
