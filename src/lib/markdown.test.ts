import { describe, expect, it } from 'vitest';
import {
  applyStyleToLine,
  stripBlockPrefix,
  styleAtLine,
  separateParagraphs,
  toggleListPrefix,
  cursorAfterRestyle,
  blockAutoformat,
  headingNeedsSpace,
  blockPrefixEnd,
  wordCount,
  textStats,
} from './markdown';

describe('styleAtLine', () => {
  it('detects heading levels', () => {
    expect(styleAtLine('# Title\nbody', 0)).toEqual({ kind: 'heading', level: 1 });
    expect(styleAtLine('### Deep\nbody', 0)).toEqual({ kind: 'heading', level: 3 });
  });

  it('detects quotes, lists and body', () => {
    expect(styleAtLine('> quoted', 0)).toEqual({ kind: 'quote' });
    expect(styleAtLine('- item', 0)).toEqual({ kind: 'list', ordered: false });
    // A nested (indented) item is still a list item.
    expect(styleAtLine('- one\n  - two', 1)).toEqual({ kind: 'list', ordered: false });
    expect(styleAtLine('1. one\n   2. two', 1)).toEqual({ kind: 'list', ordered: true });
    expect(styleAtLine('2. item', 0)).toEqual({ kind: 'list', ordered: true });
    expect(styleAtLine('plain', 0)).toEqual({ kind: 'body' });
  });

  it('tracks fenced code across lines', () => {
    const text = 'before\n```js\ncode();\n```\nafter';
    expect(styleAtLine(text, 0)).toEqual({ kind: 'body' });
    expect(styleAtLine(text, 1)).toEqual({ kind: 'code' });
    expect(styleAtLine(text, 2)).toEqual({ kind: 'code' });
    expect(styleAtLine(text, 3)).toEqual({ kind: 'code' });
    expect(styleAtLine(text, 4)).toEqual({ kind: 'body' });
  });

  it('does not treat a heading inside a fence as a heading', () => {
    const text = '```\n# not a heading\n```';
    expect(styleAtLine(text, 1)).toEqual({ kind: 'code' });
  });
});

describe('applyStyleToLine', () => {
  it('replaces one block style with another', () => {
    expect(applyStyleToLine('## Old heading', { kind: 'quote' })).toBe('> Old heading');
    expect(applyStyleToLine('> quoted', { kind: 'heading', level: 2 })).toBe('## quoted');
    expect(applyStyleToLine('- item', { kind: 'body' })).toBe('item');
    expect(applyStyleToLine('text', { kind: 'list', ordered: true })).toBe('1. text');
  });
});

describe('stripBlockPrefix', () => {
  it('strips every block marker', () => {
    expect(stripBlockPrefix('### heading')).toBe('heading');
    expect(stripBlockPrefix('> quote')).toBe('quote');
    expect(stripBlockPrefix('- bullet')).toBe('bullet');
    expect(stripBlockPrefix('12. ordered')).toBe('ordered');
  });
});

describe('toggleListPrefix', () => {
  it('adds bullets to plain lines', () => {
    expect(toggleListPrefix(['a', 'b'], false)).toEqual(['- a', '- b']);
  });

  it('removes bullets when every line has one', () => {
    expect(toggleListPrefix(['- a', '- b'], false)).toEqual(['a', 'b']);
  });

  it('numbers ordered lists sequentially', () => {
    expect(toggleListPrefix(['a', 'b', 'c'], true)).toEqual(['1. a', '2. b', '3. c']);
  });
});

describe('wordCount', () => {
  it('counts words, not markdown punctuation', () => {
    expect(wordCount('# Hello **world**')).toBe(2);
    expect(wordCount('')).toBe(0);
  });

  it('ignores fenced code blocks', () => {
    expect(wordCount('one two\n```\nthree four five\n```\nsix')).toBe(3);
  });

  it('counts a link by its label, never its address or footnote marker', () => {
    expect(wordCount('See [the docs](https://example.org/a-b-c)[^1].\n\n[^1]: A note.')).toBe(5);
  });

  it('keeps hyphenated, contracted and snake_case words whole', () => {
    expect(wordCount("A well-known folk-tale isn't my_var's fault")).toBe(6);
    expect(wordCount('un*believ*able and _this_')).toBe(3);
  });

  it('reads tables, lists and quotes as their text', () => {
    const md = '| Name | Year |\n| --- | --- |\n| Propp | 1928 |\n\n- one\n1. two\n> three';
    expect(wordCount(md)).toBe(7);
  });
});

