import { Globe } from "lucide-react";
import { useEffect, useState } from "react";
import { cn } from "@/shared/lib";

/** Where a site most often keeps its icon, tried in this order. */
const GUESSES = ["/favicon.ico", "/favicon.png", "/apple-touch-icon.png"];

/** Each origin's guess, made once while the studio is open: its icon's address, or null when none loaded. */
const found = new Map<string, Promise<string | null>>();

/** The icons guessed for an address: each usual place at its origin; none for an address that is not http(s). */
export function faviconGuesses(address: string): string[] {
  const origin = originOf(address);
  return origin ? GUESSES.map((path) => `${origin}${path}`) : [];
}

/**
 * The icon of an address's site: its usual places asked one after another, the first that loads
 * kept. An origin is guessed once; every later ask, even one made while it is guessed, shares it.
 */
export function findFavicon(address: string): Promise<string | null> {
  const origin = originOf(address);
  if (!origin) return Promise.resolve(null);
  let guess = found.get(origin);
  if (!guess) {
    guess = firstLoaded(faviconGuesses(address));
    found.set(origin, guess);
  }
  return guess;
}

/**
 * A site's icon, drawn once its guess is known; a plain globe in its place while it is guessed,
 * when none loads and when there is no address.
 */
export function Favicon({
  address,
  className,
}: {
  address: string | null;
  className?: string;
}) {
  const [icon, setIcon] = useState<{ address: string; src: string | null }>();
  useEffect(() => {
    if (!address) return;
    let current = true;
    findFavicon(address).then((src) => {
      if (current) setIcon({ address, src });
    });
    return () => {
      current = false;
    };
  }, [address]);
  const src = icon?.address === address ? icon.src : null;
  if (!src)
    return (
      <Globe
        aria-hidden
        strokeWidth={1.5}
        className={cn("size-4 shrink-0 text-line/70", className)}
      />
    );
  return (
    <img
      src={src}
      alt=""
      referrerPolicy="no-referrer"
      className={cn("size-4 shrink-0 rounded-sm object-contain", className)}
    />
  );
}

function originOf(address: string): string | null {
  try {
    const url = new URL(address);
    return url.protocol === "http:" || url.protocol === "https:"
      ? url.origin
      : null;
  } catch {
    return null;
  }
}

async function firstLoaded(sources: string[]): Promise<string | null> {
  for (const source of sources) {
    if (await loads(source)) return source;
  }
  return null;
}

function loads(source: string): Promise<boolean> {
  return new Promise((resolve) => {
    const image = new Image();
    image.referrerPolicy = "no-referrer";
    image.onload = () => resolve(true);
    image.onerror = () => resolve(false);
    image.src = source;
  });
}
