import { type ComponentProps, useMemo } from "react";
import Markdown from "react-markdown";
import rehypeRaw from "rehype-raw";
import rehypeSanitize from "rehype-sanitize";
import remarkGfm from "remark-gfm";
import { GlanceCard } from "./GlanceCard";
import { splitGlance } from "./glance";

/** A page's links open beside the studio, never in its place. */
const PARTS = {
  a: (props: ComponentProps<"a">) => (
    <a {...props} target="_blank" rel="noreferrer" />
  ),
};

/** Markdown drawn as a page reads: its glance (the front matter) as a card, then the page. A page's
 * own HTML in it (`<sup>`, `<br>`) is drawn, sanitized: page content is untrusted. */
export default function MarkdownReader({ markdown }: { markdown: string }) {
  const { glance, body } = useMemo(() => splitGlance(markdown), [markdown]);
  return (
    <>
      {glance ? <GlanceCard glance={glance} /> : null}
      <article className="prose dark:prose-invert prose-headings:font-semibold prose-a:text-action mx-auto w-full max-w-3xl">
        <Markdown
          remarkPlugins={[remarkGfm]}
          rehypePlugins={[rehypeRaw, rehypeSanitize]}
          components={PARTS}
        >
          {body}
        </Markdown>
      </article>
    </>
  );
}
