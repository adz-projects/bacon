import { describe, expect, it } from 'vitest';
import {
  BOLD,
  CODE,
  ITALIC,
  STRIKE,
  charOf,
  readRuns,
  runsToMarkdown,
  sameRuns,
  visibleOf,
  writeRuns,
  textOf,
  type RunChar,
  type RunLink,
} from './runs';

const show = (md: string) =>
  readRuns(md)
    .chars.map((c) => `${c.vis || '□'}${c.fmt || ''}${c.link ? 'L' : ''}`)
    .join(' ');

/** Characters from a list of [text, format] parts. */
const line = (...parts: [string, number, (RunLink | null)?][]): RunChar[] =>
  parts.flatMap(([text, fmt, link]) => [...text].map((ch) => charOf(ch, fmt, link ?? null, true)));

describe('reading a line', () => {
  it('leaves only what the reader sees', () => {
    expect(visibleOf(readRuns('a **b _c_** ~~d~~ `e*` [f](u) \\*g &amp; &nope;').chars)).toBe(
      'a b c d e* f *g & &nope;'
    );
    expect(show('**b**')).toBe('b1');
    expect(show('[x](u)')).toBe('xL');
    expect(show('H<sub>2</sub>O')).toBe('H 216 O');
  });

  it('reads formats that touch punctuation or sit inside a word', () => {
    for (const md of ['**Note:**this', 'say**“hi”**now', 'fn**(x)**y', 'un~~(x)~~y'])
      expect(visibleOf(readRuns(md).chars)).toBe(md.replace(/\*\*|~~/g, ''));
  });

  it('leaves arithmetic and snake_case alone', () => {
    for (const md of ['a*(b+c)*d', 'my_long_name', '2 * 3 * 4', 'f(*args, **kwargs)'])
      expect(visibleOf(readRuns(md).chars)).toBe(md);
  });
});

describe('writing a line', () => {
  const L = { open: '[', close: '](u)' };
  const cases: [RunChar[], string][] = [
    [line(['un', 0], ['believ', ITALIC], ['able', 0]), 'un*believ*able'],
    [line(['one', ITALIC], [' two', 0]), '_one_ two'],
    [line(['one ', BOLD], ['two', BOLD]), '**one two**'],
    [line(['two ', BOLD]), '**two** '],
    [line(['a', 0], [' b', BOLD]), 'a **b**'],
    [line(['one ', ITALIC], ['two', ITALIC | BOLD], [' three', BOLD]), '_one **two**_ **three**'],
    [line(['our site', BOLD, L]), '**[our site](u)**'],
    [line(['our ', 0, L], ['site', BOLD, L], [' now', BOLD]), '[our **site**](u) **now**'],
    [line(['C:\\', 0], ['.ssh', BOLD]), 'C:\\\\**.ssh**'],
    [line(['a`b', CODE]), '``a`b``'],
  ];
  it.each(cases.map(([chars, want]) => ({ chars, want })))('$want', ({ chars, want }) => {
    expect(runsToMarkdown(chars)).toBe(want);
  });

  it('reads back exactly what it wrote, for any mixture of formats', () => {
    // A small repeatable generator: the same lines every run.
    let seed = 20261221;
    const rand = (n: number) => {
      seed = (seed + 0x6d2b79f5) | 0;
      let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) % n;
    };
    const texts = [
      'a',
      'word',
      ' ',
      '.',
      '“hi”',
      '(x)',
      'é',
      '*',
      '_',
      '\\',
      '2',
      ', ',
      'x y',
      '-',
    ];
    const links: (RunLink | null)[] = [null, null, null, L, { open: '[', close: '](v)' }];
    const failed: string[] = [];
    for (let n = 0; n < 4000; n++) {
      const parts: [string, number, RunLink | null][] = [];
      for (let k = 0; k < 2 + rand(5); k++) {
        const fmt = rand(3) === 0 ? 0 : rand(16);
        parts.push([texts[rand(texts.length)], fmt, links[rand(links.length)]]);
      }
      const chars = line(...parts);
      const pieces = writeRuns(chars);
      if (!pieces) {
        failed.push(JSON.stringify(parts.map(([t, f, l]) => [t, f, l?.close ?? ''])));
        continue;
      }
      const again = readRuns(textOf(pieces)).chars;
      expect(visibleOf(again)).toBe(visibleOf(chars));
      expect(sameRuns(again, readRuns(runsToMarkdown(again)).chars)).toBe(true);
    }
    expect(failed.length, failed.slice(0, 12).join('\n')).toBe(0);
  });

  it('strike keeps its spaces', () => {
    expect(runsToMarkdown(line(['a b', STRIKE]))).toBe('~~a b~~');
  });
});
