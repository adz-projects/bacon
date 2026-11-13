import type { Citation } from '@/lib/types';

interface AnswerTextProps {
  text: string;
  citations: Citation[];
  onCite: (citation: Citation) => void;
}

/** The label the model writes before anything that comes from its own
    knowledge rather than the user's library. */
const OWN_KNOWLEDGE = /(From my own knowledge \(not from your notes\):)/;

/** Citation ids inside one `[chunk:…]` marker. Models sometimes put several
    in one bracket (`[chunk:A, chunk:B]`). */
export function markerIds(inner: string): string[] {
  return inner
    .split(/[,;]/)
    .map((piece) =>
      piece
        .trim()
        .replace(/^chunk:/, '')
        .trim()
    )
    .filter((id) => id.length > 0);
}

/** Renders an answer with `[chunk:ID]` markers replaced by citation chips.
    Unresolved markers were already dropped server-side; any that remain
    render as nothing, never as a broken link. Text the model says comes from
    its own knowledge is set apart so it cannot pass for a library fact. */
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
    const after = rest.slice(at + '[chunk:'.length);
    const close = after.indexOf(']');
    if (close < 0) {
      parts.push(rest.slice(at));
      break;
    }
    for (const id of markerIds(after.slice(0, close))) {
      const citation = byId.get(id);
      if (citation) parts.push(citation);
    }
    rest = after.slice(close + 1);
  }

  return (
    <div className="answer-text">
      {parts.map((part, i) =>
        typeof part === 'string' ? (
          part.split(OWN_KNOWLEDGE).map((piece, j) =>
            OWN_KNOWLEDGE.test(piece) && piece.startsWith('From my own knowledge') ? (
              <span key={`${i}-${j}`} className="own-knowledge">
                {piece}
              </span>
            ) : (
              <span key={`${i}-${j}`} style={{ whiteSpace: 'pre-wrap' }}>
                {piece}
              </span>
            )
          )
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
