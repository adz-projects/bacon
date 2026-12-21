// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import { act } from 'react';
import { useApprovalStore } from '@/stores/approvalStore';
import { ipc } from '@/lib/ipc';
import type { ApprovalPrompt } from '@/lib/types';
import ApprovalCard from './ApprovalCard';

vi.mock('@/lib/ipc', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/ipc')>();
  return {
    ...actual,
    ipc: {
      ...actual.ipc,
      answerApproval: vi.fn().mockResolvedValue(undefined),
    },
  };
});

const zoteroPrompt: ApprovalPrompt = {
  action_id: 'act-1',
  session_id: 'sess-1',
  tool_name: 'lean_pdf_read_text',
  title: 'Read a PDF',
  summary: 'The assistant wants to read the text of “Smith 2024.pdf”.',
  detail: 'Read-only — Bacon won’t change or delete anything.',
  origin: 'From Writing partner on “Chapter 1”',
  paths: ['C:\\Users\\adam\\Zotero\\storage\\Q8K2M9LP\\Smith 2024.pdf'],
  reason: null,
  escalated: false,
  always_allow: [
    {
      root_path: 'C:\\Users\\adam\\Zotero\\storage',
      label: 'Zotero storage',
      explanation:
        'Allows reading any PDF or file in your Zotero storage folder (C:\\Users\\adam\\Zotero\\storage).',
    },
  ],
  allow_label: 'Allow once',
};

function mountCard(): { host: HTMLDivElement; root: Root } {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  act(() => root.render(<ApprovalCard />));
  return { host, root };
}

function findButton(host: HTMLElement, text: string): HTMLButtonElement | undefined {
  return Array.from(host.querySelectorAll('button')).find((b) => b.textContent?.trim() === text);
}

describe('ApprovalCard', () => {
  let root: Root | null = null;
  let host: HTMLDivElement | null = null;

  afterEach(() => {
    if (root) act(() => root?.unmount());
    host?.remove();
    root = null;
    host = null;
    useApprovalStore.setState({ pending: [], busyId: null, error: null });
    vi.clearAllMocks();
  });

  it('shows friendly explanation and expansive Always allow for Zotero storage', () => {
    useApprovalStore.setState({ pending: [zoteroPrompt] });
    ({ host, root } = mountCard());

    expect(host.textContent).toContain('Read a PDF');
    expect(host.textContent).toContain('Smith 2024.pdf');
    expect(host.textContent).toContain('Zotero storage folder');

    const alwaysBtn = findButton(host, 'Always allow Zotero storage');
    expect(alwaysBtn).toBeTruthy();
    act(() => alwaysBtn!.click());
    expect(ipc.answerApproval).toHaveBeenCalledWith('act-1', 'always_allow', undefined);
  });

  it('hides Always allow on escalated pauses', () => {
    useApprovalStore.setState({
      pending: [
        {
          ...zoteroPrompt,
          action_id: 'act-2',
          escalated: true,
          always_allow: [],
          detail: 'This request needs your answer every time and can’t be saved as Always allow.',
        },
      ],
    });
    ({ host, root } = mountCard());

    expect(
      Array.from(host.querySelectorAll('button')).some((b) =>
        b.textContent?.includes('Always allow')
      )
    ).toBe(false);
    expect(findButton(host, 'Allow once')).toBeTruthy();
  });

  it('supports declining with an optional explanation for the assistant', () => {
    useApprovalStore.setState({ pending: [zoteroPrompt] });
    const mounted = mountCard();
    host = mounted.host;
    root = mounted.root;
    const el = mounted.host;

    act(() => findButton(el, 'Tell it why…')!.click());
    const input = el.querySelector('input[aria-label="Reason for declining"]') as HTMLInputElement;
    expect(input).toBeTruthy();
    act(() => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
      setter.call(input, 'Use the summary note instead.');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
    act(() => {
      el.querySelector('form')!.dispatchEvent(
        new Event('submit', { bubbles: true, cancelable: true })
      );
    });

    expect(ipc.answerApproval).toHaveBeenCalledWith(
      'act-1',
      'reject',
      'Use the summary note instead.'
    );
  });
});
