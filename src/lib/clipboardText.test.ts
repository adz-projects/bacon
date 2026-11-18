// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { htmlToMarkdown, markdownToPlain } from './clipboardText';

describe('copying out as plain text', () => {
  it('drops every mark', () => {
    expect(markdownToPlain('# Title\nSome **bold** and _it_ and ~~gone~~.')).toBe(
      'Title\nSome bold and it and gone.'
    );
  });

  it('keeps bullets as bullets and links as label (address)', () => {
    expect(markdownToPlain('- one\n- [docs](https://x.com)')).toBe('• one\n• docs (https://x.com)');
  });

  it('shows escaped characters plainly', () => {
    expect(markdownToPlain('2*3\\*4')).toBe('2*3*4');
  });
});

describe('pasting in HTML from another app', () => {
  it('keeps headings, bold, italic, links and lists', () => {
    const html =
      '<h2>Plan</h2><p>Some <b>bold</b> and <i>it</i> with <a href="https://x.com">a link</a>.</p>' +
      '<ul><li>one</li><li>two</li></ul><ol><li>first</li></ol>';
    expect(htmlToMarkdown(html)).toBe(
      '## Plan\nSome **bold** and _it_ with [a link](https://x.com).\n- one\n- two\n1. first'
    );
  });

  it('reads Word-style bold spans and keeps stray markup characters literal', () => {
    const html =
      '<p><span style="font-weight:700">Note</span>: 2*3 # not a heading</p><p># tag</p>';
    expect(htmlToMarkdown(html)).toBe('**Note**: 2\\*3 # not a heading\n\\# tag');
  });

  it('turns quotes into quote lines', () => {
    expect(htmlToMarkdown('<blockquote><p>said</p></blockquote>')).toBe('> said');
  });
});
