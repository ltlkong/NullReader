// Run in the main world of a page in a renderer that lays nothing out,
// before the page's own scripts (`LightEngine::draw`): puts back two parts
// of a browser's timing such a renderer gets wrong, the intersection
// observers' and the idle callbacks', and where a browser defines an
// element's `focus` and `blur`, and has the intersection observers answer
// as a renderer that lays nothing out has it: every element it shows in
// view. It corrects the renderer's faults and disguises nothing.
//
// Intersection observers: puts back the microtask checkpoint a browser
// runs after each IntersectionObserver callback (the HTML standard's
// "clean up after running script"). Each observer's callback runs in a
// task of its own, so what one callback queued as microtasks has run
// before the next observer's callback reads the page. A renderer with no
// microtask checkpoint between observer callbacks runs the callbacks of
// the observers due at once back to back with no microtask between them
// (measured on Lightpanda 1.0.6 and 1.0.7: of two observers of one element,
// each setting a flag in a microtask, both read it unset; with this, the
// second reads it set).
// A feed then starts loading its next part twice, from two observers, and
// shows a loading error.
//
// The listeners of the page's own events (DOMContentLoaded, load) are left
// as they are: a listener may cancel its event, which one moved to a later
// task no longer could. Each callback keeps its order, its entries and the
// observer as `this`; the class keeps the native one's name and prototype
// chain.
//
// Intersection observers, what is in view: a renderer that lays nothing out
// has no window for an element to be out of, so every element the page
// shows is in view (owner, 2026-12-08). Lightpanda 1.0.7 places the page in
// a window of 1920 by 1080 and answers from it (measured 2026-12-08;
// another renderer light runs answers from a window of its own, scrapers.md
// says which): with no walk in light, what lies below the window is never
// in view, and the sections a page loads as they come into view never load.
// So each observer asks the renderer with a root margin far beyond any
// page: an element in the document is in view, and out of it once removed,
// told when the renderer checks its observers, as it tells any change. The
// rest of the page's options stand. What keeps an element out of view short
// of the window still does, as the renderer has it: on Lightpanda its
// `display: none` and a frame's own window.
(() => {
  const Native = globalThis.IntersectionObserver;
  if (typeof Native !== 'function') return;
  const everywhere = '10000000px';
  globalThis.IntersectionObserver = class IntersectionObserver extends Native {
    constructor(callback, options) {
      super(
        (entries, observer) => {
          setTimeout(() => {
            callback.call(observer, entries, observer);
          }, 0);
        },
        { ...options, rootMargin: everywhere },
      );
    }
  };
})();

// Idle callbacks: a browser runs an idle callback at the page's next idle
// moment, after the tasks queued ahead of it; its `timeout` is only an
// upper bound, past which it runs with no idle moment and is told so
// (`IdleDeadline.didTimeout`). Lightpanda runs it as a plain timer of its
// `timeout` (50 ms when none is given), never sooner (measured on 1.0.6 and
// 1.0.7):
// a page that runs its work through idle callbacks with a long timeout
// draws in steps of it, quiet between them (YouTube's scheduler, 3 s), and
// is read at rest before it is whole. So each idle callback the page asks
// for is asked of the renderer twice: as the page asked, its timeout the
// upper bound, and with no timeout of its own (`timeout: 0`, which a
// browser reads as none), which a renderer that runs it as a timer runs
// once the tasks queued ahead of it ran, and one that waits for an idle
// moment, as a browser does, runs at it. The first of the two the
// renderer runs runs the page's callback as the renderer called it (its
// `this`, its `IdleDeadline`), and the other is cancelled. The page's
// handle is the one it asked for; cancelling it cancels both. What the
// page gives that is no callback goes to the renderer's own as given.
(() => {
  const request = globalThis.requestIdleCallback;
  const cancel = globalThis.cancelIdleCallback;
  if (typeof request !== 'function' || typeof cancel !== 'function') return;
  // The page's handle of each idle callback still to run, and the one
  // asked for beside it.
  const beside = new Map();
  globalThis.requestIdleCallback = function requestIdleCallback(callback, options = undefined) {
    if (typeof callback !== 'function') return Reflect.apply(request, this, arguments);
    let asked = 0;
    let bare = 0;
    const first = (other) =>
      function () {
        if (!beside.delete(asked)) return undefined;
        cancel.call(globalThis, other());
        return Reflect.apply(callback, this, arguments);
      };
    asked = Reflect.apply(request, this, [first(() => bare), options]);
    bare = Reflect.apply(request, this, [first(() => asked), { timeout: 0 }]);
    beside.set(asked, bare);
    return asked;
  };
  globalThis.cancelIdleCallback = function cancelIdleCallback(handle) {
    const bare = beside.get(handle);
    if (bare !== undefined) {
      beside.delete(handle);
      cancel.call(globalThis, bare);
    }
    return Reflect.apply(cancel, this, arguments);
  };
})();

// `focus` and `blur`: a browser defines them on `HTMLElement.prototype`,
// `SVGElement.prototype` and `MathMLElement.prototype` (the HTML
// standard's `HTMLOrSVGElement` mixin), each its own method, writable,
// enumerable and configurable. Lightpanda defines them once, on
// `Element.prototype` (measured on 1.0.6 and 1.0.7), so
// `HTMLElement.prototype` has no `focus` of its own, and a page that
// redefines it there with `Object.defineProperty` and a value alone (React
// Aria's focus-visible: `{configurable: true, value}`) makes a new
// property, neither writable nor enumerable, where a browser keeps the
// one it has writable: a later assignment of it (Zag's focus-visible)
// then throws in strict code ("Cannot assign to read only property
// 'focus'"), and StockX's pages draw their error page. So each of those
// prototypes that lacks a method of its own that `Element.prototype` has
// is given it, the renderer's own function, as a browser has it; a
// renderer that defines them as a browser does is left as it is.
(() => {
  const element = globalThis.Element && globalThis.Element.prototype;
  if (!element) return;
  for (const name of ['HTMLElement', 'SVGElement', 'MathMLElement']) {
    const own = globalThis[name] && globalThis[name].prototype;
    if (!own) continue;
    for (const method of ['focus', 'blur']) {
      const native = Object.getOwnPropertyDescriptor(element, method);
      if (!native || typeof native.value !== 'function') continue;
      if (Object.prototype.hasOwnProperty.call(own, method)) continue;
      Object.defineProperty(own, method, {
        value: native.value,
        writable: true,
        enumerable: true,
        configurable: true,
      });
    }
  }
})();
