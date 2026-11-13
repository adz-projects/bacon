import { Fragment, useEffect, useState } from 'react';
import Dialog from '@/components/shared/Dialog';
import {
  CITATION_STYLES,
  formatCitation,
  type CitationStyle,
  type Reference,
} from '@/lib/citation';
import { ipc } from '@/lib/ipc';
import { useConfigStore } from '@/stores/configStore';
import type { CiteContext } from './editor/formatting';

interface CiteDialogProps {
  context: CiteContext;
  onReplace: (entry: string) => void;
  onInsertBelow: (entry: string) => void;
  onClose: () => void;
}

const KIND_LABEL = {
  doi: 'DOI',
  isbn: 'ISBN',
  text: 'Author and title',
} as const;

/** Names for the candidate list: "LeCun, Bengio, Hinton" (first three). */
function authorLine(ref: Reference): string {
  const names = ref.authors.slice(0, 3).map((a) => a.family);
  return names.join(', ') + (ref.authors.length > 3 ? ' et al.' : '');
}

/** The entry's markdown shown as it will read: italics, links as their text. */
function Preview({ markdown }: { markdown: string }) {
  const plain = markdown.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1');
  const parts = plain.split(/_([^_]+)_/g);
  return (
    <>
      {parts.map((p, i) => (
        <Fragment key={i}>{i % 2 === 1 ? <em>{p}</em> : p}</Fragment>
      ))}
    </>
  );
}

/** Look up the selected DOI, ISBN or author-and-title and turn the match into a
    bibliography entry. The selected text is the only thing sent, and only to
    public bibliographic services (Crossref, DataCite, Open Library, Google Books). */
export default function CiteDialog({
  context,
  onReplace,
  onInsertBelow,
  onClose,
}: CiteDialogProps) {
  const configStyle = useConfigStore((s) => s.config?.citation_style);
  const [style, setStyle] = useState<CitationStyle>(
    (CITATION_STYLES.find((s) => s.value === configStyle)?.value ?? 'apa') as CitationStyle
  );
  const [candidates, setCandidates] = useState<Reference[] | null>(null);
  const [picked, setPicked] = useState(0);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    ipc
      .lookupReference(context.guess.kind, context.guess.value)
      .then((found) => current && setCandidates(found))
      .catch((e) => current && setError(String(e)));
    return () => {
      current = false;
    };
  }, [context.guess.kind, context.guess.value]);

  const chooseStyle = (value: CitationStyle) => {
    setStyle(value);
    // Remembered for next time; a failure to save is not worth interrupting for.
    void ipc.patchConfig({ citation_style: value }).catch(() => {});
  };

  const selected = candidates?.[picked];
  const entry = selected ? formatCitation(selected, style) : '';

  return (
    <Dialog title="Create citation" onClose={onClose}>
      <p className="hint" style={{ fontSize: '0.8rem', marginTop: 0 }}>
        {KIND_LABEL[context.guess.kind]}: <q>{context.text}</q>
        <br />
        Looked up in public bibliographic services; only this text is sent.
      </p>

      {!candidates && !error && <p role="status">Looking it up…</p>}
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}

      {candidates && (
        <>
          {candidates.length > 1 && (
            <fieldset style={{ border: 'none', padding: 0, margin: '0 0 0.6rem' }}>
              <legend style={{ fontSize: '0.8rem', color: 'var(--text-muted)' }}>Which one?</legend>
              <div style={{ maxHeight: '11rem', overflowY: 'auto' }}>
                {candidates.map((c, i) => (
                  <label
                    key={i}
                    className="field-row"
                    style={{ alignItems: 'flex-start', gap: '0.5rem', padding: '0.25rem 0' }}
                  >
                    <input
                      type="radio"
                      name="cite-candidate"
                      checked={picked === i}
                      onChange={() => setPicked(i)}
                    />
                    <span style={{ fontSize: '0.85rem' }}>
                      <strong>{c.title}</strong>
                      <br />
                      <span style={{ color: 'var(--text-muted)' }}>
                        {[authorLine(c), c.year, c.container_title ?? c.publisher, c.source]
                          .filter(Boolean)
                          .join(' · ')}
                      </span>
                    </span>
                  </label>
                ))}
              </div>
            </fieldset>
          )}

          <div className="field">
            <label htmlFor="cite-style">Style</label>
            <select
              id="cite-style"
              value={style}
              onChange={(e) => chooseStyle(e.target.value as CitationStyle)}
            >
              {CITATION_STYLES.map((s) => (
                <option key={s.value} value={s.value}>
                  {s.label}
                </option>
              ))}
            </select>
          </div>

          <div className="cite-preview" aria-label="Preview of the entry" aria-live="polite">
            <Preview markdown={entry} />
          </div>
          <p className="hint" style={{ fontSize: '0.75rem' }}>
            Titles are as published. Check the entry against your style guide before you submit.
          </p>
        </>
      )}

      <div className="form-actions">
        <button
          className="primary-btn"
          disabled={!selected}
          onClick={() => {
            onReplace(entry);
            onClose();
          }}
        >
          Replace selection
        </button>
        <button
          className="ghost-btn"
          disabled={!selected}
          onClick={() => {
            onInsertBelow(entry);
            onClose();
          }}
        >
          Insert below
        </button>
        <button className="ghost-btn" data-close onClick={onClose}>
          Cancel
        </button>
      </div>
    </Dialog>
  );
}
