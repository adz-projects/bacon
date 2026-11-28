import { useEffect, useMemo, useRef, useState, type MutableRefObject, type ReactNode } from 'react';
import { hint, resolveBindings } from '@/lib/hotkeys';
import { styleLabel, type BlockStyle, type TextStats } from '@/lib/markdown';
import { useConfigStore } from '@/stores/configStore';
import type { EditorController } from './Editor';
import TablePicker from './TablePicker';
import FloatingPanel from './FloatingPanel';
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
  onFocusTitle: () => void;
  onComment: () => void;
  /** Whether the comment button is offered (not for vault notes). Default true. */
  canComment?: boolean;
  onLink: () => void;
  /** The note's counts, and the selection's while there is one. */
  stats?: TextStats;
  selectionStats?: TextStats | null;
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

const number = new Intl.NumberFormat();
const plural = (n: number, one: string) => `${number.format(n)} ${one}${n === 1 ? '' : 's'}`;

/** The note's word count (the selection's, of the note's, while text is
    selected), with characters and reading time on hover. Text, not a control:
    it never takes focus or announces itself on every keystroke. */
function WordCount({ stats, selection }: { stats: TextStats; selection: TextStats | null }) {
  const shown = selection && selection.words > 0 ? selection : null;
  const label = shown
    ? `${number.format(shown.words)} of ${plural(stats.words, 'word')}`
    : plural(stats.words, 'word');
  const of = shown ?? stats;
  const detail = [
    plural(of.characters, 'character'),
    `${number.format(of.charactersNoSpaces)} without spaces`,
    of.minutes > 0 ? `${of.minutes} min read` : null,
  ]
    .filter(Boolean)
    .join(' · ');
  return (
    <span className="word-count" title={shown ? `Selected: ${detail}` : detail}>
      {label}
    </span>
  );
}

/** The formatting bar, laid out like Slack's composer: text formats, link,
    lists, quote, code and code block; plus a heading-style menu, a table and
    comment. */
export default function Toolbar({
  controllerRef,
  style,
  marks,
  onFocusTitle,
  onComment,
  canComment = true,
  onLink,
  stats,
  selectionStats,
}: ToolbarProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const hotkeys = useConfigStore((c) => c.config?.hotkeys);
  const askShortcut = useConfigStore((c) => c.config?.ask_shortcut);
  const bindings = useMemo(
    () => resolveBindings({ hotkeys, ask_shortcut: askShortcut }),
    [hotkeys, askShortcut]
  );
  const ribbonTop = useConfigStore((c) => c.config?.ribbon_position) === 'top';
  const menuRef = useRef<HTMLDivElement>(null);
  const menuPanelRef = useRef<HTMLDivElement>(null);
  const [tableOpen, setTableOpen] = useState(false);
  const tableRef = useRef<HTMLDivElement>(null);
  const tablePanelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!tableOpen) return;
    const onClick = (e: MouseEvent) => {
      const target = e.target as Node;
      if (!tableRef.current?.contains(target) && !tablePanelRef.current?.contains(target)) {
        setTableOpen(false);
      }
    };
    window.addEventListener('mousedown', onClick);
    return () => window.removeEventListener('mousedown', onClick);
  }, [tableOpen]);

  useEffect(() => {
    if (!menuOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setMenuOpen(false);
    };
    const onClick = (e: MouseEvent) => {
      const target = e.target as Node;
      if (!menuRef.current?.contains(target) && !menuPanelRef.current?.contains(target)) {
        setMenuOpen(false);
      }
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
    <div
      className={`toolbar${ribbonTop ? ' toolbar-top' : ''}`}
      role="toolbar"
      aria-label="Formatting"
    >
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
          <FloatingPanel
            anchorRef={menuRef}
            panelRef={menuPanelRef}
            below={ribbonTop}
            className="style-menu"
            role="menu"
          >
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
          </FloatingPanel>
        )}
      </div>
      <Divider />
      <ToolButton
        label="Bold"
        title={`Bold${hint(bindings, 'bold')}`}
        className="is-bold"
        pressed={marks.bold}
        onClick={() => call((c) => c.toggleMark('bold'))}
      >
        B
      </ToolButton>
      <ToolButton
        label="Italic"
        title={`Italic${hint(bindings, 'italic')}`}
        className="is-italic"
        pressed={marks.italic}
        onClick={() => call((c) => c.toggleMark('italic'))}
      >
        I
      </ToolButton>
      <ToolButton
        label="Strikethrough"
        title={`Strikethrough${hint(bindings, 'strike')}`}
        className="is-strike"
        pressed={marks.strike}
        onClick={() => call((c) => c.toggleMark('strike'))}
      >
        S
      </ToolButton>
      <Divider />
      <ToolButton
        label="Link"
        title={`Link${hint(bindings, 'link')}`}
        pressed={marks.link}
        onClick={onLink}
      >
        <LinkIcon />
      </ToolButton>
      <Divider />
      <ToolButton
        label="Numbered list"
        title={`Numbered list${hint(bindings, 'ordered')}`}
        pressed={style.kind === 'list' && style.ordered}
        onClick={() => call((c) => c.toggleList(true))}
      >
        <NumberedListIcon />
      </ToolButton>
      <ToolButton
        label="Bulleted list"
        title={`Bulleted list${hint(bindings, 'bullets')}`}
        pressed={style.kind === 'list' && !style.ordered}
        onClick={() => call((c) => c.toggleList(false))}
      >
        <BulletListIcon />
      </ToolButton>
      <ToolButton
        label="Quote"
        title={`Quote${hint(bindings, 'quote')}`}
        pressed={style.kind === 'quote'}
        onClick={() => call((c) => c.toggleQuote())}
      >
        <QuoteIcon />
      </ToolButton>
      <Divider />
      <ToolButton
        label="Code"
        title={`Code${hint(bindings, 'code')}`}
        pressed={marks.code}
        onClick={() => call((c) => c.toggleMark('code'))}
      >
        <CodeIcon />
      </ToolButton>
      <ToolButton
        label="Code block"
        title={`Code block${hint(bindings, 'codeblock')}`}
        pressed={style.kind === 'code'}
        onClick={() => call((c) => c.toggleCodeBlock())}
      >
        <CodeBlockIcon />
      </ToolButton>
      <Divider />
      <div style={{ position: 'relative' }} ref={tableRef}>
        <ToolButton
          label="Insert table"
          title="Insert table"
          pressed={tableOpen}
          onClick={() => setTableOpen((o) => !o)}
        >
          <TableIcon />
        </ToolButton>
        {tableOpen && (
          <TablePicker
            anchorRef={tableRef}
            panelRef={tablePanelRef}
            below={ribbonTop}
            onClose={() => {
              setTableOpen(false);
              controllerRef.current?.focus();
            }}
            onPick={(rows, cols) => {
              setTableOpen(false);
              call((c) => c.insertTable(rows, cols));
            }}
          />
        )}
      </div>
      {canComment && (
        <ToolButton
          label="Comment on the selected text"
          title={`Comment${hint(bindings, 'comment')} — select text first`}
          onClick={onComment}
        >
          <CommentIcon />
        </ToolButton>
      )}
      {stats && <WordCount stats={stats} selection={selectionStats ?? null} />}
    </div>
  );
}
