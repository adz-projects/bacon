// Recognising web addresses and email addresses in text, and writing them as
// markdown links. Pure functions; the editor decides where to apply them.

const URL_RE = /^(?:https?:\/\/|www\.)[^\s<>]+$/i;
const EMAIL_RE = /^[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+$/;

/** Characters that end a sentence rather than an address. */
const TRAILING = /[.,;:!?'")\]}]+$/;

export function isUrl(text: string): boolean {
  return URL_RE.test(text);
}

export function isEmail(text: string): boolean {
  return EMAIL_RE.test(text);
}

/** The target a link to this text should point at (adds `https://` to a bare
    `www.` address and `mailto:` to an email), or null when it is neither. */
export function hrefFor(text: string): string | null {
  const t = text.trim();
  if (isEmail(t)) return `mailto:${t}`;
  if (isUrl(t)) return /^https?:\/\//i.test(t) ? t : `https://${t}`;
  return null;
}

/** Anything the user typed in the link box: add a scheme to a bare domain or
    email, leave a full address (or `mailto:`/`bacon-source:`) alone. */
export function normalizeHref(input: string): string {
  const t = input.trim();
  if (/^[a-z][a-z0-9+.-]*:/i.test(t)) return t;
  if (isEmail(t)) return `mailto:${t}`;
  return `https://${t}`;
}

/** Split an address from the punctuation that follows it in prose
    ("see https://x.com." → address + "."). */
export function splitTrailingPunctuation(token: string): { core: string; trailing: string } {
  const match = token.match(TRAILING);
  if (!match) return { core: token, trailing: '' };
  return { core: token.slice(0, -match[0].length), trailing: match[0] };
}

/** A markdown link. Parentheses and spaces in the target would end it early,
    so they are percent-encoded. */
export function markdownLink(label: string, href: string): string {
  const target = href.replace(/ /g, '%20').replace(/\(/g, '%28').replace(/\)/g, '%29');
  // (Brackets already escaped stay as they are.)
  const text = label.replace(/\\.|[[\]]/g, (m) => (m.length > 1 ? m : `\\${m}`));
  return `[${text}](${target})`;
}

/** The address or email that ends right at the end of `before` (the text
    left of the cursor on this line), if any: what to convert into a link as
    the user types a space or presses Enter after it. */
export function trailingAddress(before: string): { from: number; to: number; href: string } | null {
  const start = before.search(/\S+$/);
  if (start < 0) return null;
  const token = before.slice(start);
  // Already part of markdown syntax (a link target, an autolink, a code span).
  if (/^[([<`]|[\]`]$/.test(token) || token.includes('](')) return null;
  const { core } = splitTrailingPunctuation(token);
  const href = hrefFor(core);
  if (!href) return null;
  // Only the address itself: sentence punctuation after it stays outside the link.
  return { from: start, to: start + core.length, href };
}
