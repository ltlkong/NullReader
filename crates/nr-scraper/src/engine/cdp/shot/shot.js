// The screenshot's script (`shot/mod.rs` calls one of its functions at a
// time), run in the engine's isolated world of the main frame's document:
// the page's own scripts never see it, only what it does to the document
// (an image asked for at once, a marker attribute and a sheet, both taken
// off after the shot). Nothing here is a clock: the images are waited for
// on their own events, and the caller bounds the wait.
//
// A picture holds the page from its top, `picture` pixels high (the
// tallest picture, `nr_scraper::actions::LOWEST_PX`). The frames of another origin
// laid into it are listed and found again here (`frames`, `frame`,
// `arrived`, `unmark`), and the boxes pinned to the window hidden while
// they are shot (`hidePinned`, `showPinned`); `frames.rs` lays them in.
({
  // The images of the picture that the browser holds back until they are
  // scrolled near (`loading="lazy"`, not complete) are made eager, as the
  // standard lets a page do: they are fetched at once, where they stand.
  // Only images drawn (wider and taller than a pixel) are asked for: one no
  // picture shows is no part of it.
  ask(picture) {
    let asked = 0;
    for (const image of document.images) {
      if (image.complete || image.loading !== 'lazy' || image.getClientRects().length === 0) continue;
      const box = image.getBoundingClientRect();
      if (box.top + scrollY >= picture || box.bottom + scrollY <= 0) continue;
      if (box.width <= 1 || box.height <= 1) continue;
      image.loading = 'eager';
      asked += 1;
    }
    return asked;
  },

  // Resolves once every image drawn in the picture that is still being
  // fetched has arrived or failed, on its own `load` or `error`. One that
  // came, as a picture or as a pixel, is what the page shows: nothing more
  // comes for it.
  images(picture) {
    const fetching = [...document.images].filter((image) => {
      if (image.complete || image.getClientRects().length === 0) return false;
      const box = image.getBoundingClientRect();
      if (box.top + scrollY >= picture || box.bottom + scrollY <= 0) return false;
      return box.width > 1 && box.height > 1;
    });
    return Promise.all(
      fetching.map(
        (image) =>
          new Promise((arrived) => {
            image.addEventListener('load', () => arrived(), { once: true });
            image.addEventListener('error', () => arrived(), { once: true });
          }),
      ),
    ).then(() => fetching.length);
  },

  // Dresses the page for its picture and tells where the window stands:
  // the notices over the page hidden (the dialogs open over it and the
  // boxes fixed or stuck over its content, `overPage`), what
  // `content-visibility` skips drawn (a capture beyond the window does not
  // move the window, so such a part would be shot blank), the page kept at
  // least the window's width (a capture beyond the window lays the page out
  // in a viewport one pixel wide first, where its narrow-screen styles make
  // it tens of times taller and slow to shoot), its finite animations run
  // to their end. One constructed sheet does it, adopted by the document
  // and by each open shadow root that holds a notice (a sheet of the page's
  // own would need a `<style>` its content security policy may refuse);
  // `undress` takes it off.
  dress() {
    const roots = [document];
    for (let i = 0; i < roots.length; i += 1) {
      for (const element of roots[i].querySelectorAll('*')) {
        if (element.shadowRoot) roots.push(element.shadowRoot);
      }
    }
    const marker = `data-nr-${Math.random().toString(36).slice(2, 10)}`;
    const notices = overPage(roots);
    for (const notice of notices) notice.setAttribute(marker, '');
    const scrolling = document.scrollingElement ?? document.documentElement;
    const width = scrolling ? scrolling.clientWidth || innerWidth : innerWidth;
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(
      `[${marker}] { display: none !important; }\n` +
        `* { content-visibility: visible !important; }\n` +
        `html { min-width: ${width}px !important; }`,
    );
    const holders = new Set([document, ...notices.map((notice) => notice.getRootNode())]);
    for (const holder of holders) holder.adoptedStyleSheets = [...holder.adoptedStyleSheets, sheet];
    for (const animation of document.getAnimations()) {
      const timing = animation.effect ? animation.effect.getComputedTiming() : null;
      if (!timing || !Number.isFinite(timing.endTime)) continue;
      try {
        animation.finish();
      } catch (_) {
        // A paused animation at rate 0 has no end to run to.
      }
    }
    globalThis.__nrShot = { marker, sheet, holders: [...holders], notices };
    return {
      x: scrollX,
      y: scrollY,
      width,
      view: innerHeight,
      height: scrolling ? scrolling.scrollHeight : innerHeight,
      hidden: notices.length,
    };

    // The notices over the page: a
    // dialog open over the page that the page's title does not name (as its
    // lone holder: what holds it up to the body with no content of the
    // page's beside it, its backdrop too), and a box fixed or stuck to the
    // window over the page's content.
    //
    // - A dialog: an open `<dialog>`, an element of a dialog's ARIA role, a
    //   modal; the outermost of each. Over the page: drawn, holding content
    //   (text with characters, or drawn content laid out), with content of
    //   the page's beside its lone holder (one holding all the page's
    //   content is the page). Named by the title: one of its headings reads
    //   as a part of the document's title cut at its separators (a product
    //   opened over a listing), kept.
    // - A box fixed or stuck to the window (`position: fixed`, `sticky`),
    //   the outermost of each, drawn, holding content, drawn over other
    //   content of the page's at the middle of any ninth of its box. Not
    //   the page's header (in the window's top half, along its top edge or
    //   in or holding a header or navigation landmark): a shot from the top
    //   shows it there. Not one with no content beneath it (the page
    //   itself), nor one holding a dialog the title names, or held by one.
    // - Looked for in the document and in every open shadow root in it.
    function overPage(roots) {
      const body = document.body;
      if (!body) return [];
      const DRAWN = new Set([
        'img', 'picture', 'video', 'audio', 'canvas', 'iframe', 'object', 'embed', 'textarea', 'select', 'svg',
        'input',
      ]);
      const DIALOGS = 'dialog[open], [role="dialog"], [role="alertdialog"], [aria-modal="true"]';
      const SEPARATORS = / [|\-–—] |: /;
      const LANDMARKS = 'header, nav, [role="banner"], [role="navigation"]';
      const parentOf = (element) =>
        element.parentElement ?? (element.parentNode instanceof ShadowRoot ? element.parentNode.host : null);
      const drawn = (element) => {
        if (element.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return true;
        const parent = parentOf(element);
        return getComputedStyle(element).display === 'contents' && parent !== null && drawn(parent);
      };
      const drawnChildrenOf = (element) => {
        if (element.shadowRoot) return [...element.shadowRoot.childNodes];
        if (element instanceof HTMLSlotElement) {
          const assigned = element.assignedNodes({ flatten: true });
          if (assigned.length > 0) return assigned;
        }
        return [...element.childNodes];
      };
      const holding = new Map();
      const holdsContent = (node) => {
        if (node.nodeType === Node.TEXT_NODE) return /\S/.test(node.data);
        if (node.nodeType !== Node.ELEMENT_NODE) return false;
        const known = holding.get(node);
        if (known !== undefined) return known;
        const laidOut =
          node.checkVisibility() || getComputedStyle(node).display === 'contents' || node.localName === 'slot';
        const holds = laidOut && (DRAWN.has(node.localName) || drawnChildrenOf(node).some(holdsContent));
        holding.set(node, holds);
        return holds;
      };
      const childrenOf = (element) => [...element.children, ...(element.shadowRoot ? element.shadowRoot.children : [])];
      const contentBeside = (element) => {
        const parent = parentOf(element);
        return parent !== null && childrenOf(parent).some((other) => other !== element && holdsContent(other));
      };
      const loneHolderOf = (element) => {
        let top = element;
        for (let parent = parentOf(top); parent !== null && parent !== body && !contentBeside(top); parent = parentOf(top)) {
          top = parent;
        }
        return top;
      };
      const holds = (outer, inner) => {
        for (let node = inner; node !== null; node = parentOf(node)) if (node === outer) return true;
        return false;
      };
      const words = (text) => (text ?? '').replace(/\s+/g, ' ').trim().toLowerCase();
      const titleParts = new Set(words(document.title).split(SEPARATORS).map((part) => part.trim()));
      titleParts.delete('');
      const titled = (dialog) =>
        [...dialog.querySelectorAll('h1, h2, h3, h4, h5, h6, [role="heading"]')].some((heading) =>
          titleParts.has(words(heading.textContent)),
        );
      const open = [];
      for (const dialog of roots.flatMap((root) => [...root.querySelectorAll(DIALOGS)])) {
        if (open.some((outer) => holds(outer, dialog))) continue;
        if (drawn(dialog) && holdsContent(dialog) && contentBeside(loneHolderOf(dialog))) open.push(dialog);
      }
      const kept = open.filter(titled);
      const notices = open.filter((dialog) => !kept.includes(dialog)).map(loneHolderOf);
      const isHeader = (element) => {
        const box = element.getBoundingClientRect();
        if (box.bottom > innerHeight / 2) return false;
        return box.top <= 0 || element.closest(LANDMARKS) !== null || element.querySelector(LANDMARKS) !== null;
      };
      const THIRD_MIDDLES = [1 / 6, 1 / 2, 5 / 6];
      const coversContent = (element) => {
        const box = element.getBoundingClientRect();
        const around = new Set();
        for (let up = element; up !== null; up = parentOf(up)) around.add(up);
        const coversAt = (x, y) => {
          if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) return false;
          const drawnHere = document.elementsFromPoint(x, y);
          const own = drawnHere.findLastIndex((under) => holds(element, under));
          return drawnHere.slice(own + 1).some((under) => !around.has(under) && holdsContent(under));
        };
        return THIRD_MIDDLES.some((down) =>
          THIRD_MIDDLES.some((across) => coversAt(box.left + box.width * across, box.top + box.height * down)),
        );
      };
      for (const root of roots) {
        for (const element of root.querySelectorAll('*')) {
          if (element === body || notices.some((outer) => holds(outer, element))) continue;
          const position = getComputedStyle(element).position;
          if ((position !== 'fixed' && position !== 'sticky') || isHeader(element)) continue;
          if (kept.some((dialog) => holds(element, dialog) || holds(dialog, element))) continue;
          if (drawn(element) && holdsContent(element) && coversContent(element)) notices.push(element);
        }
      }
      return notices;
    }
  },

  // Takes off what `dress` put on: the sheet from every root that adopted
  // it, the marker from every notice.
  undress() {
    const dressed = globalThis.__nrShot;
    if (!dressed) return false;
    delete globalThis.__nrShot;
    for (const holder of dressed.holders) {
      holder.adoptedStyleSheets = holder.adoptedStyleSheets.filter((sheet) => sheet !== dressed.sheet);
    }
    for (const notice of dressed.notices) notice.removeAttribute(dressed.marker);
    return true;
  },

  // The frames a picture of the whole page lays in: a capture beyond the
  // window draws a frame that
  // another process draws (another site's) only where the window shows it,
  // blank elsewhere. Each is marked (an attribute, its value its `mark`, the
  // previous listing's marks taken off first), so that the engine tells
  // which shows the browser's error page and `frame` finds it again;
  // `unmark` takes the marks off.
  //
  // - A frame of another origin: one whose document this world cannot
  //   reach (loaded), or one still on its first, empty document while its
  //   address is of another origin (not loaded: a lazy one waits to be
  //   scrolled near).
  // - Drawn, at least 100 by 50 CSS pixels (smaller ones are pixels and
  //   beacons), not fixed or stuck to the window nor held by a box that is
  //   (drawn where the window at the page's top shows it).
  // - A frame of the page's origin is drawn with the page: the frames of
  //   another origin in it are looked for, unless it is not drawn or is
  //   pinned. What a frame of another origin holds is drawn with it, and
  //   this world never sees it.
  // - Looked for in the document and in every open shadow root in it.
  //
  // Each with its address and its box in the document, CSS pixels from its
  // top left.
  frames() {
    this.unmark();
    const SHOWN = { width: 100, height: 50 };
    const marker = `data-nr-${Math.random().toString(36).slice(2, 10)}`;
    const styleOf = (element) => element.ownerDocument.defaultView.getComputedStyle(element);
    const parentOf = (element) =>
      element.parentElement ?? (element.parentNode instanceof ShadowRoot ? element.parentNode.host : null);
    const pinned = (element) => {
      for (let up = element; up !== null; up = parentOf(up)) {
        const position = styleOf(up).position;
        if (position === 'fixed' || position === 'sticky') return true;
      }
      return false;
    };
    const elsewhere = (address) => {
      try {
        const url = new URL(address);
        return (url.protocol === 'http:' || url.protocol === 'https:') && url.origin !== location.origin;
      } catch (_) {
        return false;
      }
    };
    const listed = [];
    const visit = (document, holders) => {
      const roots = [document];
      for (let i = 0; i < roots.length; i += 1) {
        for (const element of roots[i].querySelectorAll('*')) {
          if (element.shadowRoot) roots.push(element.shadowRoot);
        }
      }
      for (const root of roots) {
        for (const element of root.querySelectorAll('iframe, frame')) {
          if (!element.checkVisibility({ opacityProperty: true, visibilityProperty: true }) || pinned(element)) continue;
          let inner = null;
          try {
            inner = element.contentDocument;
          } catch (_) {
            inner = null;
          }
          const empty = inner !== null && inner.URL === 'about:blank' && elsewhere(element.src);
          if (inner !== null && !empty) {
            visit(inner, [...holders, element]);
            continue;
          }
          const box = this.boxOf(element, holders);
          if (box.width < SHOWN.width || box.height < SHOWN.height) continue;
          element.setAttribute(marker, String(listed.length));
          listed.push({ element, holders, src: element.src, loaded: inner === null, lazy: element.loading === 'lazy', box });
        }
      }
    };
    visit(document, []);
    globalThis.__nrFrames = { marker, listed };
    return {
      marker,
      frames: listed.map(({ src, loaded, lazy, box }, mark) => ({
        mark,
        src,
        loaded,
        lazy,
        x: box.x + scrollX,
        y: box.y + scrollY,
        width: box.width,
        height: box.height,
      })),
    };
  },

  // The box of a frame element in the window, CSS pixels: its own box in
  // its document, moved by where each frame holding it (`holders`, the
  // outermost first) draws its content.
  boxOf(element, holders) {
    let x = 0;
    let y = 0;
    for (const holder of holders) {
      const box = holder.getBoundingClientRect();
      const style = holder.ownerDocument.defaultView.getComputedStyle(holder);
      x += box.left + holder.clientLeft + parseFloat(style.paddingLeft);
      y += box.top + holder.clientTop + parseFloat(style.paddingTop);
    }
    const box = element.getBoundingClientRect();
    return { x: x + box.left, y: y + box.top, width: box.width, height: box.height };
  },

  // Where the listed frame `mark` stands in the window as it stands now,
  // and the window (its scroll and height); null when it is gone or not
  // laid out.
  frame(mark) {
    const one = globalThis.__nrFrames ? globalThis.__nrFrames.listed[mark] : undefined;
    if (!one || !one.element.isConnected || one.holders.some((holder) => !holder.isConnected)) return null;
    const box = this.boxOf(one.element, one.holders);
    if (box.width <= 0 || box.height <= 0) return null;
    return { ...box, top: scrollY, view: innerHeight };
  },

  // Resolves once every listed lazy frame that was not loaded has come: on
  // its element's `load`, or at once when its document of another origin
  // is already there. The caller bounds the wait.
  arrived() {
    const waiting = (globalThis.__nrFrames ? globalThis.__nrFrames.listed : []).filter(
      (one) => one.lazy && !one.loaded,
    );
    return Promise.all(
      waiting.map(
        (one) =>
          new Promise((came) => {
            let inner = null;
            try {
              inner = one.element.contentDocument;
            } catch (_) {
              inner = null;
            }
            if (inner === null) came();
            else one.element.addEventListener('load', () => came(), { once: true });
          }),
      ),
    ).then(() => waiting.length);
  },

  // Takes the marks of the last listing off.
  unmark() {
    const frames = globalThis.__nrFrames;
    if (!frames) return false;
    delete globalThis.__nrFrames;
    for (const one of frames.listed) one.element.removeAttribute(frames.marker);
    return true;
  },

  // Makes transparent, laid out as before, each box fixed to the window or
  // stuck (the outermost of each) in the document and its open shadow
  // roots, by a constructed sheet adopted where one is: with the window
  // scrolled down to a frame, such a box stands over it (a sticky header at
  // the window's top, a chat button at its foot), while the picture from
  // the page's top shows it where it stands there. `showPinned` takes the
  // sheet off.
  hidePinned() {
    this.showPinned();
    const marker = `data-nr-${Math.random().toString(36).slice(2, 10)}`;
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(`[${marker}] { opacity: 0 !important; }`);
    const roots = [document];
    const elements = [];
    const holders = new Set();
    for (let i = 0; i < roots.length; i += 1) {
      for (const element of roots[i].querySelectorAll('*')) {
        if (element.shadowRoot) roots.push(element.shadowRoot);
        const position = getComputedStyle(element).position;
        if (position !== 'fixed' && position !== 'sticky') continue;
        if (elements.some((outer) => outer.contains(element))) continue;
        element.setAttribute(marker, '');
        elements.push(element);
        holders.add(roots[i]);
      }
    }
    for (const holder of holders) holder.adoptedStyleSheets = [...holder.adoptedStyleSheets, sheet];
    globalThis.__nrPinned = { marker, sheet, elements, holders: [...holders] };
    return elements.length;
  },

  // Takes off what `hidePinned` put on.
  showPinned() {
    const hidden = globalThis.__nrPinned;
    if (!hidden) return false;
    delete globalThis.__nrPinned;
    for (const holder of hidden.holders) {
      holder.adoptedStyleSheets = holder.adoptedStyleSheets.filter((sheet) => sheet !== hidden.sheet);
    }
    for (const element of hidden.elements) element.removeAttribute(hidden.marker);
    return true;
  },
})
