import { describe, expect, it } from 'vitest';
import { extractHeadings, headingIndexAt } from './markdown';

const DOC = [
  '# Title',
  'intro',
  '',
  '## Part *one*',
  '```',
  '# not a heading',
  '```',
  '## [Linked](http://x.com) part ##',
  '#hashtag',
  '### Deep `code`',
].join('\n');

describe('extractHeadings', () => {
  it('finds headings in order with their levels and offsets', () => {
    const headings = extractHeadings(DOC);
    expect(headings.map((h) => [h.level, h.text])).toEqual([
      [1, 'Title'],
      [2, 'Part one'],
      [2, 'Linked part'],
      [3, 'Deep code'],
    ]);
    for (const h of headings) {
      expect(DOC.slice(h.from).startsWith('#')).toBe(true);
    }
    expect(DOC.slice(headings[1].from).startsWith('## Part')).toBe(true);
  });

  it('skips code fences, #tags and empty headings', () => {
    expect(extractHeadings('```\n# x\n```\n#tag\n# \ntext')).toEqual([]);
    expect(extractHeadings('')).toEqual([]);
  });
});

describe('headingIndexAt', () => {
  const headings = extractHeadings(DOC);

  it('picks the section a position is in', () => {
    expect(headingIndexAt(headings, 0)).toBe(0);
    expect(headingIndexAt(headings, headings[1].from)).toBe(1);
    expect(headingIndexAt(headings, headings[1].from - 1)).toBe(0);
    expect(headingIndexAt(headings, DOC.length)).toBe(3);
  });

  it('is -1 before the first heading', () => {
    const text = 'preface\n\n# First';
    const hs = extractHeadings(text);
    expect(headingIndexAt(hs, 2)).toBe(-1);
    expect(headingIndexAt(hs, text.length)).toBe(0);
  });
});
