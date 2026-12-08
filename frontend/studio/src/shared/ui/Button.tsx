import type { ButtonHTMLAttributes } from "react";
import { cn } from "@/shared/lib";

export function Button({
  className,
  type = "button",
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button
      type={type}
      className={cn(
        "rounded-md bg-action px-3 py-1.5 text-ui font-medium text-white hover:bg-brand-deep dark:hover:bg-brand disabled:opacity-50",
        className,
      )}
      {...rest}
    />
  );
}
