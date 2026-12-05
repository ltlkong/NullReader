// A document of the page (the page's own, or a frame's) serialized as the
// package reads every document, its doctype then its root element, but
// around the `<iframe>`s whose frames are read into it: each marked by its
// place among the document's frames in this world's own map, named `key`
// (`framed.rs`, `mark`), which the page's scripts never see; nothing of the
// document is changed. Given back in pieces: the HTML as text, and where
// each such iframe's `srcdoc` goes, inside its start tag, `[its place, the
// srcdoc the page wrote or null]`. The iframes, and the elements that hold
// one, are written here by the HTML Standard's serialization (an attribute
// escaped as `&amp;`, `&nbsp;` and `&quot;`, text as `&amp;`, `&nbsp;`,
// `&lt;` and `&gt;` but in a raw text element); everything else is the
// DOM's own `outerHTML`. Only an iframe of the document itself is written
// around: one in a shadow root or a template's content is in no `outerHTML`.
// `frame`: the document is a frame's, whose HTML is given a `<base href>` of
// its own base first in its head, where it writes none and its base is of
// the web (a `data:` frame's is the whole document): written into the
// iframe's `srcdoc`, its addresses would resolve against the page's
// otherwise. Written into the text, not the document.
(key, frame) => {
  const owners = globalThis[key] || new Map();
  delete globalThis[key];
  const attribute = (value) =>
    value.replace(/&/g, '&amp;').replace(/ /g, '&nbsp;').replace(/"/g, '&quot;');
  const text = (value) =>
    value.replace(/&/g, '&amp;').replace(/ /g, '&nbsp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  const raw = new Set(['style', 'script', 'xmp', 'iframe', 'noembed', 'noframes', 'plaintext', 'noscript']);
  const d = document.doctype;
  const doctype = d
    ? '<!DOCTYPE ' + d.name
      + (d.publicId ? ' PUBLIC "' + d.publicId + '"' : '')
      + (d.systemId ? (d.publicId ? '' : ' SYSTEM') + ' "' + d.systemId + '"' : '')
      + '>'
    : '';
  const root = document.documentElement;
  if (!root) return [doctype];
  const head = document.head;
  const base = frame && head && /^https?:/i.test(document.baseURI) && !document.querySelector('base[href]')
    ? '<base href="' + attribute(document.baseURI) + '">'
    : null;
  // The elements written here: every one that holds an iframe read into
  // the document, and the head a base is written into.
  const path = new Set();
  const hold = (element) => {
    for (let at = element; at && !path.has(at); at = at.parentElement) path.add(at);
  };
  const read = new Map();
  for (const [owner, place] of owners) {
    if (owner.localName !== 'iframe' || !document.contains(owner)) continue;
    read.set(owner, place);
    hold(owner.parentElement);
  }
  if (base) hold(head);
  const startTag = (element, leaving) => {
    let tag = '<' + element.localName;
    for (let at = 0; at < element.attributes.length; at++) {
      const a = element.attributes[at];
      if (a.name !== leaving) tag += ' ' + a.name + '="' + attribute(a.value) + '"';
    }
    return tag;
  };
  const node = (child, parent) => {
    switch (child.nodeType) {
      case 3: return raw.has(parent.localName) ? child.data : text(child.data);
      case 7: return '<?' + child.target + ' ' + child.data + '>';
      case 8: return '<!--' + child.data + '-->';
      default: return '';
    }
  };
  const pieces = [];
  let written = doctype;
  const write = (element) => {
    if (read.has(element)) {
      pieces.push(written + startTag(element, 'srcdoc'), [read.get(element), element.getAttribute('srcdoc')]);
      written = '>' + element.innerHTML + '</iframe>';
      return;
    }
    if (!path.has(element)) {
      written += element.outerHTML;
      return;
    }
    written += startTag(element, null) + '>';
    if (element === head && base) written += base;
    for (let at = 0; at < element.childNodes.length; at++) {
      const child = element.childNodes[at];
      if (child.nodeType === 1) write(child);
      else written += node(child, element);
    }
    written += '</' + element.localName + '>';
  };
  write(root);
  pieces.push(written);
  return pieces;
}
