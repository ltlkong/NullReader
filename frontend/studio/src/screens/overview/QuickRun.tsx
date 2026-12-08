import { useState } from "react";
import { useNavigate } from "react-router";
import { type Mode, UrlBar } from "@/features/composer";

/**
 * The Playground's composer without its settings: a request typed here runs in the Playground,
 * which shows its result with every setting at hand.
 */
export function QuickRun() {
  const navigate = useNavigate();
  const [mode, setMode] = useState<Mode>("scrape");
  const [field, setField] = useState("");
  const [file, setFile] = useState<File | null>(null);
  return (
    <UrlBar
      mode={mode}
      onModeChange={setMode}
      value={field}
      onChange={setField}
      file={file}
      onFileChange={setFile}
      // A parse's file goes in the navigation's state too, which holds a file as it is.
      onRun={() =>
        navigate(`/playground?mode=${mode}`, { state: { field, file } })
      }
    />
  );
}
