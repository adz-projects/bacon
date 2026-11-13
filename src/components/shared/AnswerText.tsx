import type { Citation } from '@/lib/types';

interface AnswerTextProps {
  text: string;
  citations: Citation[];
  onCite: (citation: Citation) => void;
}

/** Renders an answer with [chunk:ID] markers replaced by citation chips.
    Unresolved markers were already dropped server-side; any stray marker
    left in the text renders as plain text, never as a broken link. */
export default function AnswerText({ text, citations, onCite }: AnswerTextProps) {
  const byId = new Map(citations.map((c) => [c.chunk_id, c]));
  const parts: (string | Citation)[] = [];
  let rest = text;
  while (rest.length > 0) {
    const at = rest.indexOf('[chunk:');
    if (at < 0) {
      parts.push(rest);
      break;
    }
    if (at > 0) parts.push(rest.slice(0, at));
    const after = rest.slice(at + 7);
    const close = after.indexOf(']');
    if (close < 0) {
      parts.push(rest.slice(at));
      break;
    }
    const id = after.slice(0, close).trim();
    const citation = byId.get(id);
    if (citation) parts.push(citation);
    rest = after.slice(close + 1);
  }

  return (
    <div className="answer-text">
      {parts.map((part, i) =>
        typeof part === 'string' ? (
          <span key={i} style={{ whiteSpace: 'pre-wrap' }}>
            {part}
          </span>
        ) : (
          <button
            key={i}
            className="citation-chip"
            onClick={() => onCite(part)}
            title={part.title}
            aria-label={`Open citation: ${part.title}`}
          >
            {part.title || 'passage'}
            {part.page != null ? ` · p.${part.page}` : ''}
            {part.read_by === 'vision' ? ' · vision' : ''}
          </button>
        )
      )}
    </div>
  );
}
