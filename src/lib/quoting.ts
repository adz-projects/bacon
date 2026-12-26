import { useChatStore } from '@/stores/chatStore';
import { usePartnerStore } from '@/stores/partnerStore';
import { ipc } from './ipc';
import type { QuotingChat } from './types';

export const quotingKey = (c: QuotingChat) => `${c.kind}:${c.id}`;

/** Where a chat that holds a note's text is found, for the list. */
export function quotingPlace(c: QuotingChat): string {
  const place = c.place?.trim();
  switch (c.kind) {
    case 'ask':
      return 'Ask';
    case 'folder':
      return `Chat about ${place || 'a folder'}`;
    case 'comment':
      return `Comment on “${place || 'Untitled'}”`;
    case 'partner':
      return 'Writing partner';
  }
}

/** Delete chats, each the way its own view would. Goes on past one that
    fails; returns how many did. */
export async function deleteQuotingChats(chats: QuotingChat[]): Promise<number> {
  let failed = 0;
  for (const c of chats) {
    try {
      if (c.kind === 'comment') await ipc.deleteThread(c.id);
      else if (c.kind === 'partner') {
        await ipc.resetPartner(c.id);
        usePartnerStore.getState().clearNote(c.id);
      } else await useChatStore.getState().remove(c.id);
    } catch {
      failed += 1;
    }
  }
  return failed;
}
