/** The fences Ask writes that are Bacon's to read, never the user's: its
    library changes (`organize.rs`) and a request to read more documents
    (`read_more.rs`). */
const FENCES = ['```bacon-actions', '```bacon-read'];

function stripFence(text: string, fence: string): string {
  const start = text.indexOf(fence);
  if (start < 0) return text;
  const close = text.indexOf('```', start + fence.length);
  const head = text.slice(0, start).trimEnd();
  const tail = close < 0 ? '' : text.slice(close + 3).trimStart();
  return head && tail ? `${head}\n\n${tail}` : head || tail;
}

/** An answer as shown: without its `bacon-actions` block — the changes are
    listed under the answer instead — or its `bacon-read` request. Also hides
    a block still streaming in. */
export function stripActionsBlock(text: string): string {
  return FENCES.reduce(stripFence, text);
}
