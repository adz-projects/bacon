import { describe, expect, it } from 'vitest';
import {
  hrefFor,
  markdownLink,
  normalizeHref,
  splitTrailingPunctuation,
  trailingAddress,
} from './linkify';

describe('hrefFor', () => {
  it('recognises web addresses, www addresses and emails', () => {
    expect(hrefFor('https://example.com/a?b=1')).toBe('https://example.com/a?b=1');
    expect(hrefFor('http://example.com')).toBe('http://example.com');
    expect(hrefFor('www.example.com')).toBe('https://www.example.com');
    expect(hrefFor('me@example.co.uk')).toBe('mailto:me@example.co.uk');
  });

  it('rejects ordinary words', () => {
    expect(hrefFor('hello')).toBeNull();
    expect(hrefFor('example.com')).toBeNull(); // no scheme or www: too easy to misfire
    expect(hrefFor('a@b')).toBeNull();
    expect(hrefFor('two words')).toBeNull();
  });
});

describe('normalizeHref', () => {
  it('adds the missing scheme', () => {
    expect(normalizeHref('example.com')).toBe('https://example.com');
    expect(normalizeHref(' me@example.com ')).toBe('mailto:me@example.com');
    expect(normalizeHref('https://x.org')).toBe('https://x.org');
    expect(normalizeHref('bacon-source:src_1')).toBe('bacon-source:src_1');
  });
});

describe('splitTrailingPunctuation', () => {
  it('keeps sentence punctuation out of the address', () => {
    expect(splitTrailingPunctuation('https://x.com.')).toEqual({
      core: 'https://x.com',
      trailing: '.',
    });
    expect(splitTrailingPunctuation('https://x.com/a')).toEqual({
      core: 'https://x.com/a',
      trailing: '',
    });
  });
});

describe('markdownLink', () => {
  it('writes a link and protects characters that would end it', () => {
    expect(markdownLink('site', 'https://x.com')).toBe('[site](https://x.com)');
    expect(markdownLink('w', 'https://en.wikipedia.org/wiki/A_(b)')).toBe(
      '[w](https://en.wikipedia.org/wiki/A_%28b%29)'
    );
    expect(markdownLink('a]b', 'https://x.com/a b')).toBe('[a\\]b](https://x.com/a%20b)');
  });
});

describe('trailingAddress', () => {
  it('finds an address ending at the cursor', () => {
    expect(trailingAddress('go to https://x.com')).toEqual({
      from: 6,
      to: 19,
      href: 'https://x.com',
    });
    expect(trailingAddress('write me@x.com')).toEqual({ from: 6, to: 14, href: 'mailto:me@x.com' });
  });

  it('leaves the punctuation after the address outside the link', () => {
    expect(trailingAddress('see https://x.com.')).toEqual({
      from: 4,
      to: 17,
      href: 'https://x.com',
    });
  });

  it('ignores text that is not an address or is already markdown', () => {
    expect(trailingAddress('hello world')).toBeNull();
    expect(trailingAddress('')).toBeNull();
    expect(trailingAddress('already [x](https://x.com')).toBeNull();
    expect(trailingAddress('in <https://x.com>')).toBeNull();
    expect(trailingAddress('code `https://x.com`')).toBeNull();
  });
});
