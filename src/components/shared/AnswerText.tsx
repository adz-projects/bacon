import { Fragment, memo, useCallback, useRef } from 'react';
import type { Citation } from '@/lib/types';
import type { MenuEntry } from '@/lib/contextMenu';
import Markdown from './Markdown';
import { useContextMenu } from './ContextMenu';
import CitationChip from './CitationChip';
import { openCitationInNewWindow } from '@/lib/citations';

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

/** An answer as markdown for the clipboard: each `[chunk:…]` marker becomes
    the titles it cites in brackets (`[Title, p. 3]`); a marker that cites
    nothing known is dropped. */
export function answerForCopy(text: string, citations: Citation[]): string {
  const byId = new Map(citations.map((c) => [c.chunk_id, c]));
  return text
    .replace(/ ?\[chunk:([^\]]*)\]/g, (_, inner: string) => {
      const names = markerIds(inner)
        .map((id) => byId.get(id))
        .filter((c): c is Citation => c !== undefined)
        .map((c) => (c.page != null ? `${c.title}, p. ${c.page}` : c.title));
      return names.length ? ` [${[...new Set(names)].join('; ')}]` : '';
    })
    .trim();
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
  // The panels re-render on every keystroke in the note and every streamed
  // word; an answer that did not change is not parsed and drawn again for it.
  const latest = useRef(onCite);
  latest.current = onCite;
  const cite = useCallback((c: Citation) => latest.current(c), []);
  return <DrawnAnswer text={text} citations={citations} onCite={cite} />;
}

const DrawnAnswer = memo(
  AnswerBody,
  (a, b) =>
    a.text === b.text &&
    a.onCite === b.onCite &&
    (a.citations === b.citations || (a.citations.length === 0 && b.citations.length === 0))
);

function AnswerBody({ text, citations, onCite }: AnswerTextProps) {
  const byId = new Map(citations.map((c) => [c.chunk_id, c]));
  // Right-click: copy the whole answer (citations as titles), or open the
  // passage a chip cites. A selection inside it gets the native Copy too.
  const ref = useRef<HTMLDivElement>(null);
  useContextMenu(ref, (ctx) => {
    const groups: MenuEntry[][] = [];
    const chunk = ctx.target.closest<HTMLElement>('[data-chunk-id]')?.dataset.chunkId;
    const cited = chunk ? byId.get(chunk) : undefined;
    if (cited) {
      groups.push([
        { kind: 'item', label: `Open “${cited.title || 'passage'}”`, run: () => onCite(cited) },
        ...(cited.note_id
          ? [
              {
                kind: 'item' as const,
                label: 'Open in new window',
                run: () => void openCitationInNewWindow(cited),
              },
            ]
          : []),
      ]);
    }
    groups.push([
      {
        kind: 'item',
        label: 'Copy answer',
        run: () => void navigator.clipboard.writeText(answerForCopy(text, citations)),
      },
    ]);
    return { groups, selectAll: false };
  });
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
    <CitationChip key={key} citation={c} onCite={onCite} />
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

  return (
    // `display: contents`: the wrapper only gives the menu an element.
    <div ref={ref} style={{ display: 'contents' }}>
      <Markdown text={marked} renderText={renderText} className="answer-text" />
    </div>
  );
}
