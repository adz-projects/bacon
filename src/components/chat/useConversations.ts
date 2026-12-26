import { useCallback, useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import type { Conversation } from '@/lib/types';
import { EMPTY_CHAT, LIBRARY_CHATS, useChatStore } from '@/stores/chatStore';
import { useStackStore } from '@/stores/stackStore';

/** The conversations of Ask everything (`folderId` null) or of one folder, and
    the one on screen: the one last looked at, else the newest. A new one is
    only made with its first question. `unnamed` is what it is called until
    then. */
export function useConversations(folderId: string | null, unnamed: string) {
  const scope = folderId ?? LIBRARY_CHATS;
  const id = useChatStore((s) => s.current[scope] ?? null);
  const chat = useChatStore((s) => (id && s.chats[id]) || EMPTY_CHAT);
  const removals = useChatStore((s) => s.removals);
  const stack = useStackStore((s) => s.status);
  const [conversations, setConversations] = useState<Conversation[]>([]);

  const open = useCallback(
    (next: string | null) => useChatStore.getState().setCurrent(scope, next),
    [scope]
  );

  // Again when an answer begins or ends: the first question names the chat.
  useEffect(() => {
    let live = true;
    void ipc
      .listConversations(folderId)
      .then((all) => {
        if (!live) return;
        setConversations(all);
        // Not over a chat picked or begun while the list was loading.
        if (useChatStore.getState().current[scope] === undefined) open(all[0]?.id ?? null);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [folderId, scope, open, removals, chat.turn]);

  // Again when the engine comes up: it holds the messages.
  useEffect(() => {
    if (id) void useChatStore.getState().load(id);
  }, [id, stack]);

  /** The conversation on screen, made now if this is its first question. */
  const ensure = useCallback(async () => {
    const chosen = useChatStore.getState().current[scope];
    if (chosen) return chosen;
    const made = await ipc.startConversation(folderId, unnamed);
    setConversations((prev) => [made, ...prev]);
    open(made.id);
    return made.id;
  }, [folderId, scope, unnamed, open]);

  return { id, chat, conversations, open, ensure };
}
