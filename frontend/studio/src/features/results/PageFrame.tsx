import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { withBase } from "./views";

/**
 * A page's HTML drawn as a browser draws it, in a sandboxed frame: none of its scripts runs, it
 * reaches nothing of the studio, and a link it holds opens in a new tab. Its relative addresses
 * (style sheets, images) resolve against the page's own address. Page content is untrusted. It
 * fills the height left in its column and scrolls the page inside itself.
 */
export function PageFrame({
  html,
  address,
}: {
  html: string;
  address: string;
}) {
  const { t } = useTranslation("results");
  const document = useMemo(() => withBase(html, address), [html, address]);
  // A page draws on a white canvas, as a browser shows it, whatever the console's theme.
  return (
    <iframe
      title={t("artifact.pageTitle")}
      srcDoc={document}
      sandbox="allow-popups allow-popups-to-escape-sandbox"
      referrerPolicy="no-referrer"
      className="min-h-64 w-full flex-1 rounded-lg border border-line/20 bg-white"
    />
  );
}
