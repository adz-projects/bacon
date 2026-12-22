// Pure helpers for Bacon's spellcheck context menu inside plain textareas
// (comment replies, writing partner, Ask, folder chat). Kept separate from
// `editor/spellcheck.ts` so chat composers never pull CodeMirror in.

export interface TextWordRange {
  from: number;
  to: number;
  word: string;
}

const TOKEN = /[\p{L}\p{N}]+(?:['’][\p{L}\p{N}]+)*/gu;

/** Same rules as the note editor: skip digits, single letters, ALL-CAPS
    acronyms (including possessives/plurals), and camelCase identifiers. */
export function checkableTextareaWord(token: string): string | null {
  if (/\p{N}/u.test(token)) return null;
  const word = token.replace(/^['’]+|['’]+$/g, '');
  if (word.length < 2) return null;
  const stem = word.replace(/(?:['’][sS]|(?<=\p{Lu}{2})s)$/u, '');
  if (stem === stem.toUpperCase() && stem !== stem.toLowerCase()) return null;
  if (/\p{Ll}\p{Lu}/u.test(word)) return null;
  return word;
}

/** Match the case (and curly apostrophe style) of the word being replaced. */
export function matchWordCase(original: string, suggestion: string): string {
  let out = original.includes('’') ? suggestion.replace(/'/g, '’') : suggestion;
  const letters = original.replace(/[^a-zA-Z\p{L}]/gu, '');
  if (
    letters.length > 1 &&
    letters === letters.toUpperCase() &&
    letters !== letters.toLowerCase()
  ) {
    out = out.toUpperCase();
  } else if (
    original[0] &&
    original[0] === original[0].toUpperCase() &&
    original[0] !== original[0].toLowerCase() &&
    out[0]
  ) {
    out = out[0].toUpperCase() + out.slice(1);
  }
  return out;
}

/** Find the checkable word at the textarea caret (or a single-word selection). */
export function wordRangeAt(
  text: string,
  selectionStart: number,
  selectionEnd: number
): TextWordRange | null {
  if (!text) return null;

  // If the user selected a single word, check that exact word.
  if (selectionEnd > selectionStart) {
    const slice = text.slice(selectionStart, selectionEnd);
    const trimmed = slice.trim();
    if (trimmed && !/\s/.test(trimmed)) {
      const m = trimmed.match(/^[\p{L}\p{N}]+(?:['’][\p{L}\p{N}]+)*$/u);
      if (m) {
        const word = checkableTextareaWord(m[0]);
        if (word) {
          const leadInSlice = slice.indexOf(trimmed);
          const leadApos = m[0].length - m[0].replace(/^['’]+/, '').length;
          const from = selectionStart + leadInSlice + leadApos;
          return { from, to: from + word.length, word };
        }
      }
    }
    return null;
  }

  const pos = Math.max(0, Math.min(selectionStart, text.length));
  for (const m of text.matchAll(TOKEN)) {
    const start = m.index ?? 0;
    const end = start + m[0].length;
    if (pos < start || pos > end) continue;
    const word = checkableTextareaWord(m[0]);
    if (!word) return null;
    const lead = m[0].length - m[0].replace(/^['’]+/, '').length;
    const from = start + lead;
    return { from, to: from + word.length, word };
  }
  return null;
}

/** Replace `[from, to]` in `text` with `replacement` and return the new text and caret. */
export function replaceRange(
  text: string,
  from: number,
  to: number,
  replacement: string
): { value: string; caret: number } {
  return {
    value: text.slice(0, from) + replacement + text.slice(to),
    caret: from + replacement.length,
  };
}
