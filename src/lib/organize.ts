/** The fence Ask everything writes its library changes in (`organize.rs`). */
const FENCE = '```bacon-actions';

/** An answer as shown: without its `bacon-actions` block — the changes are
    listed under the answer instead. Also hides a block still streaming in. */
export function stripActionsBlock(text: string): string {
  const start = text.indexOf(FENCE);
  if (start < 0) return text;
  const close = text.indexOf('```', start + FENCE.length);
  const head = text.slice(0, start).trimEnd();
  const tail = close < 0 ? '' : text.slice(close + 3).trimStart();
  return head && tail ? `${head}\n\n${tail}` : head || tail;
}
