import type { ComponentType } from "react";
import { cn } from "@/shared/lib";

type Look = {
  icon: ComponentType<{ className?: string }>;
  label: string;
  showLabel?: boolean;
  className?: string;
};
type AsButton = Look & {
  href?: undefined;
  onClick?: () => void;
  disabled?: boolean;
};
type AsLink = Look & { href: string; download?: string };

const LOOK =
  "inline-flex items-center gap-2 rounded-md px-2 py-1.5 text-band outline-none transition hover:bg-paper focus-visible:ring-2 focus-visible:ring-brand active:scale-95 disabled:opacity-40";

/** A quiet toolbar button, an icon and its words; with `href`, a link that looks the same. */
export function IconButton(props: AsButton | AsLink) {
  const { icon: Icon, label, showLabel = true, className } = props;
  const content = (
    <>
      <Icon className="size-4" />
      {showLabel ? label : null}
    </>
  );
  if (props.href !== undefined) {
    return (
      <a
        href={props.href}
        download={props.download}
        aria-label={label}
        className={cn(LOOK, className)}
      >
        {content}
      </a>
    );
  }
  return (
    <button
      type="button"
      aria-label={label}
      onClick={props.onClick}
      disabled={props.disabled}
      className={cn(LOOK, className)}
    >
      {content}
    </button>
  );
}
