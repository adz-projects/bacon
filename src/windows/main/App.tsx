import { useEffect, useRef } from 'react';
import {
  ipc,
  onApprovalDecided,
  onApprovalRequested,
  onApprovalResolved,
  onFilingFiled,
  onProviderSwitched,
} from '@/lib/ipc';
import { useApprovalStore } from '@/stores/approvalStore';
import { matchesShortcut, parseShortcut } from '@/lib/shortcut';
import { useAskStore } from '@/stores/askStore';
import { useConfigStore } from '@/stores/configStore';
import { GENERAL, useNotesStore } from '@/stores/notesStore';
import { useChatStore } from '@/stores/chatStore';
import { usePartnerStore } from '@/stores/partnerStore';
import { useRouteStore } from '@/stores/routeStore';
import { useStackStore } from '@/stores/stackStore';
import { useToastStore } from '@/stores/toastStore';
import { useVaultStore } from '@/stores/vaultStore';
import TitleBar from '@/components/shared/TitleBar';
import Banners from '@/components/shared/Banners';
import Toast from '@/components/shared/Toast';
import ApprovalCard from '@/components/shared/ApprovalCard';
import ContextMenu from '@/components/shared/ContextMenu';
import NotesView from '@/components/notes/NotesView';
import SearchView from '@/components/search/SearchView';
import FolderChatView from '@/components/chat/FolderChatView';
import AskBox from '@/components/ask/AskBox';
import SettingsView from '@/components/settings/SettingsView';
import { resolveBindings } from '@/lib/hotkeys';
import { openFind } from '@/lib/findTarget';
import { goBack } from '@/lib/citations';
import { useNavStore } from '@/stores/navStore';
import { applyZoom, zoomStep } from '@/lib/zoom';
import WizardView from '@/components/wizard/WizardView';
import { installCloseGuard } from '@/lib/closeWindow';

