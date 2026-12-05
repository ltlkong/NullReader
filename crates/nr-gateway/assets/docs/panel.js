// Preview panel: shows the files of the responses sent from this page.
(() => {
  const BLOBS = '/v1/blobs/';
  const send = window.fetch.bind(window);
  const TYPES = { md: 'text/markdown', json: 'application/json', html: 'text/html', txt: 'text/plain',
    png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', webp: 'image/webp', gif: 'image/gif',
    svg: 'image/svg+xml', pdf: 'application/pdf' };
  let groups = [], group = 0, tab = 0, raw = false, shown = 0;

  const el = (tag, attrs = {}, ...kids) => {
    const e = Object.assign(document.createElement(tag), attrs);
    e.append(...kids);
    return e;
  };
  const url = (key) => BLOBS + key.split('/').map(encodeURIComponent).join('/');
  const type = (a) => (a.content_type || TYPES[a.storage_key.split('.').pop()] || '').split(';')[0];

  // Artifacts of a response: the task's own, and each page's of a crawl.
  const collect = (j) => {
    const keep = (l) => (Array.isArray(l) ? l.filter((a) => a && typeof a.storage_key === 'string') : []);
    const out = [];
    if (j && typeof j === 'object') {
      if (keep(j.artifacts).length) out.push({ label: j.url || 'Task ' + (j.task_id || ''), artifacts: keep(j.artifacts) });
      for (const p of Array.isArray(j.pages) ? j.pages : [])
        if (keep(p.artifacts).length) out.push({ label: p.url || 'Task ' + (p.task_id || ''), artifacts: keep(p.artifacts) });
    }
    return out;
  };

  const open = el('button', { id: 'nr-pv-open', type: 'button' }, 'Preview');
  // A modal dialog, so that it also stacks above Scalar's own request dialog.
  const panel = el('dialog', { id: 'nr-pv', tabIndex: -1 });
  const head = el('header', {}, el('span', {}, 'Preview'), el('button', { type: 'button', onclick: () => toggle(false) }, 'Close'));
  const pick = el('select', { onchange: () => { group = +pick.value; tab = 0; draw(); } });
  const tabs = el('div', { className: 'tabs' });
  const bar = el('div', { className: 'bar' });
  const body = el('div', { className: 'body' });
  const box = el('input', { placeholder: 'Storage key or response JSON', onkeydown: (e) => e.key === 'Enter' && paste() });
  const pasteBar = el('div', { className: 'paste' }, box, el('button', { type: 'button', onclick: paste }, 'Show'));
  panel.append(head, el('div', { className: 'bar' }, pick), tabs, bar, body, pasteBar);

  const toggle = (on) => {
    if (on && !panel.open) { panel.showModal(); panel.focus(); }
    if (!on && panel.open) panel.close();
  };
  open.onclick = () => toggle(true);
  panel.onclick = (e) => e.target === panel && toggle(false);

  const add = (list) => {
    if (!list.length) return false;
    groups = list; group = 0; tab = 0; draw(); toggle(true);
    return true;
  };

  function paste() {
    const v = box.value.trim();
    if (!v) return;
    let list = [];
    try { list = collect(JSON.parse(v)); } catch { /* a storage key */ }
    if (!list.length) {
      const key = v.replace(/^.*\/v1\/blobs\//, '').replace(/^\//, '');
      list = [{ label: key, artifacts: [{ format: key.split('.').pop(), storage_key: key }] }];
    }
    add(list);
  }

  function draw() {
    pick.replaceChildren(...groups.map((g, i) => el('option', { value: i, selected: i === group }, `${i + 1}/${groups.length}  ${g.label}`)));
    pick.parentNode.style.display = groups.length > 1 ? '' : 'none';
    const arts = groups[group] ? groups[group].artifacts : [];
    tabs.replaceChildren(...arts.map((a, i) => el('button', { type: 'button', className: i === tab ? 'on' : '', onclick: () => { tab = i; raw = false; draw(); } }, a.format || a.storage_key.split('.').pop())));
    if (!arts.length) {
      bar.replaceChildren();
      body.className = 'body';
      body.replaceChildren(el('p', { className: 'empty' }, 'Send a request from the reference and its files show up here, or paste a storage key or a response below.'));
      return;
    }
    render(arts[tab]);
  }

  async function render(a) {
    const mine = ++shown;
    const t = type(a);
    const textual = /^text\/|json|xml/.test(t) && t !== 'image/svg+xml';
    const link = el('a', { className: 'btn', href: url(a.storage_key), target: '_blank', rel: 'noopener noreferrer' }, 'Open');
    const info = el('span', {}, [t || 'unknown type', a.size != null ? a.size + ' B' : ''].filter(Boolean).join(' · '));
    body.className = 'body';
    body.replaceChildren(el('p', { className: 'empty' }, 'Loading…'));
    bar.replaceChildren(info, link);
    try {
      const res = await send(url(a.storage_key));
      if (!res.ok) throw new Error(res.status + ' ' + res.statusText);
      if (mine !== shown) return;
      if (!textual) {
        const blob = await res.blob();
        if (mine !== shown) return;
        // Raw `content` has no type of its own: a PDF is known by its first bytes.
        const kind = !t || t === 'application/octet-stream' ? ((await blob.slice(0, 5).text()) === '%PDF-' ? 'application/pdf' : t) : t;
        const obj = URL.createObjectURL(new Blob([blob], { type: kind }));
        if (kind.startsWith('image/')) body.replaceChildren(el('img', { src: obj }));
        else if (kind === 'application/pdf') { body.className = 'body fill'; body.replaceChildren(el('iframe', { src: obj })); }
        else body.replaceChildren(el('p', {}, 'No preview for this type. ', link.cloneNode(true)));
        return;
      }
      const text = await res.text();
      if (mine !== shown) return;
      const paint = () => {
        const view = raw ? null : rendered(t, text);
        body.className = 'body' + (view && view.fill ? ' fill' : '');
        body.replaceChildren(view ? view.node : el('pre', {}, text));
        const rawBtn = el('button', { type: 'button', className: raw ? 'on' : '', onclick: () => { raw = !raw; paint(); } }, 'Raw');
        const copy = el('button', { type: 'button', onclick: () => navigator.clipboard.writeText(text).then(() => { copy.textContent = 'Copied'; setTimeout(() => (copy.textContent = 'Copy'), 1200); }) }, 'Copy');
        bar.replaceChildren(info, rawBtn, copy, link);
      };
      paint();
    } catch (e) {
      if (mine === shown) body.replaceChildren(el('p', { className: 'err' }, 'Could not load: ' + e.message));
    }
  }

  // The rendered view of a text file; `null` shows it as it is.
  function rendered(t, text) {
    if (t === 'text/markdown') {
      const md = el('div', { className: 'md' });
      const meta = /^---\n([\s\S]*?)\n---\n?/.exec(text);
      if (meta) md.append(el('pre', { className: 'meta' }, meta[1]));
      const doc = el('div');
      doc.innerHTML = DOMPurify.sanitize(marked.parse(meta ? text.slice(meta[0].length) : text));
      md.append(doc);
      return { node: md };
    }
    if (t === 'text/html')
      return { fill: true, node: el('iframe', { sandbox: '', referrerPolicy: 'no-referrer', srcdoc: text }) };
    if (t.includes('json')) {
      let j;
      try { j = JSON.parse(text); } catch { return null; }
      const links = Array.isArray(j) ? j : j && Array.isArray(j.links) ? j.links : null;
      if (links && links.every((l) => l && typeof l.url === 'string')) {
        return { node: el('ul', { className: 'links' }, ...links.map((l) => {
          const ok = /^https?:/i.test(l.url);
          return el('li', {}, ok ? el('a', { href: l.url, target: '_blank', rel: 'noopener noreferrer' }, l.text || l.url) : (l.text || l.url), el('small', {}, l.url));
        })) };
      }
      return { node: el('pre', {}, JSON.stringify(j, null, 2)) };
    }
    return null;
  }

  DOMPurify.addHook('afterSanitizeAttributes', (n) => {
    if (n.tagName === 'A') { n.setAttribute('target', '_blank'); n.setAttribute('rel', 'noopener noreferrer'); }
  });

  // Every JSON answer of this API that Scalar receives.
  window.fetch = function (...args) {
    const p = send(...args);
    p.then((r) => {
      const u = new URL(r.url, location.href);
      if (u.origin === location.origin && u.pathname.startsWith('/v1/') && !u.pathname.startsWith(BLOBS)
        && /json/.test(r.headers.get('content-type') || ''))
        r.clone().json().then((j) => add(collect(j))).catch(() => {});
    }).catch(() => {});
    return p;
  };

  document.body.append(open, panel);
  draw();
})();
