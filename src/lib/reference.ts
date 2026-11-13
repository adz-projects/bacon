// Spotting a reference in the text the user selected: a DOI, an ISBN, or an
// author-and-title line. Pure; the Cite action uses it to decide whether to
// offer itself, and what to look up.

export type ReferenceKind = 'doi' | 'isbn' | 'text';

export interface ReferenceGuess {
  kind: ReferenceKind;
  /** What to look up: the DOI or ISBN as written, or the line of text. */
  value: string;
}

const DOI_RE = /^(?:doi:?\s*|https?:\/\/(?:dx\.)?doi\.org\/)?(10\.\d{4,9}\/\S+?)[.,;]?$/i;

/** ISBN-10 or ISBN-13 with a correct check digit. */
export function isValidIsbn(raw: string): boolean {
  const digits = raw.replace(/[-\s]/g, '').toUpperCase();
  if (/^\d{13}$/.test(digits)) {
    let sum = 0;
    for (let i = 0; i < 13; i++) sum += Number(digits[i]) * (i % 2 === 0 ? 1 : 3);
    return sum % 10 === 0;
  }
  if (/^\d{9}[\dX]$/.test(digits)) {
    let sum = 0;
    for (let i = 0; i < 10; i++) {
      const v = digits[i] === 'X' ? 10 : Number(digits[i]);
      sum += v * (10 - i);
    }
    return sum % 11 === 0;
  }
  return false;
}

/** Words that are not capitalised in a title or a name. */
const SMALL_WORDS = new Set([
  'a',
  'an',
  'the',
  'and',
  'or',
  'of',
  'in',
  'on',
  'at',
  'to',
  'for',
  'by',
  'with',
  'from',
  'as',
  'de',
  'la',
  'le',
  'van',
  'von',
  'der',
  'den',
  'du',
  'et',
  'al',
]);

/** A line of text without its list bullet, number, quote marker or emphasis marks. */
export function plainLine(line: string): string {
  return line
    .replace(/^\s*(?:>\s*|[-*+]\s+|\d+[.)]\s+)*/, '')
    .replace(/[*_`]/g, '')
    .trim();
}

/** Whether a line looks like "Author, A. (2020). Title" / "Title by Author" /
    "Author – Title" rather than ordinary prose. The strongest sign is that it
    stands alone on its own line, which the caller has already established. */
function looksLikeCitationLine(text: string): boolean {
  if (text.length < 12 || text.length > 300) return false;
  const words = text.split(/\s+/);
  if (words.length < 3 || words.length > 40) return false;
  if (/^[#]/.test(text) || /[?!]$/.test(text)) return false;
  if (!/^["“'‘([\p{Lu}]/u.test(text)) return false;
  if (/^(?:https?:\/\/|www\.)\S+$/i.test(text) || /^\S+@\S+$/.test(text)) return false;
  // Several sentences in a row read as a paragraph, not a reference.
  if ((text.match(/[.!?]\s+[A-Z]/g) ?? []).length > 2) return false;

  const significant = words.filter((w) => w.length > 3 && !SMALL_WORDS.has(w.toLowerCase()));
  const capitalised = significant.filter((w) => /^["“'‘(]?\p{Lu}/u.test(w)).length;
  const signals = [
    significant.length > 0 && capitalised / significant.length >= 0.5, // Title Case, names
    /\b(?:1[5-9]\d\d|20\d\d)\b/.test(text), // a year
    /\s(?:by|[-–—])\s|:\s|\p{Lu}\p{Ll}+,\s+\p{Lu}/u.test(text), // "by", a dash, a subtitle, "Surname, A.", "Author, Title"
    /\b\p{Lu}\.(?:\s|$)/u.test(text), // an initial
  ].filter(Boolean).length;
  return signals >= 2;
}

/**
 * What the selection might be a reference to, or null if it is not one.
 * `lineText` is the whole line the selection is on: an author-and-title is
 * only recognised when the selection is that line (a list bullet or emphasis
 * around it is fine).
 */
export function guessReference(selection: string, lineText: string): ReferenceGuess | null {
  const text = selection.trim();
  if (!text || text.length > 400 || text.includes('\n')) return null;

  const doi = text.match(DOI_RE);
  if (doi) return { kind: 'doi', value: doi[1] };

  const withoutLabel = text.replace(/^ISBN(?:-?1[03])?[:\s]*/i, '');
  if (/^[\dXx][\dXx\s-]{8,16}$/.test(withoutLabel) && isValidIsbn(withoutLabel)) {
    return { kind: 'isbn', value: withoutLabel };
  }

  const alone = plainLine(lineText) === plainLine(text);
  if (alone && looksLikeCitationLine(plainLine(text))) return { kind: 'text', value: text };
  return null;
}
