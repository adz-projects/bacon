// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import { act, useState } from 'react';
import type { MentionCandidate } from '@/lib/types';

const candidates: MentionCandidate[] = [
  { id: 'n1', title: 'Plan for spring', kind: 'note', folder: 'Essays' },
  { id: 's1', title: 'Planning guide', kind: 'source', folder: '' },
];
const lookup = vi.fn<(query: string) => Promise<MentionCandidate[]>>(async () => candidates);
const spellCheck = vi.fn<(words: string[]) => Promise<string[]>>(async () => []);
const spellSuggest = vi.fn<(word: string) => Promise<string[]>>(async () => []);
const spellAddWord = vi.fn<(word: string) => Promise<void>>(async () => {});
vi.mock('@/lib/ipc', () => ({
  ipc: {
    mentionCandidates: (q: string) => lookup(q),
    spellCheck: (words: string[]) => spellCheck(words),
    spellSuggest: (word: string) => spellSuggest(word),
    spellAddWord: (word: string) => spellAddWord(word),
  },
}));
import { providerFor } from '@/lib/contextMenu';

const { default: GrowingTextarea } = await import('./GrowingTextarea');

let host: HTMLDivElement;
let root: Root;
let submitted: string[];

function Harness() {
  const [value, setValue] = useState('');
  return (
    <GrowingTextarea
      value={value}
      onValueChange={setValue}
      onSubmit={() => submitted.push(value)}
      aria-label="Composer"
    />
  );
}

const textarea = () => host.querySelector('textarea')!;
const options = () => Array.from(document.querySelectorAll('[role="option"]'));

/** Type `text` as if at the keyboard: value, caret, input event. */
async function type(text: string) {
  const el = textarea();
  await act(async () => {
    const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')!.set!;
    setter.call(el, el.value + text);
    el.setSelectionRange(el.value.length, el.value.length);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
  // Past the lookup delay, and the lookup's promise.
  await act(async () => {
    await new Promise((r) => setTimeout(r, 120));
  });
}

async function key(k: string) {
  await act(async () => {
    textarea().dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
  });
}

beforeEach(() => {
  submitted = [];
  lookup.mockClear();
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root.render(<Harness />));
  textarea().focus();
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

describe('the @ list', () => {
  it('offers notes and sources for what follows @, and Enter chooses instead of sending', async () => {
    await type('use @Pla');
    expect(lookup).toHaveBeenLastCalledWith('Pla');
    expect(options().map((o) => o.textContent)).toEqual([
      'Plan for springNote · Essays',
      'Planning guideSource',
    ]);
    expect(textarea().getAttribute('aria-expanded')).toBe('true');

    await key('ArrowDown');
    expect(options()[1].getAttribute('aria-selected')).toBe('true');
    await key('Enter');
    expect(textarea().value).toBe('use @Planning guide ');
    expect(submitted).toEqual([]);
    expect(options()).toHaveLength(0);

    // With the list closed, Enter sends as before.
    await key('Enter');
    expect(submitted).toEqual(['use @Planning guide ']);
  });

  it('closes on Escape without sending, and stays closed for that @', async () => {
    await type('@Pl');
    expect(options()).toHaveLength(2);
    await key('Escape');
    expect(options()).toHaveLength(0);
    await type('a');
    expect(options()).toHaveLength(0);
    expect(submitted).toEqual([]);
  });

  it('does not open for an email address', async () => {
    await type('mail me@home');
    expect(lookup).not.toHaveBeenCalled();
    expect(options()).toHaveLength(0);
  });

  it('offers Bacon spellcheck suggestions and Add to dictionary in its context menu', async () => {
    spellCheck.mockResolvedValueOnce(['recive']);
    spellSuggest.mockResolvedValueOnce(['receive', 'relieve']);
    await type('Please recive');
    const el = textarea();
    await act(async () => {
      el.setSelectionRange(9, 9);
    });
    const provider = providerFor(el);
    expect(provider).toBeTruthy();
    const menu = await provider!({ target: el, editable: true, hasSelection: false });
    expect(menu?.spelling).toBe(false);
    expect(menu?.clipboard).toBe(true);
    const items = menu?.groups[0] ?? [];
    expect(items.map((i) => i.label)).toEqual(['receive', 'relieve', 'Add to dictionary']);

    await act(async () => {
      const first = items[0];
      if (first.kind === 'item') first.run();
    });
    expect(textarea().value).toBe('Please receive');
  });
});
