/** What the field holds: the address without its scheme (a pasted `https://` is dropped). */
export function withoutScheme(text: string): string {
  return text.trim().replace(/^https?:\/\//i, "");
}

/** The address the API takes: an absolute http(s) URL. */
export function toUrl(field: string): string {
  const rest = withoutScheme(field);
  return rest ? `https://${rest}` : "";
}
