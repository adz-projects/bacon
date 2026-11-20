// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act } from 'react';
import type { Citation } from '@/lib/types';
import AnswerText, { answerForCopy } from './AnswerText';

function render(text: string, citations: Citation[] = []): HTMLElement {
  const host = document.createElement('div');
  document.body.appendChild(host);
  act(() => {
    createRoot(host).render(<AnswerText text={text} citations={citations} onCite={() => {}} />);
  });
  return host;
}

const cite: Citation = {
  chunk_id: 'note:n:0',
  note_id: 'n',
  source_id: null,
  title: 'My note',
  page: null,
  read_by: 'text',
};

describe('AnswerText', () => {
  it('draws markdown as formatted text', () => {
    const el = render(
      '## Summary\n\nThis is **bold**, _italic_ and `code`.\n\n- one\n- two\n\n| A | B |\n| - | - |\n| 1 | 2 |'
    );
    expect(el.querySelector('h4')?.textContent).toBe('Summary');
    expect(el.querySelector('strong')?.textContent).toBe('bold');
    expect(el.querySelector('em')?.textContent).toBe('italic');
    expect(el.querySelector('code')?.textContent).toBe('code');
    expect(el.querySelectorAll('li')).toHaveLength(2);
    expect(el.querySelectorAll('td')).toHaveLength(2);
    expect(el.textContent).not.toContain('**');
  });

  it('never shows a citation placeholder as boxes ([]0[]), wherever the marker is', () => {
    for (const text of [
      'See https://example.com/page[chunk:note:n:0] for more.',
      'Mail me@example.com[chunk:note:n:0] today.',
      'The term `x`[chunk:note:n:0] and `y [chunk:note:n:0]` too.',
      '```\ncode [chunk:note:n:0]\n```',
      'Two in a row[chunk:note:n:0][chunk:note:n:0].',
    ]) {
      const el = render(text, [cite]);
      expect(el.textContent, text).not.toMatch(/[]/);
    }
    // After an address, the chip still appears and the link stays the address.
    const el = render('See https://example.com/page[chunk:note:n:0] for more.', [cite]);
    expect(el.querySelector('.citation-chip')?.textContent).toBe('My note');
    expect(el.querySelector('a')?.getAttribute('href')).toBe('https://example.com/page');
  });

  it('puts citation chips where the markers were, even inside formatting', () => {
    const el = render('A **fact** [chunk:note:n:0] and [chunk:gone].', [cite]);
    const chips = el.querySelectorAll('.citation-chip');
    expect(chips).toHaveLength(1);
    expect(chips[0].textContent).toBe('My note');
    expect(el.textContent).not.toContain('chunk:');
    expect(el.querySelector('a')).toBeNull();
  });

  it('sets apart text from the model’s own knowledge', () => {
    const el = render('From my own knowledge (not from your notes): water is wet.');
    expect(el.querySelector('.own-knowledge')?.textContent).toContain('From my own knowledge');
  });

  it('shows raw HTML as text, never as markup', () => {
    const el = render('<img src=x onerror=alert(1)> hi');
    expect(el.querySelector('img')).toBeNull();
    expect(el.textContent).toContain('<img');
  });
});

describe('answerForCopy', () => {
  it('turns citation markers into the titles they cite', () => {
    const paged = { ...cite, chunk_id: 'source:s:2', title: 'Report', page: 3 };
    expect(
      answerForCopy('It **rose** [chunk:note:n:0, chunk:source:s:2]. Gone [chunk:x].', [
        cite,
        paged,
      ])
    ).toBe('It **rose** [My note; Report, p. 3]. Gone.');
  });
});
