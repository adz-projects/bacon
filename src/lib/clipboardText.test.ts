// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import {
  htmlHasFormatting,
  htmlToInlineMarkdown,
  htmlToMarkdown,
  markdownToPlain,
} from './clipboardText';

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

  it('tables become tab-separated rows, the delimiter row gone, cell marks stripped', () => {
    expect(markdownToPlain('| a | b |\n| --- | --- |\n| **c** | [d](https://x.com) |')).toBe(
      'a\tb\nc\td (https://x.com)'
    );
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

  it('pastes an HTML table as a pipe table, keeping alignment', () => {
    const html =
      '<table><tr><th>A</th><th align="center">B</th></tr><tr><td>1</td><td>**2**</td></tr></table>';
    expect(htmlToMarkdown(html)).toBe(
      '| A   | B         |\n| --- | :-------: |\n| 1   | \\*\\*2\\*\\* |'
    );
  });

  it('reads Word list paragraphs (mso-list) as nested lists', () => {
    const html =
      '<p style="mso-list:l0 level1 lfo1"><span style="mso-list:Ignore">·<span>&nbsp;</span></span>one</p>' +
      '<p style="mso-list:l0 level2 lfo1"><span style="mso-list:Ignore">o<span>&nbsp;</span></span>two</p>' +
      '<p style="mso-list:l0 level1 lfo1"><span style="mso-list:Ignore">1.<span>&nbsp;</span></span>three</p>';
    expect(htmlToMarkdown(html)).toBe('- one\n  - two\n1. three');
  });

  it('keeps an ordered list’s start number', () => {
    expect(htmlToMarkdown('<ol start="5"><li>five</li><li>six</li></ol>')).toBe('5. five\n6. six');
  });
});

describe('pasting HTML into a table cell', () => {
  it('keeps inline formatting and links on one line', () => {
    const html = '<b>bold</b> and <i>it</i> with <a href="https://x.com">a link</a>';
    expect(htmlToInlineMarkdown(html)).toBe('**bold** and _it_ with [a link](https://x.com)');
  });

  it('block boundaries become spaces, never newlines', () => {
    expect(htmlToInlineMarkdown('<p>one</p><p>two</p>')).toBe('one two');
    expect(htmlToInlineMarkdown('one<br>two')).toBe('one two');
  });

  it('stray markup characters stay literal', () => {
    expect(htmlToInlineMarkdown('<span>2*3</span>')).toBe('2\\*3');
  });
});

describe('telling formatted HTML from a plain-text wrapper', () => {
  it('recognizes formatting and structure', () => {
    expect(htmlHasFormatting('<b>x</b>')).toBe(true);
    expect(htmlHasFormatting('<span style="font-weight:700">x</span>')).toBe(true);
    expect(htmlHasFormatting('<h1>x</h1>')).toBe(true);
    expect(htmlHasFormatting('<a href="https://x.com">x</a>')).toBe(true);
  });

  it('a plain wrapper carries no formatting: its text is markdown source', () => {
    expect(htmlHasFormatting('<span>**a**</span>')).toBe(false);
    expect(htmlHasFormatting('<div>line</div>')).toBe(false);
    expect(htmlHasFormatting('**a**')).toBe(false);
  });
});
