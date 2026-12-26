import { create } from 'zustand';
import {
  applyDeltaEvent,
  applyStatusEvent,
  initialStatus,
  type StatusTracker,
} from '@/lib/chatStatus';
import { ipc, onAskDelta, onAskDone, onAskStatus } from '@/lib/ipc';
import type { AppliedChanges, AskDone, AskFocus, HistoryMessage } from '@/lib/types';

/** One Ask or folder conversation as this window knows it. */
export interface Chat {
  messages: HistoryMessage[];
  /** An answer is on its way. */
  busy: boolean;
  /** This window saw that answer begin, so `streaming` holds all of it. */
  followed: boolean;
  streaming: string;
  tracker?: StatusTracker;
  /** Why the last question got no answer. */
  error: string | null;
  /** Why the earlier messages could not be shown. */
  loadError: string | null;
  /** Library changes made by answers, by message index. */
  changes: Record<number, AppliedChanges & { undone: boolean }>;
  /** Goes up when an answer begins or ends, so a transcript fetched before
      that is known to be out of date. */
  turn: number;
}

export const EMPTY_CHAT: Chat = {
  messages: [],
  busy: false,
  followed: false,
  streaming: '',
  error: null,
  loadError: null,
  changes: {},
  turn: 0,
};

/** The key of Ask everything's conversations in `current` (folders use their id). */
export const LIBRARY_CHATS = 'library';

interface ChatState {
  chats: Record<string, Chat>;
  /** The conversation each surface was last on. `null` is a new chat that has
      no question yet; no entry, that nothing was chosen. */
  current: Record<string, string | null>;
  /** Goes up when a conversation is deleted. */
  removals: number;
  init: () => Promise<void>;
  setCurrent: (scope: string, id: string | null) => void;
  /** Fetch a conversation's messages, unless its answer is being followed. */
  load: (id: string) => Promise<void>;
  /** Ask; false when the question was not taken (`error` says why). */
  ask: (id: string, question: string, label: string, focus?: AskFocus | null) => Promise<boolean>;
  compile: (id: string, itemIds: string[], label: string) => Promise<boolean>;
  stop: (id: string) => void;
  undo: (id: string, index: number) => Promise<void>;
  remove: (id: string) => Promise<void>;
}

const userMessage = (text: string): HistoryMessage => ({ role: 'user', text, citations: [] });

/** Ask and folder chat, kept outside the views: an answer goes on while its
    panel is closed or another view is up, and is there on the way back. */
