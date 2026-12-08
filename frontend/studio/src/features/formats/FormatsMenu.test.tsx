import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { ApiProvider } from "@/api";
import { FormatsMenu } from "./FormatsMenu";

afterEach(() => vi.unstubAllGlobals());

function Harness() {
  const [selected, setSelected] = useState(["markdown"]);
  return <FormatsMenu selected={selected} onChange={setSelected} />;
}

test("the menu lists the running system's formats and counts the chosen ones", async () => {
  const spec = (format: string) => ({
    format,
    extension: "x",
    content_type: "text/plain",
    text: true,
  });
  const view = {
    formats: [spec("markdown"), spec("html")],
    scrapers: [],
    parsers: [],
    limits: { default_formats: [], max_actions: 1 },
  };
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => Response.json(view)),
  );
  render(<Harness />, { wrapper: ApiProvider });
  fireEvent.click(screen.getByRole("button", { name: /output/i }));
  const html = await screen.findByLabelText("html");
  expect(screen.getByLabelText("markdown")).toBeChecked();
  fireEvent.click(html);
  await waitFor(() =>
    expect(screen.getByRole("button", { name: /output/i })).toHaveTextContent(
      "2",
    ),
  );
});
