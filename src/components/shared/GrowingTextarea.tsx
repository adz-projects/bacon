import {
  forwardRef,
  useEffect,
  useId,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { ipc } from '@/lib/ipc';
import { registerContextMenu, type MenuEntry } from '@/lib/contextMenu';
import { insertMention, mentionAt, type MentionQuery } from '@/lib/mentions';
import { isAndroid } from '@/lib/platform';
import { matchWordCase, replaceRange, wordRangeAt } from '@/lib/textareaSpellcheck';
import { useConfigStore } from '@/stores/configStore';
import { useToastStore } from '@/stores/toastStore';
import type { MentionCandidate } from '@/lib/types';
import FloatingPanel from '@/components/notes/editor/FloatingPanel';

/** Size a textarea to its content, at most `maxLines` lines tall. */
export function fitToLines(el: HTMLTextAreaElement, maxLines: number) {
  const style = getComputedStyle(el);
  const line = parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.4;
  const extra =
    parseFloat(style.paddingTop) +
    parseFloat(style.paddingBottom) +
    parseFloat(style.borderTopWidth) +
    parseFloat(style.borderBottomWidth);
  el.style.height = 'auto';
  const max = line * maxLines + extra;
  const wanted =
    el.scrollHeight + parseFloat(style.borderTopWidth) + parseFloat(style.borderBottomWidth);
  el.style.height = `${Math.min(wanted, max)}px`;
  el.style.overflowY = wanted > max ? 'auto' : 'hidden';
}

interface GrowingTextareaProps extends Omit<
  React.TextareaHTMLAttributes<HTMLTextAreaElement>,
  'onChange' | 'value'
> {
  value: string;
  onValueChange: (value: string) => void;
  /** Enter sends (Shift+Enter starts a new line). */
  onSubmit: () => void;
  maxLines?: number;
  /** Offer notes and sources after `@` (on by default). */
  mentions?: boolean;
}

/** How long typing pauses before the `@` list is looked up. */
const LOOKUP_DELAY_MS = 80;

/** A one-line chat box that grows downward as the question wraps, instead of
    the text running off its right edge. Enter sends; Shift+Enter breaks.
    Typing `@` offers notes and sources by title (`lib/mentions.ts`): ↑/↓ to
    move, Enter or Tab to choose, Escape to close. */
const GrowingTextarea = forwardRef<HTMLTextAreaElement, GrowingTextareaProps>(
  function GrowingTextarea(
    { value, onValueChange, onSubmit, maxLines = 8, mentions = true, ...rest },
    ref
  ) {
    const inner = useRef<HTMLTextAreaElement>(null);
    const panelRef = useRef<HTMLDivElement>(null);
    const valueRef = useRef(value);
    valueRef.current = value;
    const onValueChangeRef = useRef(onValueChange);
    onValueChangeRef.current = onValueChange;
    const spellEnabled = useConfigStore((s) => s.config?.spellcheck_enabled ?? true);
    const spellCheckAttr = rest.spellCheck ?? spellEnabled;
    useImperativeHandle(ref, () => inner.current!);
    useLayoutEffect(() => {
      if (inner.current) fitToLines(inner.current, maxLines);
    }, [value, maxLines]);

    // Right-click menu for comment replies, partner chat, Ask and folder chat:
    // keeps editing actions inside the textarea (never falling through to a
    // parent comment card menu) and offers Bacon's own spelling suggestions
    // and personal dictionary when spellcheck is enabled.
    useEffect(() => {
      const el = inner.current;
      if (!el || isAndroid()) return;
      return registerContextMenu(el, async () => {
        if (!spellCheckAttr) {
          return { groups: [], clipboard: true, selectAll: true, spelling: false };
        }
        const miss = wordRangeAt(el.value, el.selectionStart, el.selectionEnd);
        if (!miss) {
          return { groups: [], clipboard: true, selectAll: true, spelling: true };
        }
        const bad = await ipc.spellCheck([miss.word]).catch(() => [] as string[]);
        if (!bad.includes(miss.word)) {
          return { groups: [], clipboard: true, selectAll: true, spelling: false };
        }
        const suggestions = await ipc.spellSuggest(miss.word).catch(() => [] as string[]);
        const spell: MenuEntry[] = suggestions.map((s) => {
          const dressed = matchWordCase(miss.word, s);
          return {
            kind: 'item',
            label: dressed,
            run: () => {
              const current = valueRef.current;
              if (current.slice(miss.from, miss.to) !== miss.word) return;
              const next = replaceRange(current, miss.from, miss.to, dressed);
              onValueChangeRef.current(next.value);
              requestAnimationFrame(() => {
                el.focus();
                el.setSelectionRange(next.caret, next.caret);
              });
            },
          };
        });
        spell.push({
          kind: 'item',
          label: 'Add to dictionary',
          run: () => {
            void ipc
              .spellAddWord(miss.word)
              .then(() =>
                useToastStore.getState().show(`Added “${miss.word}” to your dictionary.`, 'info')
              )
              .catch(() => {});
          },
        });
        return { groups: [spell], clipboard: true, selectAll: true, spelling: false };
      });
    }, [spellCheckAttr]);

    const listId = useId();
    const [mention, setMention] = useState<MentionQuery | null>(null);
    const [items, setItems] = useState<MentionCandidate[]>([]);
    const [active, setActive] = useState(0);
    // Closed by Escape until the caret leaves this mention.
    const dismissedAt = useRef<number | null>(null);
    const open = mention !== null && items.length > 0;

    /** Re-read the mention at the caret (after typing, clicking, arrowing). */
    const track = () => {
      const el = inner.current;
      if (!mentions || !el || el.selectionStart !== el.selectionEnd) {
        setMention(null);
        return;
      }
      const found = mentionAt(el.value, el.selectionStart);
      if (found && dismissedAt.current === found.start) {
        setMention(null);
        return;
      }
      if (!found) dismissedAt.current = null;
      setMention((prev) =>
        prev && found && prev.start === found.start && prev.query === found.query ? prev : found
      );
    };

    const query = mention?.query;
    useEffect(() => {
      if (query === undefined) {
        setItems([]);
        return;
      }
      let live = true;
      const timer = setTimeout(() => {
        void ipc
          .mentionCandidates(query)
          .then((found) => {
            if (!live) return;
            setItems(found);
            setActive(0);
          })
          .catch(() => live && setItems([]));
      }, LOOKUP_DELAY_MS);
      return () => {
        live = false;
        clearTimeout(timer);
      };
    }, [query]);

    const choose = (item: MentionCandidate) => {
      const el = inner.current;
      if (!el || !mention) return;
      const next = insertMention(el.value, mention.start, el.selectionStart, item.title);
      onValueChange(next.value);
      setMention(null);
      setItems([]);
      requestAnimationFrame(() => {
        el.focus();
        el.setSelectionRange(next.caret, next.caret);
      });
    };

    const optionId = (i: number) => `${listId}-option-${i}`;

    return (
      <>
        <textarea
          {...rest}
          ref={inner}
          rows={1}
          spellCheck={spellCheckAttr}
          className={`growing-textarea${rest.className ? ` ${rest.className}` : ''}`}
          value={value}
          aria-autocomplete={mentions ? 'list' : undefined}
          aria-expanded={mentions ? open : undefined}
          aria-controls={open ? listId : undefined}
          aria-activedescendant={open ? optionId(active) : undefined}
          onChange={(e) => {
            onValueChange(e.target.value);
            track();
          }}
          onSelect={(e) => {
            rest.onSelect?.(e);
            track();
          }}
          onBlur={(e) => {
            rest.onBlur?.(e);
            setMention(null);
          }}
          onKeyDown={(e) => {
            if (open) {
              if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
                e.preventDefault();
                const step = e.key === 'ArrowDown' ? 1 : -1;
                setActive((i) => (i + step + items.length) % items.length);
                return;
              }
              if ((e.key === 'Enter' && !e.shiftKey) || e.key === 'Tab') {
                if (!e.nativeEvent.isComposing) {
                  e.preventDefault();
                  choose(items[active]);
                  return;
                }
              }
              if (e.key === 'Escape') {
                // Closes the list only, not a dialog around the composer.
                e.preventDefault();
                e.stopPropagation();
                dismissedAt.current = mention?.start ?? null;
                setMention(null);
                return;
              }
            }
            rest.onKeyDown?.(e);
            if (e.defaultPrevented) return;
            if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              onSubmit();
            }
          }}
        />
        {open && (
          <FloatingPanel
            anchorRef={inner as React.RefObject<HTMLElement>}
            panelRef={panelRef as React.RefObject<HTMLDivElement>}
            layoutKey={items.length}
            className="mention-list"
          >
            <ul id={listId} role="listbox" aria-label="Notes and sources">
              {items.map((item, i) => (
                <li
                  key={`${item.kind}:${item.id}`}
                  id={optionId(i)}
                  role="option"
                  aria-selected={i === active}
                  className={i === active ? 'active' : undefined}
                  // Chosen on mousedown, so the composer keeps its focus.
                  onMouseDown={(e) => {
                    e.preventDefault();
                    choose(item);
                  }}
                  onMouseEnter={() => setActive(i)}
                >
                  <span className="mention-title">{item.title}</span>
                  <span className="mention-meta">
                    {item.kind === 'source' ? 'Source' : 'Note'}
                    {item.folder ? ` · ${item.folder}` : ''}
                  </span>
                </li>
              ))}
            </ul>
          </FloatingPanel>
        )}
      </>
    );
  }
);

export default GrowingTextarea;
