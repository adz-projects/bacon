import { describe, expect, it } from 'vitest';
import { baconMarkdown, DEF_MARK } from './footnotes';

function names(text: string): string[] {
  const out: string[] = [];
  baconMarkdown.parse(text).iterate({
    enter: (n) => {
      out.push(n.name);
    },
  });
  return out;
}

describe('footnote syntax', () => {
  it('parses a reference', () => {
    expect(names('see[^1] here')).toContain('FootnoteReference');
  });

  it('leaves code spans and escaped brackets alone', () => {
    expect(names('`[^1]`')).not.toContain('FootnoteReference');
    expect(names('\\[^1]')).not.toContain('FootnoteReference');
  });

  it('does not parse a reference inside a link label', () => {
    expect(names('[a[^1]b](https://x.com)')).not.toContain('FootnoteReference');
  });

  it('empty and bracketed labels are not footnotes', () => {
    expect(names('see[^] here')).not.toContain('FootnoteReference');
    expect(names('see[^a[b] here')).not.toContain('FootnoteReference');
  });

  it('parses a definition with its marker', () => {
    const n = names('[^1]: the note');
    expect(n).toContain('FootnoteDefinition');
    expect(n).toContain('FootnoteMark');
  });

  it('a definition spans its indented continuation lines, not the paragraph after', () => {
    const tree = baconMarkdown.parse('[^1]: one\n  two\n\nafter');
    let defTo = -1;
    let paragraphs = 0;
    tree.iterate({
      enter: (n) => {
        if (n.name === 'FootnoteDefinition') defTo = n.to;
        if (n.name === 'Paragraph') paragraphs += 1;
      },
    });
    expect(defTo).toBe('[^1]: one\n  two'.length);
    expect(paragraphs).toBe(1);
  });

  it('a flush-left line ends the definition', () => {
    const tree = baconMarkdown.parse('[^1]: one\ntwo');
    let defTo = -1;
    let paragraphs = 0;
    tree.iterate({
      enter: (n) => {
        if (n.name === 'FootnoteDefinition') defTo = n.to;
        if (n.name === 'Paragraph') paragraphs += 1;
      },
    });
    expect(defTo).toBe('[^1]: one'.length);
    expect(paragraphs).toBe(1);
  });

  it('inline formatting inside a definition is parsed', () => {
    expect(names('[^1]: a _word_ and [a](https://x.com)')).toContain('Emphasis');
    expect(names('[^1]: a _word_ and [a](https://x.com)')).toContain('Link');
  });

  it('a definition may start right under a paragraph', () => {
    const doc = 'para\n[^1]: note';
    const tree = baconMarkdown.parse(doc);
    let paragraph = '';
    let defFrom = -1;
    tree.iterate({
      enter: (n) => {
        if (n.name === 'Paragraph') paragraph = doc.slice(n.from, n.to);
        if (n.name === 'FootnoteDefinition') defFrom = n.from;
      },
    });
    expect(paragraph).toBe('para');
    expect(defFrom).toBe(5);
  });

  it('a plain link reference is still a link reference', () => {
    expect(names('[foo]: /url')).toContain('LinkReference');
    expect(names('[foo]: /url')).not.toContain('FootnoteDefinition');
  });

  it('a definition wins over a link reference of the same shape', () => {
    expect(names('[^1]: /url')).toContain('FootnoteDefinition');
  });

  it('a definition inside a quote never swallows the line after the quote', () => {
    const doc = '> [^1]: note\nplain';
    const tree = baconMarkdown.parse(doc);
    let defTo = -1;
    let quoteTo = -1;
    let paragraph = '';
    tree.iterate({
      enter: (n) => {
        if (n.name === 'FootnoteDefinition') defTo = n.to;
        if (n.name === 'Blockquote') quoteTo = n.to;
        if (n.name === 'Paragraph') paragraph = doc.slice(n.from, n.to);
      },
    });
    expect(defTo).toBeGreaterThan(-1);
    expect(defTo).toBeLessThanOrEqual(quoteTo);
    expect(paragraph).toBe('plain');
  });

  it('the marker regex captures the label and the space after the colon', () => {
    const m = DEF_MARK.exec('[^note]: text');
    expect(m?.[1]).toBe('note');
    expect(m?.[0]).toBe('[^note]: ');
  });
});
