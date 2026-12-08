import { AlertDialog } from "radix-ui";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { cn } from "@/shared/lib";
import { Button } from "./Button";

/** Asks before an action that cannot be taken back; `trigger` opens it. */
export function Confirm({
  trigger,
  title,
  body,
  action,
  onConfirm,
}: {
  trigger: ReactNode;
  title: string;
  body: ReactNode;
  action: string;
  onConfirm: () => void;
}) {
  const { t } = useTranslation("ui");
  return (
    <AlertDialog.Root>
      <AlertDialog.Trigger asChild>{trigger}</AlertDialog.Trigger>
      <AlertDialog.Portal>
        <AlertDialog.Overlay className="fixed inset-0 z-30 bg-band/30 data-[state=open]:animate-in data-[state=open]:fade-in-0 motion-reduce:animate-none" />
        <AlertDialog.Content
          className={cn(
            "fixed top-1/2 left-1/2 z-40 grid w-full max-w-md -translate-x-1/2 -translate-y-1/2 gap-4 rounded-xl bg-surface p-6 text-band shadow-2xl",
            "data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 motion-reduce:animate-none",
          )}
        >
          <AlertDialog.Title className="text-lead font-semibold">
            {title}
          </AlertDialog.Title>
          <AlertDialog.Description className="text-line">
            {body}
          </AlertDialog.Description>
          <div className="flex justify-end gap-2">
            <AlertDialog.Cancel className="rounded-md px-3 py-1.5 text-ui hover:bg-paper">
              {t("cancel")}
            </AlertDialog.Cancel>
            <AlertDialog.Action asChild>
              <Button onClick={onConfirm} className="bg-fail hover:bg-fail/90">
                {action}
              </Button>
            </AlertDialog.Action>
          </div>
        </AlertDialog.Content>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}
