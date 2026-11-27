import { useEffect, useMemo, useRef, type ReactNode } from 'react';
import { resolveVisibleStatus, type StatusTracker } from '@/lib/chatStatus';
import { streamingAskFenceStatus } from '@/lib/draft';
import { stripActionsBlock } from '@/lib/organize';
import type { Citation, HistoryMessage } from '@/lib/types';
import AnswerText, { answerForCopy } from '@/components/shared/AnswerText';
import ChatStatusLine from '@/components/shared/ChatStatusLine';

interface ChatTranscriptProps {
  messages: HistoryMessage[];
  /** The reply as it streams in (not yet part of `messages`). */
  streaming: string;
  busy: boolean;
  tracker?: StatusTracker;
  fallbackStatus?: string;
  onCite: (citation: Citation) => void;
  /** Offer "save as note" under each answer; gets the answer (citations as
      titles) and the question it answered. */
  onSave?: (answer: string, question: string) => void;
  saveLabel?: string;
  /** Offer "Add to note…" under each answer (the answer, citations as titles). */
  onAddToNote?: (answer: string) => void;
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
  tracker,
  fallbackStatus = 'Getting context from your library…',
  onCite,
  onSave,
  saveLabel = 'Save as note',
  onAddToNote,
  className = 'chat-messages',
  afterAnswer,
}: ChatTranscriptProps) {
  const bottomRef = useRef<HTMLDivElement>(null);
  const visibleStream = streaming ? stripActionsBlock(streaming) : '';
  const fenceStatus = streaming ? streamingAskFenceStatus(streaming) : null;
  const statusLine = resolveVisibleStatus(
    busy,
    visibleStream,
    fenceStatus,
    tracker,
    fallbackStatus
  );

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
  }, [messages, streaming, busy, statusLine]);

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
                {(onSave || onAddToNote) &&
                  !(busy && i === messages.length - 1) &&
                  stripActionsBlock(m.text).trim() !== '' && (
                    <div className="form-actions answer-actions">
                      {onSave && (
                        <button
                          className="ghost-btn"
                          onClick={() =>
                            onSave(answerForCopy(stripActionsBlock(m.text), m.citations), question)
                          }
                        >
                          {saveLabel}
                        </button>
                      )}
                      {onAddToNote && (
                        <button
                          className="ghost-btn"
                          title="Add this answer to the end of a note you choose"
                          onClick={() =>
                            onAddToNote(answerForCopy(stripActionsBlock(m.text), m.citations))
                          }
                        >
                          Add to note…
                        </button>
                      )}
                    </div>
                  )}
              </>
            ) : (
              m.text
            )}
          </div>
        );
      })}
      {visibleStream.trim() !== '' && (
        <div className="thread-msg assistant">
          <AnswerText text={visibleStream} citations={[]} onCite={onCite} />
          {!statusLine && '▍'}
        </div>
      )}
      {statusLine && <ChatStatusLine status={statusLine} />}
      <div ref={bottomRef} />
    </div>
  );
}
