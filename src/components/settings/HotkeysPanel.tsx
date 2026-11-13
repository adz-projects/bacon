import { useEffect, useMemo, useState } from 'react';
import { ipc } from '@/lib/ipc';
import {
  BUILT_IN_SHORTCUTS,
  HOTKEY_ACTIONS,
  findConflict,
  resolveBindings,
  type HotkeyAction,
  type HotkeyId,
} from '@/lib/hotkeys';
import { shortcutFromEvent } from '@/lib/shortcut';
import { useConfigStore } from '@/stores/configStore';

const GROUPS: HotkeyAction['group'][] = ['General', 'Formatting', 'Notes'];

/** Every keyboard shortcut, and the means to change each. Click a shortcut,
    press the keys you want, and it is saved. A key combination already in use
    is refused with the name of what has it. */
export default function HotkeysPanel() {
  const hotkeys = useConfigStore((s) => s.config?.hotkeys);
  const askShortcut = useConfigStore((s) => s.config?.ask_shortcut);
  const bindings = useMemo(
    () => resolveBindings({ hotkeys, ask_shortcut: askShortcut }),
    [hotkeys, askShortcut]
  );
  const [recording, setRecording] = useState<HotkeyId | null>(null);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  /** Store a binding. For a default it clears the override. */
  const store = async (id: HotkeyId, spec: string) => {
    const action = HOTKEY_ACTIONS.find((a) => a.id === id)!;
    const isDefault = spec === action.default;
    try {
      // Ask has its own field; the rest are overrides keyed by id, where an
      // empty value means "back to the default".
      await ipc.patchConfig(
        id === 'ask' ? { ask_shortcut: spec } : { hotkeys: { [id]: isDefault ? '' : spec } }
      );
      setMessage({ ok: true, text: `${action.label}: ${spec}` });
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    }
  };

  // While recording, the next key press is the new binding. Capture phase, so
  // nothing else (the editor, the Ask shortcut) acts on it first.
  useEffect(() => {
    if (!recording) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') {
        setRecording(null);
        return;
      }
      const spec = shortcutFromEvent(e);
      if (!spec) return; // a bare modifier, or plain typing: keep waiting
      const clash = findConflict(bindings, recording, spec);
      if (clash) {
        setMessage({ ok: false, text: `${spec} is already used by “${clash}”.` });
        return;
      }
      setRecording(null);
      void store(recording, spec);
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [recording, bindings]);

  const resetAll = async () => {
    try {
      await ipc.patchConfig({
        ask_shortcut: HOTKEY_ACTIONS.find((a) => a.id === 'ask')!.default,
        hotkeys: Object.fromEntries(
          HOTKEY_ACTIONS.filter((a) => a.id !== 'ask').map((a) => [a.id, ''])
        ),
      });
      setMessage({ ok: true, text: 'All shortcuts are back to their defaults.' });
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    }
  };

  return (
    <>
      <h2>Hotkeys</h2>
      <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', marginTop: 0 }}>
        Click a shortcut, then press the keys you want (it needs Ctrl or Alt). Esc cancels.
      </p>

      {GROUPS.map((group) => (
        <section key={group} aria-label={group}>
          <h3>{group}</h3>
          {HOTKEY_ACTIONS.filter((a) => a.group === group).map((a) => {
            const current = bindings[a.id];
            const changed = current !== a.default;
            const active = recording === a.id;
            return (
              <div className="card" key={a.id}>
                <div className="card-row">
                  <div className="grow card-title">{a.label}</div>
                  <button
                    className={active ? 'primary-btn' : 'ghost-btn'}
                    onClick={() => {
                      setMessage(null);
                      setRecording(active ? null : a.id);
                    }}
                    aria-label={`Change the shortcut for ${a.label} (now ${current})`}
                    style={{ minWidth: '9rem' }}
                  >
                    {active ? 'Press the keys…' : <kbd>{current}</kbd>}
                  </button>
                  {changed && (
                    <button
                      className="ghost-btn"
                      onClick={() => void store(a.id, a.default)}
                      title={`Back to ${a.default}`}
                    >
                      Reset
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </section>
      ))}

      {message && (
        <p className={message.ok ? 'form-ok' : 'form-error'} role="status">
          {message.text}
        </p>
      )}
      <div className="form-actions">
        <button className="ghost-btn" onClick={() => void resetAll()}>
          Reset all to defaults
        </button>
      </div>

      <h3>Built in</h3>
      <p style={{ fontSize: '0.8rem', color: 'var(--text-muted)', marginTop: 0 }}>
        These belong to the editor or the system and cannot be changed.
      </p>
      {BUILT_IN_SHORTCUTS.map((b) => (
        <div className="card" key={b.label}>
          <div className="card-row">
            <div className="grow card-sub">{b.label}</div>
            <kbd>{b.keys}</kbd>
          </div>
        </div>
      ))}
    </>
  );
}