export const useChatStore = create<ChatState>((set, get) => {
  const chatOf = (id: string): Chat => get().chats[id] ?? EMPTY_CHAT;
  const patch = (id: string, change: Partial<Chat>) =>
    set((s) => ({
      chats: { ...s.chats, [id]: { ...(s.chats[id] ?? EMPTY_CHAT), ...change } },
    }));

  const begin = (id: string, label: string, messages: HistoryMessage[]) =>
    patch(id, {
      messages,
      busy: true,
      followed: true,
      streaming: '',
      tracker: initialStatus(label),
      error: null,
      turn: chatOf(id).turn + 1,
    });

  /** The backend did not take the turn: back to how it was. */
  const refused = (id: string, messages: HistoryMessage[], reason: unknown) => {
    patch(id, {
      messages,
      busy: false,
      followed: false,
      streaming: '',
      tracker: undefined,
      error: String(reason),
      turn: chatOf(id).turn + 1,
    });
    // It may be busy with a question asked in another window.
    void get().load(id);
  };

  const finished = async (p: AskDone) => {
    const id = p.conversation_id;
    if (!get().chats[id]) return;
    const answer: HistoryMessage[] = p.text.trim()
      ? [{ role: 'assistant', text: p.text, citations: p.citations }]
      : [];
    const turn = chatOf(id).turn + 1;
    patch(id, {
      messages: [...chatOf(id).messages, ...answer],
      busy: false,
      followed: false,
      streaming: '',
      tracker: undefined,
      error: p.error,
      turn,
    });
    // The engine holds the transcript: what it has is what a reload shows.
    const history = await ipc.conversationHistory(id).catch(() => null);
    if (!get().chats[id]) return;
    if (history && chatOf(id).turn === turn) patch(id, { messages: history, loadError: null });
    if (p.changes && p.changes.lines.length > 0) {
      const at = (history ?? chatOf(id).messages).length - 1;
      patch(id, { changes: { ...chatOf(id).changes, [at]: { ...p.changes, undone: false } } });
    }
  };

  return {
    chats: {},
    current: {},
    removals: 0,

    init: async () => {
      await onAskDelta((p) => {
        const chat = get().chats[p.conversation_id];
        if (!chat) return;
        if (!chat.busy) {
          patch(p.conversation_id, {
            busy: true,
            tracker: initialStatus('Answering…'),
            turn: chat.turn + 1,
          });
          return;
        }
        // Joined midway, the words so far would start mid-sentence.
        if (!chat.followed) return;
        patch(p.conversation_id, {
          streaming: chat.streaming + p.text,
          tracker: applyDeltaEvent(chat.tracker),
        });
      });
      await onAskStatus((p) => {
        const chat = get().chats[p.conversation_id];
        if (!chat || (!chat.busy && p.phase === 'clear')) return;
        patch(p.conversation_id, {
          tracker: applyStatusEvent(chat.busy ? chat.tracker : undefined, p.status, p.phase),
          ...(chat.busy
            ? {}
            : { busy: true, followed: p.phase === 'prep', streaming: '', turn: chat.turn + 1 }),
        });
      });
      await onAskDone((p) => void finished(p));
    },

    setCurrent: (scope, id) => set((s) => ({ current: { ...s.current, [scope]: id } })),

    load: async (id) => {
      const { busy, followed, turn } = chatOf(id);
      if (busy && followed) return;
      patch(id, {});
      try {
        const [messages, running] = await Promise.all([
          ipc.conversationHistory(id),
          ipc.askRunning(id),
        ]);
        if (chatOf(id).turn !== turn || !get().chats[id]) return;
        patch(id, {
          messages,
          loadError: null,
          busy: running,
          tracker: running ? (chatOf(id).tracker ?? initialStatus('Answering…')) : undefined,
        });
      } catch (e) {
        if (get().chats[id] && chatOf(id).turn === turn) patch(id, { loadError: String(e) });
      }
    },

    ask: async (id, question, label, focus = null) => {
      const { busy, messages } = chatOf(id);
      if (busy) return false;
      begin(id, label, [...messages, userMessage(question)]);
      try {
        await ipc.askSend(id, question, focus);
        return true;
      } catch (e) {
        refused(id, messages, e);
        return false;
      }
    },

    compile: async (id, itemIds, label) => {
      const { busy, messages } = chatOf(id);
      if (busy) return false;
      begin(id, label, messages);
      const { turn } = chatOf(id);
      try {
        // The request names the items, and says which did not fit.
        const request = await ipc.compileSend(id, itemIds);
        if (chatOf(id).turn === turn) {
          patch(id, { messages: [...messages, userMessage(request)] });
        }
        return true;
      } catch (e) {
        refused(id, messages, e);
        return false;
      }
    },

    stop: (id) => void ipc.stopTurn('ask', id).catch(() => {}),

    undo: async (id, index) => {
      const made = chatOf(id).changes[index];
      if (!made?.batch_id) return;
      await ipc.undoChanges(made.batch_id);
      patch(id, { changes: { ...chatOf(id).changes, [index]: { ...made, undone: true } } });
    },

    remove: async (id) => {
      await ipc.deleteConversation(id);
      set((s) => ({
        chats: Object.fromEntries(Object.entries(s.chats).filter(([k]) => k !== id)),
        current: Object.fromEntries(Object.entries(s.current).filter(([, v]) => v !== id)),
        removals: s.removals + 1,
      }));
    },
  };
});
