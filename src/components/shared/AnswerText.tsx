import { Fragment } from 'react';
import type { Citation } from '@/lib/types';
import Markdown from './Markdown';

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

/** Private-use characters that stand in for a citation inside the markdown,
    so the parser never mistakes `[chunk:ID]` for a link. */
const OPEN = '\uE000';
const CLOSE = '\uE001';
const PLACEHOLDER = /\uE000(\d+)\uE001/;

/** Renders an answer as formatted markdown, with `[chunk:ID]` markers replaced
    by citation chips. Unresolved markers were already dropped server-side; any
    that remain render as nothing, never as a broken link. Text the model says
    comes from its own knowledge is set apart so it cannot pass for a library
    fact. */
export default function AnswerText({ text, citations, onCite }: AnswerTextProps) {
  const byId = new Map(citations.map((c) => [c.chunk_id, c]));
  const groups: Citation[][] = [];
  const marked = text.replace(
    /\[chunk:([^\]]*)\]/g,
    (_, inner: string, at: number, whole: string) => {
      groups.push(
        markerIds(inner)
          .map((id) => byId.get(id))
          .filter((c): c is Citation => c !== undefined)
      );
      // A marker glued to a web or email address would be read as part of
      // it (an address runs to the next space) and drawn raw inside the
      // link; a space keeps it out.
      const before = whole.slice(Math.max(0, at - 1), at);
      const gap = before && !/\s|\]/.test(before) && /\S$/.test(whole.slice(0, at)) ? ' ' : '';
      return `${gap}${OPEN}${groups.length - 1}${CLOSE}`;
    }
  );

  const chip = (c: Citation, key: string) => (
    <button
      key={key}
      className="citation-chip"
      onClick={() => onCite(c)}
      title={c.title}
      aria-label={`Open citation: ${c.title}`}
    >
      {c.title || 'passage'}
      {c.page != null ? ` · p.${c.page}` : ''}
      {c.read_by === 'vision' ? ' · vision' : ''}
    </button>
  );

  const renderText = (run: string, key: string) => (
    <Fragment key={key}>
      {run.split(PLACEHOLDER).map((piece, i) =>
        i % 2 === 1
          ? (groups[Number(piece)] ?? []).map((c, j) => chip(c, `${key}-c${i}-${j}`))
          : piece.split(OWN_KNOWLEDGE).map((part, j) =>
              part.startsWith('From my own knowledge') ? (
                <span key={`${key}-${i}-${j}`} className="own-knowledge">
                  {part}
                </span>
              ) : (
                <Fragment key={`${key}-${i}-${j}`}>{part}</Fragment>
              )
            )
      )}
    </Fragment>
  );

  return <Markdown text={marked} renderText={renderText} className="answer-text" />;
}
