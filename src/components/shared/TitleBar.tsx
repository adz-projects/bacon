import { getCurrentWindow } from '@tauri-apps/api/window';
import { isAndroid } from '@/lib/platform';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';

export default function TitleBar() {
  const noteTitle = useNotesStore((s) => s.currentNote?.title);
  const view = useRouteStore((s) => s.view);
  const goto = useRouteStore((s) => s.goto);
  const toggleTree = useNotesStore((s) => s.toggleTree);

  if (isAndroid()) return null;
  const win = getCurrentWindow();

  return (
    <div className="titlebar">
      <div className="titlebar-drag" data-tauri-drag-region>
        <span className="titlebar-title">{noteTitle || 'Bacon'}</span>
      </div>
      <div className="titlebar-left">
        {view === 'notes' && (
          <button
            className="icon-btn"
            onClick={toggleTree}
            aria-label="Toggle folder tree"
            title="Folders"
          >
            ☰
          </button>
        )}
        {view !== 'notes' && (
          <button className="icon-btn" onClick={() => goto('notes')} aria-label="Back to notes">
            ← Notes
          </button>
        )}
        {view === 'notes' && (
          <button
            className="icon-btn"
            onClick={() => goto('search')}
            aria-label="Search the library"
          >
            Search
          </button>
        )}
        {view === 'notes' && (
          <button className="icon-btn" onClick={() => goto('settings')} aria-label="Open settings">
            Settings
          </button>
        )}
      </div>
      <div className="titlebar-buttons">
        <button onClick={() => void win.minimize()} aria-label="Minimize">
          —
        </button>
        <button onClick={() => void win.toggleMaximize()} aria-label="Maximize or restore">
          □
        </button>
        <button onClick={() => void win.close()} aria-label="Close">
          ✕
        </button>
      </div>
    </div>
  );
}
