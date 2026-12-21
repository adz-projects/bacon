// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import { act } from 'react';
import ContextUsedPill from './ContextUsedPill';

describe('ContextUsedPill', () => {
  let host: HTMLDivElement | null = null;
  let root: Root | null = null;

  afterEach(() => {
    if (root) act(() => root?.unmount());
    host?.remove();
    root = null;
    host = null;
  });

  it('summarizes context parts and expands details on click', () => {
    host = document.createElement('div');
    document.body.appendChild(host);
    root = createRoot(host);
    act(() =>
      root!.render(
        <ContextUsedPill
          context={{
            sources: 3,
            style_sheet: true,
            author_samples: 0,
            open_comments: 2,
            protected: 1,
            web_enabled: true,
            craft_only: false,
            note_mode: 'diff',
          }}
        />
      )
    );
    const btn = host.querySelector('button')!;
    expect(btn.textContent).toBe('3 sources · Style sheet · 2 comments · 1 protected · Web on');
    expect(host.querySelector('ul')).toBeNull();

    act(() => btn.click());
    const text = host.querySelector('ul')?.textContent ?? '';
    expect(text).toContain('3 passages from other notes and sources.');
    expect(text).toContain('Sent only the changed lines of this note.');
    expect(text).toContain('Included your style sheet.');
    expect(text).toContain('Web search was available.');
  });

  it('renders Craft turn clearly when weak library matches were skipped', () => {
    host = document.createElement('div');
    document.body.appendChild(host);
    root = createRoot(host);
    act(() =>
      root!.render(
        <ContextUsedPill
          context={{
            sources: 0,
            style_sheet: false,
            author_samples: 0,
            open_comments: 0,
            protected: 0,
            web_enabled: false,
            craft_only: true,
            note_mode: 'unchanged',
          }}
        />
      )
    );
    expect(host.querySelector('button')!.textContent).toBe('Craft turn');
  });
});
