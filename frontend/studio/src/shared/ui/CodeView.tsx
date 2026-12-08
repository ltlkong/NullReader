import { html } from "@codemirror/lang-html";
import { json } from "@codemirror/lang-json";
import { markdown } from "@codemirror/lang-markdown";
import { xml } from "@codemirror/lang-xml";
import { yaml } from "@codemirror/lang-yaml";
import type { Extension } from "@codemirror/state";
import CodeMirror from "@uiw/react-codemirror";
import { useDarkRoot } from "@/shared/lib";
import type { Language } from "./language";

const LANGUAGES: Record<Language, () => Extension[]> = {
  json: () => [json()],
  yaml: () => [yaml()],
  html: () => [html()],
  xml: () => [xml()],
  markdown: () => [markdown()],
  text: () => [],
};

/**
 * A text in CodeMirror, coloured by its language: it draws only the lines in view, so a text of
 * megabytes opens at once. Editable when given `onChange`, else read only. Loaded on first use
 * (`Code`, `Editor`).
 */
export default function CodeView({
  value,
  onChange,
  language,
  height,
  maxHeight,
}: {
  value: string;
  onChange?: (value: string) => void;
  language: Language;
  height?: string;
  maxHeight?: string;
}) {
  const editable = onChange !== undefined;
  const dark = useDarkRoot();
  return (
    <CodeMirror
      value={value}
      onChange={onChange}
      editable={editable}
      readOnly={!editable}
      theme={dark ? "dark" : "light"}
      extensions={LANGUAGES[language]()}
      basicSetup={{
        foldGutter: true,
        highlightActiveLine: editable,
        highlightActiveLineGutter: editable,
      }}
      height={height}
      maxHeight={maxHeight}
      className="overflow-hidden rounded-md border border-line/30 text-ui [&_.cm-editor]:h-full"
      style={height === "100%" ? { height: "100%" } : undefined}
    />
  );
}
