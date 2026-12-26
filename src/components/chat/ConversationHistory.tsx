import { useState } from 'react';
import { conversationLabel } from '@/lib/conversations';
import type { Conversation } from '@/lib/types';
import { useChatStore } from '@/stores/chatStore';
import { useToastStore } from '@/stores/toastStore';
import ConfirmDialog from '@/components/shared/ConfirmDialog';

interface ConversationHistoryProps {
  conversations: Conversation[];
  currentId: string | null;
  /** What a conversation is called before its first question names it. */
  unnamed: string;
  onOpen: (id: string) => void;
}

function shortDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime())
    ? ''
    : d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
}

/** Earlier conversations: open one, or delete it. Shared by Ask everything and
    folder chat. */
export default function ConversationHistory({
  conversations,
  currentId,
  unnamed,
  onOpen,
}: ConversationHistoryProps) {
  const chats = useChatStore((s) => s.chats);
  const [deleting, setDeleting] = useState<Conversation | null>(null);

  const remove = async (id: string) => {
    try {
      await useChatStore.getState().remove(id);
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  return (
    <>
      <ul className="ask-history" aria-label="Earlier conversations">
        {conversations.map((c) => {
          const label = conversationLabel(c, unnamed);
          const busy = chats[c.id]?.busy ?? false;
          return (
            <li key={c.id} className={c.id === currentId ? 'current' : ''}>
              <button
                className="ask-history-open"
                onClick={() => onOpen(c.id)}
                aria-current={c.id === currentId ? 'true' : undefined}
              >
                <span className="ask-history-title">{label}</span>
                <span className="hint">{busy ? 'answering…' : shortDate(c.created_at)}</span>
              </button>
              <button
                className="icon-btn"
                aria-label={`Delete conversation ${label}`}
                title={busy ? 'Stop the answer before deleting this' : 'Delete this conversation'}
                disabled={busy}
                onClick={() => setDeleting(c)}
              >
                ✕
              </button>
            </li>
          );
        })}
      </ul>
      {deleting && (
        <ConfirmDialog
          title="Delete this conversation?"
          message={`“${conversationLabel(deleting, unnamed)}” and its answers are deleted. Notes saved from it stay. This cannot be undone.`}
          confirmLabel="Delete"
          danger
          onConfirm={() => void remove(deleting.id)}
          onClose={() => setDeleting(null)}
        />
      )}
    </>
  );
}
