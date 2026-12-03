import { useEffect, useRef, useState } from 'react';
import FloatingPanel from './editor/FloatingPanel';
import { ExportIcon, MoreIcon, TrashIcon } from './editor/icons';

/** The note header's ⋯ menu: the less frequent actions (Export, Delete), so
    Delete is never a single click away. Keyboard: Enter/Space/↓ opens and
    focuses the first item, ↑/↓ move, Escape closes and returns focus. */
export default function NoteMoreMenu({
  onExport,
  onDelete,
  isStyleSample,
  onToggleStyleSample,
}: {
  onExport: () => void;
  onDelete: () => void;
  isStyleSample?: boolean;
  onToggleStyleSample?: () => void;
}) {
  const [open, setOpen] = useState(false);
  const anchorRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const items = () =>
      Array.from(panelRef.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? []);
    requestAnimationFrame(() => items()[0]?.focus());
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        setOpen(false);
        anchorRef.current?.focus();
      } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        const list = items();
        const at = list.indexOf(document.activeElement as HTMLButtonElement);
        const next = (at + (e.key === 'ArrowDown' ? 1 : -1) + list.length) % list.length;
        list[next]?.focus();
      }
    };
    const onClick = (e: MouseEvent) => {
      const target = e.target as Node;
      if (!anchorRef.current?.contains(target) && !panelRef.current?.contains(target)) {
        setOpen(false);
      }
    };
    window.addEventListener('keydown', onKey);
    window.addEventListener('mousedown', onClick);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('mousedown', onClick);
    };
  }, [open]);

  const choose = (action: () => void) => {
    setOpen(false);
    action();
  };

  return (
    <>
      <button
        ref={anchorRef}
        className="header-btn"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label="More actions"
        title="More actions"
        onClick={() => setOpen((o) => !o)}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown' && !open) {
            e.preventDefault();
            setOpen(true);
          }
        }}
      >
        <MoreIcon />
      </button>
      {open && (
        <FloatingPanel
          anchorRef={anchorRef}
          panelRef={panelRef}
          below
          className="style-menu note-more-menu"
          role="menu"
          ariaLabel="More actions"
        >
          {onToggleStyleSample && (
            <button role="menuitem" onClick={() => choose(onToggleStyleSample)}>
              <span>{isStyleSample ? '✓ ' : ''}Use as style sample</span>
            </button>
          )}
          <button role="menuitem" onClick={() => choose(onExport)}>
            <ExportIcon />
            Export…
          </button>
          <button role="menuitem" className="danger-item" onClick={() => choose(onDelete)}>
            <TrashIcon />
            Delete note
          </button>
        </FloatingPanel>
      )}
    </>
  );
}
