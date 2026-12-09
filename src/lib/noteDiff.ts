import { diffLines, diffWordsWithSpace } from 'diff';

export interface DiffAddition {
  kind: 'add';
  from: number;
  to: number;
}

export interface DiffDeletion {
  kind: 'del';
  at: number;
  text: string;
}

export type DiffOp = DiffAddition | DiffDeletion;

export interface DiffSummary {
  ops: DiffOp[];
  addedWords: number;
  removedWords: number;
}

export interface TitleDiffPart {
  text: string;
  added?: boolean;
  removed?: boolean;
}

function countWords(text: string): number {
  const trimmed = text.trim();
  return trimmed ? trimmed.split(/\s+/).length : 0;
}

function nonSpaceLen(text: string): number {
  let n = 0;
  for (let i = 0; i < text.length; i++) {
    if (!/\s/.test(text[i])) n += 1;
  }
  return n;
}

function hasMultipleLines(text: string): boolean {
  const withoutTrailing = text.replace(/\n$/, '');
  return withoutTrailing.includes('\n');
}

function pushOp(ops: DiffOp[], next: DiffOp) {
  const prev = ops[ops.length - 1];
  if (prev && prev.kind === 'del' && next.kind === 'del' && prev.at === next.at) {
    prev.text += next.text;
    return;
  }
  if (prev && prev.kind === 'add' && next.kind === 'add' && prev.to === next.from) {
    prev.to = next.to;
    return;
  }
  ops.push(next);
}

/** Two-pass diff from `previous` to `current`: line-level alignment first, then
    word-level refinement within edited paragraphs so small edits stay inline
    while wholly rewritten multi-line sections remain readable blocks. */
export function computeNoteDiff(previous: string, current: string): DiffSummary {
  const prevNorm = previous.replace(/\r\n?/g, '\n');
  const currNorm = current.replace(/\r\n?/g, '\n');
  if (prevNorm === currNorm) {
    return { ops: [], addedWords: 0, removedWords: 0 };
  }

  const lineParts = diffLines(prevNorm, currNorm);
  const ops: DiffOp[] = [];
  let pos = 0;
  let addedWords = 0;
  let removedWords = 0;

  for (let i = 0; i < lineParts.length; i++) {
    const part = lineParts[i];
    if (!part.added && !part.removed) {
      pos += part.value.length;
      continue;
    }

    const next = lineParts[i + 1];
    if (part.removed && next?.added) {
      i += 1;
      const oldText = part.value;
      const newText = next.value;
      const wordParts = diffWordsWithSpace(oldText, newText);
      const bothMultiLine = hasMultipleLines(oldText) && hasMultipleLines(newText);
      let inline = !bothMultiLine;
      if (bothMultiLine) {
        let kept = 0;
        for (const w of wordParts) {
          if (!w.added && !w.removed) kept += nonSpaceLen(w.value);
        }
        const denom = Math.min(nonSpaceLen(oldText), nonSpaceLen(newText));
        inline = denom > 0 && kept / denom >= 0.25;
      }

      if (inline) {
        for (const w of wordParts) {
          if (w.removed) {
            pushOp(ops, { kind: 'del', at: pos, text: w.value });
            removedWords += countWords(w.value);
          } else if (w.added) {
            pushOp(ops, { kind: 'add', from: pos, to: pos + w.value.length });
            pos += w.value.length;
            addedWords += countWords(w.value);
          } else {
            pos += w.value.length;
          }
        }
      } else {
        pushOp(ops, { kind: 'del', at: pos, text: oldText });
        removedWords += countWords(oldText);
        pushOp(ops, { kind: 'add', from: pos, to: pos + newText.length });
        pos += newText.length;
        addedWords += countWords(newText);
      }
      continue;
    }

    if (part.removed) {
      pushOp(ops, { kind: 'del', at: pos, text: part.value });
      removedWords += countWords(part.value);
    } else if (part.added) {
      pushOp(ops, { kind: 'add', from: pos, to: pos + part.value.length });
      pos += part.value.length;
      addedWords += countWords(part.value);
    }
  }

  return { ops, addedWords, removedWords };
}

export function computeTitleDiff(previousTitle: string, currentTitle: string): TitleDiffPart[] {
  if (previousTitle === currentTitle) return [];
  return diffWordsWithSpace(previousTitle, currentTitle).map((p) => ({
    text: p.value,
    added: p.added,
    removed: p.removed,
  }));
}

/** Word-level inline diff between two snippets (for comment suggestion cards).
    Wholly rewritten multi-line passages fall back to a clean old/new block. */
export function computeInlineDiff(previous: string, current: string): TitleDiffPart[] {
  const prevNorm = previous.replace(/\r\n?/g, '\n');
  const currNorm = current.replace(/\r\n?/g, '\n');
  if (prevNorm === currNorm) return [];
  const parts = diffWordsWithSpace(prevNorm, currNorm);
  if (hasMultipleLines(prevNorm) && hasMultipleLines(currNorm)) {
    let kept = 0;
    for (const p of parts) {
      if (!p.added && !p.removed) kept += nonSpaceLen(p.value);
    }
    const denom = Math.min(nonSpaceLen(prevNorm), nonSpaceLen(currNorm));
    if (denom === 0 || kept / denom < 0.25) {
      return [{ text: prevNorm, removed: true }, { text: '\n' }, { text: currNorm, added: true }];
    }
  }
  return parts.map((p) => ({
    text: p.value,
    added: p.added,
    removed: p.removed,
  }));
}

/** One change the user can take back: replacing `from..to` of the current
    text with `insert` restores the earlier text there. */
export interface DiffHunk {
  from: number;
  to: number;
  insert: string;
}

/** Groups diff ops that touch into hunks: a deletion beside an addition is
    one replacement, so undoing it puts the old words back in place of the
    new ones. Positions are in the current text, in order. */
export function diffHunks(ops: DiffOp[]): DiffHunk[] {
  const hunks: DiffHunk[] = [];
  for (const op of ops) {
    const last = hunks[hunks.length - 1];
    if (op.kind === 'add') {
      if (last && last.to === op.from) last.to = op.to;
      else hunks.push({ from: op.from, to: op.to, insert: '' });
    } else if (last && last.to === op.at) {
      last.insert += op.text;
    } else {
      hunks.push({ from: op.at, to: op.at, insert: op.text });
    }
  }
  return hunks;
}

/** Undoes one hunk in `current`, returning the text with only that change
    taken back. */
export function revertHunk(current: string, hunk: DiffHunk): string {
  return current.slice(0, hunk.from) + hunk.insert + current.slice(hunk.to);
}
