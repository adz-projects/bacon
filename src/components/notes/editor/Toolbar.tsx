import { useEffect, useRef, useState, type MutableRefObject, type ReactNode } from 'react';
import { styleLabel, type BlockStyle } from '@/lib/markdown';
import type { EditorController } from './Editor';
import type { MarkState } from './formatting';
import {
  BulletListIcon,
  CodeBlockIcon,
  CodeIcon,
  CommentIcon,
  LinkIcon,
  NumberedListIcon,
  QuoteIcon,
  TableIcon,
} from './icons';

interface ToolbarProps {
  controllerRef: MutableRefObject<EditorController | null>;
  style: BlockStyle;
  /** Which inline formats the cursor or selection is in. */
  marks: MarkState;
  words: number;
  onFocusTitle: () => void;
  onComment: () => void;
  onLink: () => void;
}

/** The heading-style dropdown: what the current line is, as a paragraph style. */
const MENU_STYLES: { label: string; style: BlockStyle | 'title' }[] = [
  { label: 'Title', style: 'title' },
  { label: 'Heading 1', style: { kind: 'heading', level: 1 } },
  { label: 'Heading 2', style: { kind: 'heading', level: 2 } },
  { label: 'Heading 3', style: { kind: 'heading', level: 3 } },
  { label: 'Heading 4', style: { kind: 'heading', level: 4 } },
  { label: 'Heading 5', style: { kind: 'heading', level: 5 } },
  { label: 'Heading 6', style: { kind: 'heading', level: 6 } },
  { label: 'Body', style: { kind: 'body' } },
];

interface ToolButtonProps {
  label: string;
  title: string;
  pressed?: boolean;
  className?: string;
  onClick: () => void;
  children: ReactNode;
}

function ToolButton({ label, title, pressed, className, onClick, children }: ToolButtonProps) {
  return (
    <button
      className={`tool-btn${pressed ? ' active' : ''}${className ? ` ${className}` : ''}`}
      aria-label={label}
      aria-pressed={pressed}
      title={title}
      // Keep the editor's selection while the button is pressed.
      onMouseDown={(e) => e.preventDefault()}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

const Divider = () => <span className="divider" aria-hidden="true" />;

/** The formatting bar, laid out like Slack's composer: text formats, link,
    lists, quote, code and code block; plus a heading-style menu, a table and
    comment. */
export default function Toolbar({
  controllerRef,
  style,
  marks,
  words,
  onFocusTitle,
  onComment,
  onLink,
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
          aria-label="Text style"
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
      <Divider />
      <ToolButton
        label="Bold"
        title="Bold (Ctrl+B)"
        className="is-bold"
        pressed={marks.bold}
        onClick={() => call((c) => c.toggleMark('bold'))}
      >
        B
      </ToolButton>
      <ToolButton
        label="Italic"
        title="Italic (Ctrl+I)"
        className="is-italic"
        pressed={marks.italic}
        onClick={() => call((c) => c.toggleMark('italic'))}
      >
        I
      </ToolButton>
      <ToolButton
        label="Strikethrough"
        title="Strikethrough (Ctrl+Shift+X)"
        className="is-strike"
        pressed={marks.strike}
        onClick={() => call((c) => c.toggleMark('strike'))}
      >
        S
      </ToolButton>
      <Divider />
      <ToolButton label="Link" title="Link (Ctrl+Shift+U)" pressed={marks.link} onClick={onLink}>
        <LinkIcon />
      </ToolButton>
      <Divider />
      <ToolButton
        label="Numbered list"
        title="Numbered list (Ctrl+Shift+7)"
        pressed={style.kind === 'list' && style.ordered}
        onClick={() => call((c) => c.toggleList(true))}
      >
        <NumberedListIcon />
      </ToolButton>
      <ToolButton
        label="Bulleted list"
        title="Bulleted list (Ctrl+Shift+8)"
        pressed={style.kind === 'list' && !style.ordered}
        onClick={() => call((c) => c.toggleList(false))}
      >
        <BulletListIcon />
      </ToolButton>
      <ToolButton
        label="Quote"
        title="Quote (Ctrl+Shift+9)"
        pressed={style.kind === 'quote'}
        onClick={() => call((c) => c.toggleQuote())}
      >
        <QuoteIcon />
      </ToolButton>
      <Divider />
      <ToolButton
        label="Code"
        title="Code (Ctrl+Shift+C)"
        pressed={marks.code}
        onClick={() => call((c) => c.toggleMark('code'))}
      >
        <CodeIcon />
      </ToolButton>
      <ToolButton
        label="Code block"
        title="Code block (Ctrl+Alt+Shift+C)"
        pressed={style.kind === 'code'}
        onClick={() => call((c) => c.toggleCodeBlock())}
      >
        <CodeBlockIcon />
      </ToolButton>
      <Divider />
      <ToolButton
        label="Insert table"
        title="Insert table"
        onClick={() => call((c) => c.insertTable())}
      >
        <TableIcon />
      </ToolButton>
      <ToolButton
        label="Comment on the selected text"
        title="Comment (Ctrl+Alt+M) — select text first"
        onClick={onComment}
      >
        <CommentIcon />
      </ToolButton>
      <span className="word-count" aria-live="polite">
        {words} words
      </span>
    </div>
  );
}
