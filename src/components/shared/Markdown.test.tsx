// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import Markdown from './Markdown';

function render(text: string): HTMLElement {
  const host = document.createElement('div');
  document.body.appendChild(host);
  act(() => {
    createRoot(host).render(<Markdown text={text} />);
  });
  return host;
}

describe('markdown as HTML (what a copy carries out)', () => {
  it('each line of a paragraph is a paragraph of its own on the clipboard', () => {
    const text = 'One **bold\nacross**.\nSecond line.\n\nThird.\n\n```\nc1\nc2\n```';
    const html = renderToStaticMarkup(<Markdown text={text} linesAsParagraphs />);
    expect(html).toContain('<p>One <strong>bold\nacross</strong>.</p><p>Second line.</p>');
    expect(html).toContain('<p>Third.</p>');
    expect(html).toContain('<code>c1\nc2</code>');
    // Elsewhere a paragraph's lines stay one paragraph, as markdown reads them.
    expect(renderToStaticMarkup(<Markdown text={'a\nb'} />)).toContain('<p>a\nb</p>');
  });

  it('task items carry a box glyph and no bullet', () => {
    const host = render('- [ ] todo\n- [x] done');
    const items = Array.from(host.querySelectorAll('li'));
    expect(items[0].textContent).toContain('☐');
    expect(items[0].textContent).toContain('todo');
    expect(items[0].style.listStyle).toBe('none');
    expect(items[1].textContent).toContain('☑');
    expect(items[1].textContent).toContain('done');
  });

  it('a task item keeps its nested list', () => {
    const host = render('- [ ] outer\n  - inner');
    const outer = host.querySelector('li');
    expect(outer?.textContent).toContain('☐ outer');
    expect(outer?.querySelector('ul li')?.textContent).toBe('inner');
  });

  it('an address used as its own link label is one link, not two nested', () => {
    const host = render('See [https://x.org/a](https://x.org/a) now');
    const links = host.querySelectorAll('a');
    expect(links.length).toBe(1);
    expect(links[0].textContent).toBe('https://x.org/a');
    expect(links[0].querySelector('a')).toBeNull();
  });

  it('ordinary bullets keep their list styling', () => {
    const host = render('- one\n- two');
    const items = Array.from(host.querySelectorAll('li'));
    expect(items[0].style.listStyle).not.toBe('none');
    expect(items[0].textContent).toBe('one');
  });

  it('footnote references are superscripts; definitions are labelled paragraphs', () => {
    const host = render('see[^1]\n\n[^1]: the note');
    expect(host.querySelector('sup.md-footnote-ref')?.textContent).toBe('1');
    const def = host.querySelector('p.md-footnote-def');
    expect(def?.textContent).toContain('the note');
    expect(def?.querySelector('sup.md-footnote-label')?.textContent).toBe('1');
  });
});
