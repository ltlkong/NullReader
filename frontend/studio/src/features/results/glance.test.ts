import { expect, test } from "vitest";
import { splitGlance } from "./glance";

test("the glance is read off the top, the Markdown after it kept", () => {
  const { glance, body } = splitGlance(
    "---\ntitle: 'A: b'\nwords: 3\nsections:\n  - One\n---\n\n# One\n",
  );
  expect(glance).toEqual({ title: "A: b", words: 3, sections: ["One"] });
  expect(body).toBe("\n# One\n");
});

test("Markdown with no glance, or one that is not YAML, is kept whole", () => {
  expect(splitGlance("# One\n")).toEqual({ body: "# One\n" });
  expect(splitGlance("---\n: [\n---\nx")).toEqual({ body: "---\n: [\n---\nx" });
});
