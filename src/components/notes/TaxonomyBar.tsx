import { useRef, useState, type RefObject } from 'react';
import { folderPath } from '@/lib/folders';
import { GENERAL, useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';
import { FolderIcon } from './editor/icons';
import FolderPickerDialog from './FolderPickerDialog';
import GenrePickerDialog from './GenrePickerDialog';
import SubjectPickerDialog from './SubjectPickerDialog';
import WhyPopover from './WhyPopover';

export default function TaxonomyBar({
  kind,
  id,
  folderId,
  allowVault = true,
  onMoveFolder,
}: {
  kind: 'note' | 'source';
  id: string;
  folderId?: string;
  allowVault?: boolean;
  onMoveFolder?: (folderId: string) => Promise<void>;
}) {
  const taxonomy = useNotesStore((s) => s.currentTaxonomy);
  const folders = useNotesStore((s) => s.folders);
  const setItemGenre = useNotesStore((s) => s.setItemGenre);
  const addItemSubject = useNotesStore((s) => s.addItemSubject);
  const removeItemSubject = useNotesStore((s) => s.removeItemSubject);
  const setPrimarySubject = useNotesStore((s) => s.setPrimarySubject);
  const confirmItemTaxonomy = useNotesStore((s) => s.confirmItemTaxonomy);
  const resortItem = useNotesStore((s) => s.resortItem);

  const [resorting, setResorting] = useState(false);
  const [genrePickerOpen, setGenrePickerOpen] = useState(false);
  const [subjectPickerOpen, setSubjectPickerOpen] = useState(false);
  const [folderPickerOpen, setFolderPickerOpen] = useState(false);
  const [openWhy, setOpenWhy] = useState<
    { kind: 'genre' } | { kind: 'subject'; subjectId: string } | null
  >(null);

  const genreBtnRef = useRef<HTMLButtonElement>(null);
  const subjectBtnRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const warn = (e: unknown) => useToastStore.getState().show(String(e), 'warn');

  const cls = taxonomy?.classification ?? null;
  const subjects = taxonomy?.subjects ?? [];
  const activeSubject =
    openWhy?.kind === 'subject'
      ? (subjects.find((s) => s.subject_id === openWhy.subjectId) ?? null)
      : null;

  return (
    <div className="taxonomy-bar" aria-label="Genre and subjects">
      {cls ? (
        <button
          ref={genreBtnRef}
          type="button"
          className={`taxonomy-chip genre-chip${cls.needs_look ? ' needs-look' : ''}`}
          onClick={() => setOpenWhy((cur) => (cur?.kind === 'genre' ? null : { kind: 'genre' }))}
          title={`${cls.genre_name} (${cls.schema_type}) — click to see why or change`}
        >
          <span>{cls.genre_name}</span>
          {cls.set_by === 'user' && (
            <span className="lock-mark" title="Set by you">
              ●
            </span>
          )}
        </button>
      ) : (
        <button
          type="button"
          className="taxonomy-add-btn"
          onClick={() => setGenrePickerOpen(true)}
          title="Choose a genre"
        >
          + Genre
        </button>
      )}

      {subjects.map((sub) => (
        <button
          key={sub.subject_id}
          ref={(el) => {
            subjectBtnRefs.current[sub.subject_id] = el;
          }}
          type="button"
          className={`taxonomy-chip subject-chip${sub.is_primary ? ' primary' : ''}`}
          onClick={() =>
            setOpenWhy((cur) =>
              cur?.kind === 'subject' && cur.subjectId === sub.subject_id
                ? null
                : { kind: 'subject', subjectId: sub.subject_id }
            )
          }
          title={sub.description || sub.name}
        >
          {sub.is_primary && <span aria-label="Primary subject">★ </span>}
          <span>{sub.name}</span>
        </button>
      ))}

      {subjects.length < 4 && (
        <button
          type="button"
          className="taxonomy-add-btn"
          onClick={() => setSubjectPickerOpen(true)}
          title="Add subject"
        >
          + Subject
        </button>
      )}

      {folderId !== undefined &&
        onMoveFolder &&
        (folderId === GENERAL ? (
          <button
            type="button"
            className="taxonomy-add-btn"
            onClick={() => setFolderPickerOpen(true)}
            title="Move to a folder"
          >
            + Folder
          </button>
        ) : (
          <button
            type="button"
            className="taxonomy-chip folder-chip"
            onClick={() => setFolderPickerOpen(true)}
            title={`Folder: ${folderPath(folders, folderId)} — click to move to another folder`}
          >
            <FolderIcon />
            <span>{folderPath(folders, folderId)}</span>
          </button>
        ))}

      <button
        type="button"
        className="taxonomy-add-btn"
        disabled={resorting}
        onClick={() => {
          setResorting(true);
          void resortItem(kind, id)
            .catch(warn)
            .finally(() => setResorting(false));
        }}
        title="Re-sort genre and subjects automatically (preserves items you set)"
      >
        {resorting ? 'Sorting…' : 'Re-sort'}
      </button>

      {openWhy?.kind === 'genre' && cls && (
        <WhyPopover
          anchorRef={genreBtnRef}
          onClose={() => setOpenWhy(null)}
          kind="genre"
          classification={cls}
          onConfirm={() => confirmItemTaxonomy(kind, id, null).catch(warn)}
          onChangeGenre={() => setGenrePickerOpen(true)}
        />
      )}

      {openWhy?.kind === 'subject' && activeSubject && (
        <WhyPopover
          anchorRef={
            {
              current: subjectBtnRefs.current[activeSubject.subject_id] ?? null,
            } as RefObject<HTMLElement>
          }
          onClose={() => setOpenWhy(null)}
          kind="subject"
          subject={activeSubject}
          onConfirm={() => confirmItemTaxonomy(kind, id, activeSubject.subject_id).catch(warn)}
          onMakePrimary={() => setPrimarySubject(kind, id, activeSubject.subject_id).catch(warn)}
          onRemove={() => removeItemSubject(kind, id, activeSubject.subject_id).catch(warn)}
        />
      )}

      {genrePickerOpen && (
        <GenrePickerDialog
          currentGenreId={cls?.genre_id ?? null}
          onPick={(genreId, schemaType) => setItemGenre(kind, id, genreId, schemaType)}
          onClose={() => setGenrePickerOpen(false)}
        />
      )}

      {subjectPickerOpen && (
        <SubjectPickerDialog
          assignedIds={subjects.map((s) => s.subject_id)}
          onAdd={(subjectId) => addItemSubject(kind, id, subjectId)}
          onRemove={(subjectId) => removeItemSubject(kind, id, subjectId)}
          onClose={() => setSubjectPickerOpen(false)}
        />
      )}

      {folderPickerOpen && folderId !== undefined && onMoveFolder && (
        <FolderPickerDialog
          currentFolderId={folderId}
          allowVault={allowVault}
          onPick={(targetId) => onMoveFolder(targetId)}
          onClose={() => setFolderPickerOpen(false)}
        />
      )}
    </div>
  );
}
