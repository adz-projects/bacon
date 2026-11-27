import { getCurrentWindow } from '@tauri-apps/api/window';
import { breadcrumbFor } from '@/lib/breadcrumb';
import { goBack } from '@/lib/citations';
import { isAndroid } from '@/lib/platform';
import { useNavStore } from '@/stores/navStore';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import SaveStatus from '@/components/shared/SaveStatus';

export default function TitleBar() {
  const note = useNotesStore((s) => s.currentNote);
  const source = useNotesStore((s) => s.currentSource);
  const folders = useNotesStore((s) => s.folders);
  const selectFolder = useNotesStore((s) => s.selectFolder);
  const selectedFolderId = useNotesStore((s) => s.selectedFolderId);
  const view = useRouteStore((s) => s.view);
  const goto = useRouteStore((s) => s.goto);
  const toggleTree = useNotesStore((s) => s.toggleTree);
  const backTo = useNavStore((s) => s.back[s.back.length - 1] ?? null);

  if (isAndroid()) return null;
  const win = getCurrentWindow();

  // Where the open note (or source) lives: Folder > Subfolder > Title.
  const item = note
    ? { folderId: note.folder_id, title: note.title }
    : source
      ? { folderId: source.folder_id, title: source.title }
      : null;
  // With nothing open, a folder being browsed shows its own path (the last
  // folder is where you are, so it is not a link).
  const browsed =
    !item && view === 'notes' && selectedFolderId
      ? breadcrumbFor(folders, selectedFolderId, null).map((c, i, all) =>
          i === all.length - 1 ? { ...c, folderId: null } : c
        )
      : [];
  const crumbs = item ? breadcrumbFor(folders, item.folderId, item.title) : browsed;

  return (
    <div className="titlebar">
      <div className="titlebar-drag" data-tauri-drag-region>
        {crumbs.length === 0 ? (
          <span className="titlebar-title">Bacon</span>
        ) : (
          <nav className="breadcrumb" aria-label="Where this note is">
            <ol>
              {crumbs.map((c, i) => (
                <li key={i}>
                  {i > 0 && (
                    <span className="crumb-sep" aria-hidden="true">
                      ›
                    </span>
                  )}
                  {c.folderId ? (
                    <button
                      className="crumb"
                      title={`Show everything in ${c.label}`}
                      onClick={() => {
                        void selectFolder(c.folderId).then(() => goto('notes'));
                      }}
                    >
                      {c.label}
                    </button>
                  ) : (
                    <span className="crumb current" aria-current="page">
                      {c.label}
                    </span>
                  )}
                </li>
              ))}
            </ol>
          </nav>
        )}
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
        {backTo && (
          // Where a citation was opened from (Alt+Left).
          <button
            className="icon-btn titlebar-back"
            onClick={() => void goBack()}
            aria-label={`Back to ${backTo.title || 'Untitled'}`}
            title={`Back to “${backTo.title || 'Untitled'}” (Alt+Left)`}
          >
            ←<span className="titlebar-back-label">{backTo.title || 'Untitled'}</span>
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
      <div className="titlebar-status">
        <SaveStatus />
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