describe('textStats', () => {
  it('counts characters and reading time from the readable text', () => {
    const stats = textStats('# Hi **there**');
    expect(stats).toEqual({ words: 2, characters: 8, charactersNoSpaces: 7, minutes: 1 });
    expect(textStats('').minutes).toBe(0);
    expect(textStats('word '.repeat(476)).minutes).toBe(2);
  });
});

describe('starting a style on an empty line', () => {
  it('a list on an empty line gets its marker', () => {
    expect(toggleListPrefix([''], false)).toEqual(['- ']);
    expect(toggleListPrefix([''], true)).toEqual(['1. ']);
  });

  it('puts the cursor after the new prefix, where the typing belongs', () => {
    expect(cursorAfterRestyle('', '# ', 0)).toBe(2);
    expect(cursorAfterRestyle('', '- ', 0)).toBe(2);
    // On a line with text it stays on the same word.
    expect(cursorAfterRestyle('hello', '## hello', 2)).toBe(5);
    expect(cursorAfterRestyle('# hello', 'hello', 7)).toBe(5);
  });

  it('formats a bare line-start marker, keeping a literal form for undo', () => {
    expect(blockAutoformat('*')).toEqual({ literal: '\\* ', formatted: '- ' });
    expect(blockAutoformat('  +')).toEqual({ literal: '  \\+ ', formatted: '  - ' });
    expect(blockAutoformat('-')).toEqual({ literal: '\\- ', formatted: '- ' });
    expect(blockAutoformat('##')).toEqual({ literal: '\\## ', formatted: '## ' });
    expect(blockAutoformat('>')).toEqual({ literal: '\\> ', formatted: '> ' });
    expect(blockAutoformat('3.')).toEqual({ literal: '3\\. ', formatted: '3. ' });
    expect(blockAutoformat('a *')).toBeNull();
    expect(blockAutoformat('**')).toBeNull();
    expect(blockAutoformat('  #')).toBeNull();
  });

  it('adds the missing space after heading hashes when text is typed', () => {
    expect(headingNeedsSpace('##', 'T')).toBe(true);
    // `#1` and `#tag` are text.
    expect(headingNeedsSpace('#', 'a')).toBe(false);
    expect(headingNeedsSpace('#', '1')).toBe(false);
    expect(headingNeedsSpace('######', '1')).toBe(true);
    expect(headingNeedsSpace('##', '#')).toBe(false);
    expect(headingNeedsSpace('##', ' ')).toBe(false);
    expect(headingNeedsSpace('#######', 'T')).toBe(false);
    expect(headingNeedsSpace(' ##', 'T')).toBe(false);
    expect(headingNeedsSpace('a ##', 'T')).toBe(false);
    expect(headingNeedsSpace('', 'T')).toBe(false);
  });

  it('measures a line’s block markup', () => {
    expect(blockPrefixEnd('# Title')).toBe(2);
    expect(blockPrefixEnd('> said')).toBe(2);
    expect(blockPrefixEnd('  - item')).toBe(4);
    expect(blockPrefixEnd('12. item')).toBe(4);
    expect(blockPrefixEnd('plain')).toBe(0);
  });
});

describe('switching a list keeps its shape', () => {
  it('nested items stay nested, numbered on their own', () => {
    expect(toggleListPrefix(['- a', '  - b', '  - c', '- d'], true)).toEqual([
      '1. a',
      '  1. b',
      '  2. c',
      '2. d',
    ]);
  });
  it('a checklist becomes a plain list, never a visible box', () => {
    expect(toggleListPrefix(['- [ ] one', '- [x] two'], false)).toEqual(['- one', '- two']);
  });
});

describe('paragraphs right under a list', () => {
  it('stand on their own for a renderer, and code is left alone', () => {
    expect(separateParagraphs('1. a\n2. b\npara\n1. c')).toBe('1. a\n2. b\n\npara\n1. c');
    expect(separateParagraphs('> q\ntext')).toBe('> q\n\ntext');
    expect(separateParagraphs('- a\n  more')).toBe('- a\n  more');
    expect(separateParagraphs('```\n- a\nb\n```')).toBe('```\n- a\nb\n```');
  });
});
