// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ipc } from '@/lib/ipc';
import type { Quoting } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import VaultMoveDialog from './VaultMoveDialog';

vi.mock('@/lib/ipc', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/ipc')>();
  return {
    ...actual,
    ipc: {
      ...actual.ipc,
      chatsQuotingNotes: vi.fn(),
      deleteConversation: vi.fn(async () => {}),
      deleteThread: vi.fn(async () => {}),
      resetPartner: vi.fn(async () => {}),
    },
  };
});

const found: Quoting = {
  chats: [
    { kind: 'ask', id: 'conv_1', title: 'What did I decide?', place: null },
    { kind: 'folder', id: 'conv_2', title: 'Sum it up', place: 'Work' },
    { kind: 'comment', id: 'thread_1', title: 'a passage', place: 'Other' },
    { kind: 'partner', id: 'note_2', title: 'Essay', place: null },
  ],
  unchecked: 0,
};
const confirmVaultMove = vi.fn(async () => {});
const ids = ['note_1'];
let root: Root;

const boxes = () => [...document.querySelectorAll<HTMLInputElement>('input[type=checkbox]')];
const button = () => document.querySelector<HTMLButtonElement>('.form-actions button')!;
const click = (el: HTMLElement) => act(async () => el.click());
const show = async () => {
  await act(async () => root.render(<VaultMoveDialog ids={ids} title="Diary" />));
};

beforeEach(() => {
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  vi.clearAllMocks();
  confirmVaultMove.mockResolvedValue(undefined);
  useNotesStore.setState({ confirmVaultMove });
  vi.mocked(ipc.chatsQuotingNotes).mockResolvedValue(found);
  const host = document.createElement('div');
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  document.body.innerHTML = '';
});

describe('moving a note into the vault', () => {
  it('lists the chats that have its text and deletes none by itself', async () => {
    await show();
    expect(document.body.textContent).toContain('What did I decide?');
    expect(document.body.textContent).toContain('Chat about Work');
    expect(boxes()).toHaveLength(5);
    expect(boxes().some((b) => b.checked)).toBe(false);
    await click(button());
    expect(confirmVaultMove).toHaveBeenCalledTimes(1);
    expect(ipc.deleteConversation).not.toHaveBeenCalled();
    expect(ipc.deleteThread).not.toHaveBeenCalled();
    expect(ipc.resetPartner).not.toHaveBeenCalled();
  });

  it('deletes the ticked ones, after the move', async () => {
    await show();
    await click(boxes()[1]);
    await click(boxes()[3]);
    expect(button().textContent).toBe('Move, and delete 2 chats');
    await click(button());
    expect(ipc.deleteConversation).toHaveBeenCalledWith('conv_1');
    expect(ipc.deleteThread).toHaveBeenCalledWith('thread_1');
    expect(ipc.resetPartner).not.toHaveBeenCalled();
    expect(vi.mocked(ipc.deleteThread).mock.invocationCallOrder[0]).toBeGreaterThan(
      confirmVaultMove.mock.invocationCallOrder[0]
    );
  });

  it('ticks and clears them all at once', async () => {
    await show();
    await click(boxes()[0]);
    expect(button().textContent).toBe('Move, and delete 4 chats');
    await click(boxes()[0]);
    expect(button().textContent).toBe('Move to vault');
  });

  it('deletes nothing when the note could not be moved', async () => {
    confirmVaultMove.mockRejectedValue('The vault is locked');
    await show();
    await click(boxes()[0]);
    await click(button());
    expect(ipc.deleteConversation).not.toHaveBeenCalled();
  });

  it('says when it could not check, and still lets the note move', async () => {
    vi.mocked(ipc.chatsQuotingNotes).mockRejectedValue('off');
    await show();
    expect(document.body.textContent).toContain('could not check');
    await click(button());
    expect(confirmVaultMove).toHaveBeenCalled();
  });
});
