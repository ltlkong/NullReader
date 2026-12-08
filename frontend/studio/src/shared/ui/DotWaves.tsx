import { useEffect, useRef } from "react";
import { useMediaQuery } from "usehooks-ts";

/** A box of the window, in CSS px. */
type Box = { x: number; y: number; width: number; height: number };

/** A ripple running: the box it left and when it started. */
type Ripple = { from: Box; start: number };

const listeners = new Set<(from: Box) => void>();

/** Sends a ripple through the page's dots out from the box `from` of the window. */
export function startDotWave(from: Box) {
  for (const listener of listeners) listener(from);
}

/** How fast the ripple spreads (CSS px a second): slowly, at one speed, as on water. */
const SPEED = 380;
/** The length of one wave, and the half-width of the group of waves the ripple is (CSS px). */
const WAVELENGTH = 84;
const PACKET = 120;
/** How far a dot moves along the ripple's way, and how much it swells on a crest. */
const SHIFT = 8;
const SWELL = 1.1;
/** How long a ripple runs; it calms to nothing by then. */
const RIPPLE_MS = 3800;
/** How soon the ripple weakens as it spreads (CSS px). */
const SPREADING = 260;
/** The grid of `bg-dots`: its step, and a dot's radius. */
const GRID = 28;
const DOT = 1.2;

/**
 * Ripples through a page's dots (`bg-dots`), as through water: the grid drawn again over it while
 * a ripple runs, a group of a few waves going out at one slow speed from the box it left, each
 * front the box grown outward. A dot rises on a crest and sinks in a trough (drawn larger, then
 * smaller), and sways along the ripple's way, a quarter of a wave behind, as water does. The
 * ripple weakens as it spreads and calms to nothing, every dot back in its place when it ends.
 * Drawn under what the page shows (its holder `isolate`); none where the system asks for less
 * motion.
 */
export function DotWaves() {
  const still = useMediaQuery("(prefers-reduced-motion: reduce)");
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    if (still) return;
    const running: Ripple[] = [];
    let frame = 0;
    const draw = (now: number) => {
      const shown = canvas.current;
      const pen = shown?.getContext("2d");
      const ended = running.filter((ripple) => now - ripple.start >= RIPPLE_MS);
      for (const ripple of ended) running.splice(running.indexOf(ripple), 1);
      if (!shown || !pen || running.length === 0) {
        if (shown) shown.style.visibility = "hidden";
        frame = 0;
        return;
      }
      paint(shown, pen, running, now);
      frame = requestAnimationFrame(draw);
    };
    const listener = (from: Box) => {
      running.push({ from, start: performance.now() });
      if (!frame && canvas.current) {
        canvas.current.style.visibility = "visible";
        frame = requestAnimationFrame(draw);
      }
    };
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
      cancelAnimationFrame(frame);
    };
  }, [still]);
  if (still) return null;
  return (
    <canvas
      ref={canvas}
      aria-hidden
      className="pointer-events-none invisible fixed inset-0 -z-10 size-full"
    />
  );
}

/** One frame: the paper, then every dot of the grid where the ripples running put it. */
function paint(
  shown: HTMLCanvasElement,
  pen: CanvasRenderingContext2D,
  running: Ripple[],
  now: number,
) {
  const width = window.innerWidth;
  const height = window.innerHeight;
  const scale = window.devicePixelRatio;
  if (shown.width !== width * scale || shown.height !== height * scale) {
    shown.width = width * scale;
    shown.height = height * scale;
  }
  pen.setTransform(scale, 0, 0, scale, 0, 0);
  // The theme's colours, as `bg-paper` and `bg-dots` draw them.
  const theme = getComputedStyle(shown);
  pen.globalAlpha = 1;
  pen.fillStyle = theme.getPropertyValue("--color-paper");
  pen.fillRect(0, 0, width, height);
  pen.globalAlpha = 0.4;
  pen.fillStyle = theme.getPropertyValue("--color-line");
  pen.beginPath();
  // Each ripple's front and strength this frame.
  const waves = running.map((ripple) => {
    const elapsed = now - ripple.start;
    const front = (SPEED * elapsed) / 1000;
    const calm = (1 - elapsed / RIPPLE_MS) ** 2;
    return {
      from: ripple.from,
      front,
      strength: calm / Math.sqrt(1 + front / SPREADING),
    };
  });
  // A row and a column past each edge, so that dots moved in from outside are drawn.
  for (let x = GRID / 2 - GRID; x < width + GRID; x += GRID) {
    for (let y = GRID / 2 - GRID; y < height + GRID; y += GRID) {
      let moveX = 0;
      let moveY = 0;
      let rise = 0;
      for (const wave of waves) {
        const { x: left, y: top, width: across, height: down } = wave.from;
        // The way out from the box, and how far out the dot is; a dot inside it stays.
        const outX = x < left ? x - left : Math.max(x - left - across, 0);
        const outY = y < top ? y - top : Math.max(y - top - down, 0);
        const out = Math.hypot(outX, outY);
        if (out === 0) continue;
        const behind = out - wave.front;
        const envelope = wave.strength * Math.exp(-((behind / PACKET) ** 2));
        if (envelope < 0.002) continue;
        const phase = (2 * Math.PI * behind) / WAVELENGTH;
        rise += envelope * Math.cos(phase);
        const sway = SHIFT * envelope * Math.sin(phase);
        moveX += (sway * outX) / out;
        moveY += (sway * outY) / out;
      }
      const radius = DOT * Math.max(1 + SWELL * rise, 0.3);
      pen.moveTo(x + moveX + radius, y + moveY);
      pen.arc(x + moveX, y + moveY, radius, 0, 2 * Math.PI);
    }
  }
  pen.fill();
}
