import { useEffect, useRef, useState, type MutableRefObject } from 'react';
import { styleLabel, type BlockStyle } from '@/lib/markdown';
import type { EditorController } from './Editor';

interface ToolbarProps {
  controllerRef: MutableRefObject<EditorController | null>;
  style: BlockStyle;
  words: number;
  onFocusTitle: () => void;
  onComment: () => void;
}

const MENU_STYLES: { label: string; style: BlockStyle | 'title' }[] = [
  { label: 'Title', style: 'title' },
  { label: 'Heading 1', style: { kind: 'heading', level: 1 } },
  { label: 'Heading 2', style: { kind: 'heading', level: 2 } },
  { label: 'Heading 3', style: { kind: 'heading', level: 3 } },
  { label: 'Heading 4', style: { kind: 'heading', level: 4 } },
  { label: 'Heading 5', style: { kind: 'heading', level: 5 } },
  { label: 'Heading 6', style: { kind: 'heading', level: 6 } },
  { label: 'Body', style: { kind: 'body' } },
  { label: 'Quote', style: { kind: 'quote' } },
  { label: 'Code', style: { kind: 'code' } },
];

export default function Toolbar({
  controllerRef,
  style,
  words,
  onFocusTitle,
  onComment,
}: ToolbarProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!menuOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setMenuOpen(false);
    };
    const onClick = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) setMenuOpen(false);
    };
    window.addEventListener('keydown', onKey);
    window.addEventListener('mousedown', onClick);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('mousedown', onClick);
    };
  }, [menuOpen]);

  const call = (fn: (c: EditorController) => void) => {
    const controller = controllerRef.current;
    if (controller) fn(controller);
  };

  return (
    <div className="toolbar" role="toolbar" aria-label="Formatting">
      <div style={{ position: 'relative' }} ref={menuRef}>
        <button
          className="style-menu-trigger"
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          onClick={() => setMenuOpen((o) => !o)}
        >
          {styleLabel(style)} ▾
        </button>
        {menuOpen && (
          <div className="style-menu" role="menu">
            {MENU_STYLES.map((item) => (
              <button
                key={item.label}
                role="menuitem"
                className={
                  item.style !== 'title' && styleLabel(item.style) === styleLabel(style)
                    ? 'current'
                    : ''
                }
                onClick={() => {
                  setMenuOpen(false);
                  if (item.style === 'title') onFocusTitle();
                  else call((c) => c.applyStyle(item.style as BlockStyle));
                }}
              >
                {item.label}
              </button>
            ))}
          </div>
        )}
      </div>
      <span className="divider" aria-hidden="true" />
      <button
        onClick={() => call((c) => c.insertTable())}
        aria-label="Insert table"
        title="Insert table"
      >
        ⊞ Table
      </button>
      <button
        onClick={() => call((c) => c.toggleList(false))}
        aria-label="Bulleted list"
        title="Bulleted list"
      >
        • List
      </button>
      <button
        onClick={() => call((c) => c.toggleList(true))}
        aria-label="Numbered list"
        title="Numbered list"
      >
        1. List
      </button>
      <span className="divider" aria-hidden="true" />
      <button
        onClick={onComment}
        aria-label="Comment on the selected text"
        title="Select text, then comment"
      >
        Comment
      </button>
      <span className="word-count" aria-live="polite">
        {words} words
      </span>
    </div>
  );
}