export default function App() {
  const view = useRouteStore((s) => s.view);
  const askOpen = useAskStore((s) => s.open);
  const setAskOpen = useAskStore((s) => s.setOpen);
  const zoom = useConfigStore((s) => s.config?.zoom ?? 1);
  const started = useRef(false);

  // Every window applies the shared note zoom.
  useEffect(() => {
    applyZoom(zoom);
  }, [zoom]);

  // The stores start once (StrictMode mounts effects twice in development).
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    void (async () => {
      // Each step stands alone: one that fails (a database busy at startup)
      // must not leave the ones after it without their listeners.
      const step = async (name: string, run: () => Promise<void>) => {
        try {
          await run();
        } catch (e) {
          console.error(`${name} did not start:`, e);
          useToastStore.getState().show(`Part of Bacon did not start (${name}): ${e}`, 'warn');
        }
      };
      await step('settings', useConfigStore.getState().init);
      const config = useConfigStore.getState().config;
      const needsWizard = Boolean(config && !config.setup_completed);
      if (needsWizard) {
        useRouteStore.getState().goto('wizard');
      }
      await step('engine status', useStackStore.getState().init);
      await step('notes', () => useNotesStore.getState().init(!needsWizard));
      await step('writing partner', usePartnerStore.getState().init);
      await step('chats', useChatStore.getState().init);
      await step('vault', useVaultStore.getState().init);
    })();
  }, []);

  // Closing the window saves the open note first.
  useEffect(() => {
    const guard = installCloseGuard();
    return () => void guard.then((off) => off()).catch(() => {});
  }, []);

  // The listeners follow the effect's own lifecycle, so StrictMode's
  // mount/unmount/mount leaves exactly one of each registered.
  useEffect(() => {
    void useApprovalStore.getState().hydrate();
    const unApprovalReq = onApprovalRequested((p) => {
      useApprovalStore.getState().enqueue(p);
    });
    const unApprovalRes = onApprovalResolved((r) => {
      useApprovalStore.getState().resolve(r.action_id);
    });
    const unApproval = onApprovalDecided((a) => {
      // Only toast automatic denials; when the user clicks Don't allow on the
      // HITL card they already know what they declined.
      // A library search outside a folder chat's folder is the model's slip: it
      // is told what to do instead, and there is nothing for the user in it.
      const modelsOwn = /^bacon_(search|read_)/.test(a.tool_name);
      if (a.decision === 'reject' && a.auto !== false && !modelsOwn) {
        useToastStore
          .getState()
          .show(`Denied ${a.tool_name}: ${a.reason ?? 'not a read inside Bacon’s data'}`, 'warn');
      }
    });
    const unFiling = onFilingFiled((f) => {
      void useNotesStore.getState().refreshLists();
      useToastStore
        .getState()
        .show(`Filed “${f.title || 'Untitled'}” to ${f.folder_name}.`, 'info', {
          label: 'Undo',
          run: () => {
            void ipc
              .undoFiling(f.entry_id)
              .then(() => useNotesStore.getState().refreshLists())
              .catch((e) => useToastStore.getState().show(String(e), 'warn'));
          },
        });
    });
    const unSwitched = onProviderSwitched((p) => {
      useToastStore.getState().show(`${p.from} did not answer; using ${p.to}.`, 'info');
    });
    return () => {
      void unApprovalReq.then((fn) => fn());
      void unApprovalRes.then((fn) => fn());
      void unApproval.then((fn) => fn());
      void unFiling.then((fn) => fn());
      void unSwitched.then((fn) => fn());
    };
  }, []);

  // Ask-everything shortcut: one keystroke from anywhere, including while
  // editing (spec rule 1). Rebindable in Advanced settings.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const config = useConfigStore.getState().config;
      const bindings = resolveBindings(config);
      const ask = parseShortcut(bindings.ask);
      if (ask && matchesShortcut(e, ask)) {
        e.preventDefault();
        // Opens and focuses the panel; from inside it, closes it.
        const panel = document.querySelector<HTMLElement>('.ask-panel');
        if (!useAskStore.getState().open) setAskOpen(true);
        else if (panel?.contains(document.activeElement)) setAskOpen(false);
        else panel?.querySelector<HTMLTextAreaElement>('textarea')?.focus();
        return;
      }
      // Alt+Left: back to where a citation was opened from.
      if (
        !e.defaultPrevented &&
        e.altKey &&
        !e.ctrlKey &&
        !e.shiftKey &&
        !e.metaKey &&
        e.key === 'ArrowLeft' &&
        useNavStore.getState().back.length > 0
      ) {
        e.preventDefault();
        void goBack();
        return;
      }
      // Ctrl+F outside the note's text: the open note's (or source's) find
      // bar. Inside the text CodeMirror has already handled it. The
      // browser's own find is off (context_menu.rs).
      if (
        !e.defaultPrevented &&
        e.ctrlKey &&
        !e.altKey &&
        !e.shiftKey &&
        !e.metaKey &&
        e.key.toLowerCase() === 'f'
      ) {
        e.preventDefault();
        openFind();
        return;
      }
      // Note zoom: Ctrl+= / Ctrl+- / Ctrl+0 scale the note's text only (the
      // webview's own zoom hotkeys are off).
      if (!e.defaultPrevented && e.ctrlKey && !e.altKey && !e.metaKey) {
        const k = e.key;
        const dir =
          k === '=' || k === '+'
            ? 1
            : k === '-' && !e.shiftKey
              ? -1
              : k === '0' && !e.shiftKey
                ? 0
                : null;
        if (dir !== null) {
          e.preventDefault();
          const curCfg = useConfigStore.getState().config;
          const next = zoomStep(curCfg?.zoom ?? 1, dir);
          if (curCfg) useConfigStore.setState({ config: { ...curCfg, zoom: next } });
          applyZoom(next);
          void ipc.patchConfig({ zoom: next }).catch(() => {});
          return;
        }
      }
      // A new note from anywhere: in the open note's (or source's) folder,
      // else the folder being browsed (General when there is none).
      const newNote = parseShortcut(bindings.newNote);
      if (!e.defaultPrevented && newNote && matchesShortcut(e, newNote)) {
        e.preventDefault();
        const route = useRouteStore.getState();
        if (route.view === 'wizard') return;
        const notes = useNotesStore.getState();
        const folder =
          notes.currentNote?.folder_id ?? notes.currentSource?.folder_id ?? notes.selectedFolderId;
        route.goto('notes');
        void notes
          .createNote(folder === GENERAL ? null : folder)
          .catch((err) => useToastStore.getState().show(String(err), 'warn'));
        return;
      }
      // Another window over the same notes.
      const newWindow = parseShortcut(bindings.newWindow);
      if (!e.defaultPrevented && newWindow && matchesShortcut(e, newWindow)) {
        e.preventDefault();
        void ipc.newWindow().catch((err) => useToastStore.getState().show(String(err), 'warn'));
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [setAskOpen]);

  return (
    <div className="app">
      <TitleBar />
      <Banners />
      {/* Ask docks beside whatever is open, so a citation opens next to it. */}
      <div className="app-body">
        <div className="app-view">
          {view === 'notes' && <NotesView />}
          {view === 'search' && <SearchView />}
          {view === 'chat' && <FolderChatView />}
          {view === 'settings' && <SettingsView />}
          {view === 'wizard' && <WizardView />}
        </div>
        {askOpen && view !== 'wizard' && <AskBox onClose={() => setAskOpen(false)} />}
      </div>
      <ApprovalCard />
      <Toast />
      <ContextMenu />
    </div>
  );
}
