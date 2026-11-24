/** `@` mentions in the chat composers: typing `@` and part of a title offers
    notes and sources; choosing one writes `@Title` into the message, and
    retrieval brings that document in whole (`library.rs`,
    `mentioned_documents`). Typing `@Title` by hand works the same. */

/** The longest stretch after `@` still read as a title being typed. */
const MAX_QUERY = 60;

export interface MentionQuery {
  /** Where the `@` is. */
  start: number;
  /** What was typed after it, up to the caret. */
  query: string;
}

/** The mention being typed at `caret`, if any: an `@` at the start or after a
    space or opening bracket, with no line break between it and the caret.
    `a@b` (an address) is not a mention. */
export function mentionAt(value: string, caret: number): MentionQuery | null {
  const before = value.slice(0, caret);
  const at = before.lastIndexOf('@');
  if (at < 0) return null;
  const query = before.slice(at + 1);
  if (query.length > MAX_QUERY || /[\n\r@]/.test(query)) return null;
  // A space right after the @ means it is not a mention.
  if (/^\s/.test(query)) return null;
  const prev = at > 0 ? before[at - 1] : '';
  if (prev && !/[\s([{"'“‘]/.test(prev)) return null;
  return { start: at, query };
}

/** `value` with the mention at `start…caret` replaced by `@title ` — and where
    the caret goes. */
export function insertMention(
  value: string,
  start: number,
  caret: number,
  title: string
): { value: string; caret: number } {
  const after = value.slice(caret);
  const inserted = `@${title}${after.startsWith(' ') ? '' : ' '}`;
  return {
    value: value.slice(0, start) + inserted + after,
    caret: start + inserted.length + (after.startsWith(' ') ? 1 : 0),
  };
}
