/** The one set of timings every animation uses, so that the studio moves as one. */
export const spring = { type: "spring", stiffness: 500, damping: 40 } as const;
export const fade = { duration: 0.18, ease: "easeOut" } as const;

/** How a popover or menu opens and closes (Radix's `data-state`, tw-animate-css). */
export const popIn =
  "data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[state=open]:slide-in-from-top-1 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 data-[state=closed]:zoom-out-95 motion-reduce:animate-none";
