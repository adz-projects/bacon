import { useNotesStore } from '@/stores/notesStore';
import { ROOT_DROP, useDndStore } from '@/lib/dnd';

/** The label that follows the pointer during an in-app drag, naming where it
    would land. Purely visual: it ignores the pointer. */
export default function DragGhost() {
  const item = useDndStore((s) => s.item);
  const x = useDndStore((s) => s.x);
  const y = useDndStore((s) => s.y);
  const overId = useDndStore((s) => s.overId);
  const folders = useNotesStore((s) => s.folders);
  if (!item) return null;

  const target =
    overId === ROOT_DROP
      ? 'top level'
      : overId
        ? (folders.find((f) => f.id === overId)?.name ?? null)
        : null;

  return (
    <div
      className={`drag-ghost${target ? ' can-drop' : ''}`}
      style={{ left: x + 14, top: y + 14 }}
      role="presentation"
    >
      <span className="drag-ghost-label">
        {item.group && item.group.length > 1
          ? `${item.group.length} items`
          : item.label || 'Untitled'}
      </span>
      {target && <span className="drag-ghost-target">→ {target}</span>}
    </div>
  );
}
