import type {
  InputHTMLAttributes,
  ReactNode,
  SelectHTMLAttributes,
  TextareaHTMLAttributes,
} from "react";
import { cn } from "@/shared/lib";

const BOX =
  "rounded-md border border-line/40 bg-surface px-2.5 py-1.5 outline-none transition-colors focus:border-brand";

/** A labelled input. */
export function Field({
  label,
  hint,
  className,
  ...rest
}: InputHTMLAttributes<HTMLInputElement> & {
  label: string;
  hint?: ReactNode;
}) {
  return (
    <label className="grid gap-1 text-ui">
      <span className="text-line">{label}</span>
      <input className={cn(BOX, className)} {...rest} />
      {hint ? <span className="text-note text-line">{hint}</span> : null}
    </label>
  );
}

/** A labelled text of several lines. */
export function TextAreaField({
  label,
  hint,
  className,
  ...rest
}: TextareaHTMLAttributes<HTMLTextAreaElement> & {
  label: string;
  hint?: ReactNode;
}) {
  return (
    <label className="grid gap-1 text-ui">
      <span className="text-line">{label}</span>
      <textarea
        className={cn(BOX, "min-h-16 resize-y font-mono", className)}
        {...rest}
      />
      {hint ? <span className="text-note text-line">{hint}</span> : null}
    </label>
  );
}

/** A labelled box to tick. */
export function CheckField({
  label,
  checked,
  onChange,
}: {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="flex cursor-pointer items-center gap-2 text-ui">
      <input
        type="checkbox"
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
        className="size-4 accent-brand"
      />
      <span>{label}</span>
    </label>
  );
}

/** A labelled list of options: each its value alone, or a value with its label. */
export function SelectField({
  label,
  options,
  className,
  ...rest
}: SelectHTMLAttributes<HTMLSelectElement> & {
  label: string;
  options: readonly (string | { value: string; label: string })[];
}) {
  return (
    <label className="grid gap-1 text-ui">
      <span className="text-line">{label}</span>
      <select className={cn(BOX, className)} {...rest}>
        {options.map((option) =>
          typeof option === "string" ? (
            <option key={option}>{option}</option>
          ) : (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ),
        )}
      </select>
    </label>
  );
}
