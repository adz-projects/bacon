import { useEffect, useMemo, useRef, type ReactNode } from 'react';
import { stripActionsBlock } from '@/lib/organize';
import type { Citation, HistoryMessage } from '@/lib/types';
import AnswerText from '@/components/shared/AnswerText';

interface ChatTranscriptProps {
  messages: HistoryMessage[];
  /** The reply as it streams in (not yet part of `messages`). */
  streaming: string;
  busy: boolean;
  onCite: (citation: Citation) => void;
  /** Offer "save as note" under each answer; gets the answer and the question it answered. */
  onSave?: (answer: string, question: string) => void;
  saveLabel?: string;
  className?: string;
  /** Shown under the answer at this index (Ask's library changes). */
  afterAnswer?: (index: number) => ReactNode;
}

/** A chat transcript: what the user asked, and answers with clickable
    citations that survive reloads (they come with the history). Shared by
    Ask everything and folder chat. */
export default function ChatTranscript({
  messages,
  streaming,
  busy,
  onCite,
  onSave,
  saveLabel = 'Save as note',
  className = 'chat-messages',
  afterAnswer,
}: ChatTranscriptProps) {
  const bottomRef = useRef<HTMLDivElement>(null);
  // Each message's preceding question, in one pass (not a scan per message
  // per streamed token).
  const questions = useMemo(() => {
    let last = '';
    return messages.map((m) => {
      if (m.role === 'user') last = m.text;
      return last;
    });
  }, [messages]);
  useEffect(() => {
    bottomRef.current?.scrollIntoView?.({ behavior: 'smooth', block: 'end' });
  }, [messages, streaming, busy]);

  return (
    <div className={className} role="log" aria-live="polite" aria-label="Conversation">
      {messages.map((m, i) => {
        const question = m.role === 'assistant' ? questions[i] : '';
        return (
          <div key={i} className={`thread-msg ${m.role}`}>
            {m.role === 'assistant' ? (
              <>
                <AnswerText
                  text={stripActionsBlock(m.text)}
                  citations={m.citations ?? []}
                  onCite={onCite}
                />
                {afterAnswer?.(i)}
                {onSave && !(busy && i === messages.length - 1) && (
                  <div className="form-actions" style={{ marginTop: '0.4rem' }}>
                    <button
                      className="ghost-btn"
                      onClick={() => onSave(stripActionsBlock(m.text), question)}
                    >
                      {saveLabel}
                    </button>
                  </div>
                )}
              </>
            ) : (
              m.text
            )}
          </div>
        );
      })}
      {streaming && (
        <div className="thread-msg assistant">
          <AnswerText text={stripActionsBlock(streaming)} citations={[]} onCite={onCite} />▍
        </div>
      )}
      {busy && !streaming && (
        <div className="thread-msg assistant hint">Searching your library…</div>
      )}
      <div ref={bottomRef} />
    </div>
  );
}
