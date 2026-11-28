import { useEffect, useRef, useState, type MouseEvent } from 'react';
import { citedPassage, openCitationInNewWindow } from '@/lib/citations';
import type { Citation } from '@/lib/types';
import FloatingPanel from '@/components/notes/editor/FloatingPanel';

interface CitationChipProps {
  citation: Citation;
  onCite: (citation: Citation) => void;
}

/** How long the pointer rests on a chip before its passage shows. */
const SHOW_DELAY_MS = 350;
/** How long the card waits after the pointer leaves (to reach it). */
const HIDE_DELAY_MS = 200;
/** Most of the passage the card shows. */
const PREVIEW_CHARS = 700;

function preview(text: string): string {
  const flat = text.replace(/\s+/g, ' ').trim();
  return flat.length > PREVIEW_CHARS ? `${flat.slice(0, PREVIEW_CHARS).trimEnd()}…` : flat;
}

/** A citation: click opens the passage (Ctrl/Cmd+click a note in a new
    window); resting on it, or focusing it, shows the cited passage with
    Open and Open in new window. */
export default function CitationChip({ citation, onCite }: CitationChipProps) {
  const chipRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [text, setText] = useState<string | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const clear = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
  };
  const showSoon = () => {
    clear();
    timer.current = setTimeout(() => setOpen(true), SHOW_DELAY_MS);
  };
  const hideSoon = () => {
    clear();
    timer.current = setTimeout(() => setOpen(false), HIDE_DELAY_MS);
  };
  useEffect(() => clear, []);

  useEffect(() => {
    if (!open || text !== null) return;
    let live = true;
    void citedPassage(citation.chunk_id).then((t) => live && setText(t));
    return () => {
      live = false;
    };
  }, [open, text, citation.chunk_id]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        setOpen(false);
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [open]);

  const where = [
    citation.page != null ? `p. ${citation.page_label ?? citation.page}` : null,
    citation.read_by === 'vision' ? 'read from an image' : null,
    citation.source_id ? 'source' : 'note',
  ]
    .filter(Boolean)
    .join(' · ');

  const click = (e: MouseEvent) => {
    setOpen(false);
    clear();
    if ((e.ctrlKey || e.metaKey) && citation.note_id) {
      void openCitationInNewWindow(citation);
    } else {
      onCite(citation);
    }
  };

  return (
    <>
      <button
        ref={chipRef}
        className="citation-chip"
        data-chunk-id={citation.chunk_id}
        onClick={click}
        onMouseEnter={showSoon}
        onMouseLeave={hideSoon}
        onFocus={showSoon}
        onBlur={hideSoon}
        aria-label={`Open citation: ${citation.title}`}
      >
        {citation.title || 'passage'}
        {citation.page != null ? ` · p.${citation.page_label ?? citation.page}` : ''}
        {citation.read_by === 'vision' ? ' · vision' : ''}
      </button>
      {open && (
        <FloatingPanel
          anchorRef={chipRef}
          panelRef={panelRef}
          centered
          layoutKey={text}
          className="citation-card"
          role="dialog"
          ariaLabel={`Cited passage from ${citation.title}`}
        >
          <div onMouseEnter={clear} onMouseLeave={hideSoon}>
            <div className="citation-card-head">
              <strong>{citation.title || 'Untitled'}</strong>
              <span className="hint">{where}</span>
            </div>
            <p className="citation-card-text">
              {text === null ? 'Loading the passage…' : text ? preview(text) : 'No text to show.'}
            </p>
            <div className="citation-card-actions">
              <button
                type="button"
                className="ghost-btn"
                onClick={() => {
                  setOpen(false);
                  onCite(citation);
                }}
              >
                Open
              </button>
              {citation.note_id && (
                <button
                  type="button"
                  className="ghost-btn"
                  title="Open the note in a new window (Ctrl+click the citation)"
                  onClick={() => {
                    setOpen(false);
                    void openCitationInNewWindow(citation);
                  }}
                >
                  Open in new window
                </button>
              )}
            </div>
          </div>
        </FloatingPanel>
      )}
    </>
  );
}
