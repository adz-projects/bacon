// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import { ensureSyntaxTree } from '@codemirror/language';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { Footnotes } from '@/lib/footnotes';
import { EditorView } from '@codemirror/view';
import { checkableWord, matchCase, proseWordRanges, spellcheck } from './spellcheck';

/** The checkable words in `doc`, in order. */
function words(doc: string): string[] {
  const state = EditorState.create({
    doc,
    extensions: [markdown({ base: markdownLanguage, extensions: Footnotes })],
  });
  ensureSyntaxTree(state, doc.length, 1000);
  return proseWordRanges(state).map((r) => r.word);
}

describe('spellcheck: prose extraction', () => {
  it('pulls words from plain prose with their ranges', () => {
    const state = EditorState.create({
      doc: 'Hello world',
      extensions: [markdown({ base: markdownLanguage, extensions: Footnotes })],
    });
    ensureSyntaxTree(state, state.doc.length, 1000);
    expect(proseWordRanges(state)).toEqual([
      { from: 0, to: 5, word: 'Hello' },
      { from: 6, to: 11, word: 'world' },
    ]);
  });

  it('never checks code of any kind', () => {
    expect(words('see `inlinecode` now')).toEqual(['see', 'now']);
    expect(words('before\n\n```\nfencedword\n```\n\nafter')).toEqual(['before', 'after']);
    expect(words('before\n\n    indentedword\n\nafter')).toEqual(['before', 'after']);
  });

  it('checks link labels but never addresses, emails, reference ids or titles', () => {
    expect(words('see [the docs](https://example.com) now')).toEqual(['see', 'the', 'docs', 'now']);
    expect(words('visit https://example.com today')).toEqual(['visit', 'today']);
    expect(words('mail sarah@example.com soon')).toEqual(['mail', 'soon']);
    expect(words('[label](https://x.com "titleword") end')).toEqual(['label', 'end']);
    expect(words('see [the docs][refid]\n\n[refid]: https://example.com')).toEqual([
      'see',
      'the',
      'docs',
    ]);
  });

  it('checks footnote bodies but not the reference labels', () => {
    expect(words('text[^1] more\n\n[^1]: the footnote body')).toEqual([
      'text',
      'more',
      'the',
      'footnote',
      'body',
    ]);
  });

  it('skips HTML blocks and escapes', () => {
    expect(words('alpha\n\n<div>\nhtmlword\n</div>\n\nbeta')).toEqual(['alpha', 'beta']);
    expect(words('see \\*escaped\\* now')).toEqual(['see', 'escaped', 'now']);
  });

  it('rejects digits, acronyms and single letters', () => {
    expect(words('abc123 NASA I a regular word')).toEqual(['regular', 'word']);
    expect(words("don't stop")).toEqual(["don't", 'stop']);
  });

  it('keeps heading and table cell prose', () => {
    expect(words('# Heading word\n\nbody')).toEqual(['Heading', 'word', 'body']);
    expect(words('| cellword | other |\n| --- | --- |\n| alpha | beta |')).toEqual([
      'cellword',
      'other',
      'alpha',
      'beta',
    ]);
  });
});

describe('spellcheck: word shaping', () => {
  it('checkableWord trims apostrophes and rejects the uncheckable', () => {
    expect(checkableWord("'quoted'")).toBe('quoted');
    expect(checkableWord('rock’n’roll')).toBe('rock’n’roll');
    expect(checkableWord('v2')).toBeNull();
    expect(checkableWord('NASA')).toBeNull();
    expect(checkableWord('a')).toBeNull();
    expect(checkableWord('')).toBeNull();
    expect(checkableWord('Hello')).toBe('Hello');
  });

  it('skips shouted words, acronyms with a possessive or plural, and camelCase', () => {
    expect(checkableWord("DON'T")).toBeNull();
    expect(checkableWord('NASA’s')).toBeNull();
    expect(checkableWord("NASA'S")).toBeNull();
    expect(checkableWord('PDFs')).toBeNull();
    expect(checkableWord('iPhone')).toBeNull();
    expect(checkableWord('JavaScript')).toBeNull();
    expect(checkableWord('camelCase')).toBeNull();
    expect(checkableWord("it's")).toBe("it's");
    expect(checkableWord('Hellos')).toBe('Hellos');
  });

  it('matchCase dresses a suggestion like the word it replaces', () => {
    expect(matchCase('hello', 'world')).toBe('world');
    expect(matchCase('Hello', 'world')).toBe('World');
    expect(matchCase('HELLO', 'world')).toBe('WORLD');
    expect(matchCase('do’nt', "don't")).toBe('don’t');
  });

  it('disabling desktop spellcheck keeps the webview checker off unless Android fallback is requested', () => {
    const desktopOff = new EditorView({
      state: EditorState.create({ doc: 'hello', extensions: [spellcheck(false, false)] }),
    });
    expect(desktopOff.contentDOM.getAttribute('spellcheck')).toBe('false');
    desktopOff.destroy();

    const androidFallback = new EditorView({
      state: EditorState.create({ doc: 'hello', extensions: [spellcheck(false, true)] }),
    });
    expect(androidFallback.contentDOM.getAttribute('spellcheck')).toBe('true');
    androidFallback.destroy();
  });
});
