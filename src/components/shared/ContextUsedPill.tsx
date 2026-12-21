import { useState } from 'react';
import type { ContextUsed } from '@/lib/types';

function summaryParts(c: ContextUsed): string[] {
  const parts: string[] = [];
  if (c.craft_only) {
    parts.push('Craft turn');
  } else if (c.sources > 0) {
    parts.push(`${c.sources} source${c.sources === 1 ? '' : 's'}`);
  }
  if (c.style_sheet) parts.push('Style sheet');
  else if (c.author_samples > 0) {
    parts.push(`${c.author_samples} sample${c.author_samples === 1 ? '' : 's'}`);
  }
  if (c.open_comments > 0) {
    parts.push(`${c.open_comments} comment${c.open_comments === 1 ? '' : 's'}`);
  }
  if (c.protected > 0) {
    parts.push(`${c.protected} protected`);
  }
  if (c.web_enabled) parts.push('Web on');
  return parts;
}

function detailLines(c: ContextUsed): string[] {
  const lines: string[] = [];
  if (c.craft_only) {
    lines.push('Focused on this note and selection (skipped weak library matches).');
  } else if (c.sources > 0) {
    lines.push(`${c.sources} passage${c.sources === 1 ? '' : 's'} from other notes and sources.`);
  } else {
    lines.push('No passages from other notes or sources matched.');
  }
  if (c.note_mode === 'diff') lines.push('Sent only the changed lines of this note.');
  else if (c.note_mode === 'unchanged') lines.push('Note was unchanged since the previous turn.');
  else lines.push('Sent the full note.');
  if (c.style_sheet) lines.push('Included your style sheet.');
  else if (c.author_samples > 0) {
    lines.push(`Included ${c.author_samples} writing sample${c.author_samples === 1 ? '' : 's'}.`);
  }
  if (c.open_comments > 0) {
    lines.push(
      `Included ${c.open_comments} other open margin comment${c.open_comments === 1 ? '' : 's'}.`
    );
  }
  if (c.protected > 0) {
    lines.push(
      `Marked ${c.protected} protected passage${c.protected === 1 ? '' : 's'} to leave intact.`
    );
  }
  lines.push(c.web_enabled ? 'Web search was available.' : 'Web search was off.');
  return lines;
}

export default function ContextUsedPill({ context }: { context?: ContextUsed | null }) {
  const [open, setOpen] = useState(false);
  if (!context) return null;
  const parts = summaryParts(context);
  const label = parts.length > 0 ? parts.join(' · ') : 'Note only';

  return (
    <div className="context-pill">
      <button
        type="button"
        className="context-pill-btn"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        title="Show what context Bacon sent on this reply"
      >
        {label}
      </button>
      {open && (
        <ul className="context-pill-list">
          {detailLines(context).map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}
    </div>
  );
}
