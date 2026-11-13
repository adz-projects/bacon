import { useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import type { EngineInfo } from '@/lib/types';
import { useStackStore } from '@/stores/stackStore';
import { useConfigDraft } from './useConfigDraft';

export default function AdvancedPanel() {
  const { draft, set, save, saving, error } = useConfigDraft();
  const status = useStackStore((s) => s.status);
  const [engine, setEngine] = useState<EngineInfo | null>(null);
  const [restartMsg, setRestartMsg] = useState<string | null>(null);

  useEffect(() => {
    void ipc
      .getEngineInfo()
      .then(setEngine)
      .catch(() => setEngine(null));
  }, [status]);

  if (!draft) return null;

  const restart = async (force: boolean) => {
    setRestartMsg(null);
    try {
      const answer = (await ipc.restartBackend(force)) as {
        accepted?: boolean;
        blocked_by?: { app_id: string; display_name: string; reason: string }[];
      };
      if (answer.accepted) {
        setRestartMsg('The engine is restarting.');
      } else {
        const blockers = (answer.blocked_by ?? [])
          .map((b) => `${b.display_name} (${b.reason})`)
          .join(', ');
        setRestartMsg(`The engine refused to restart: ${blockers || 'another app is busy'}.`);
      }
      setEngine(await ipc.getEngineInfo());
    } catch (e) {
      setRestartMsg(String(e));
    }
  };

  return (
    <>
      <h2>Advanced</h2>

      <h3>Engine</h3>
      <div className="card">
        <div className="card-sub">
          Status: {engine?.status ?? status}
          {engine?.port ? ` · port ${engine.port}` : ''}
          {engine?.daemon_version ? ` · engine ${engine.daemon_version}` : ''}
          {engine
            ? engine.spawned_by_us
              ? ' · started by Bacon'
              : ' · shared, started elsewhere'
            : ''}
        </div>
        {engine?.restart_needed && (
          <p className="form-ok">Launch settings changed — restart the engine to apply them.</p>
        )}
        {restartMsg && <p className="form-ok">{restartMsg}</p>}
        <div className="form-actions">
          <button className="ghost-btn" onClick={() => void restart(false)}>
            Restart engine
          </button>
          <button className="ghost-btn" onClick={() => void restart(true)}>
            Restart anyway (waits for running turns)
          </button>
        </div>
        <p className="hint">
          The engine is shared with other apps. Bacon never kills it; a restart is refused while
          another app is attached or mid-turn.
        </p>
      </div>

      <div className="field">
        <label htmlFor="engine-command">Engine command (blank = bundled)</label>
        <input
          id="engine-command"
          value={draft.bigtiny_command ?? ''}
          onChange={(e) => set('bigtiny_command', e.target.value === '' ? null : e.target.value)}
        />
      </div>
      <div className="field">
        <label htmlFor="engine-args">Engine arguments (space-separated, blank = default)</label>
        <input
          id="engine-args"
          value={(draft.bigtiny_args ?? []).join(' ')}
          onChange={(e) =>
            set(
              'bigtiny_args',
              e.target.value.trim() === '' ? null : e.target.value.trim().split(/\s+/)
            )
          }
        />
      </div>

      <h3>Ask everything</h3>
      <div className="field">
        <label htmlFor="ask-shortcut">Shortcut</label>
        <input
          id="ask-shortcut"
          value={draft.ask_shortcut}
          onChange={(e) => set('ask_shortcut', e.target.value)}
        />
        <span className="hint">
          Opens the question box over the whole library (arrives in phase 6).
        </span>
      </div>

      <h3>Auto-filing</h3>
      <div className="field-row">
        <div className="field" style={{ width: '200px' }}>
          <label htmlFor="filing-threshold">Confidence threshold</label>
          <input
            id="filing-threshold"
            type="number"
            step="0.05"
            min="0"
            max="1"
            value={draft.filing.confidence_threshold}
            onChange={(e) =>
              set('filing', { ...draft.filing, confidence_threshold: Number(e.target.value) })
            }
          />
        </div>
        <div className="field" style={{ width: '200px' }}>
          <label htmlFor="filing-tags">Max new tags per note</label>
          <input
            id="filing-tags"
            type="number"
            min="0"
            value={draft.filing.max_new_tags}
            onChange={(e) =>
              set('filing', { ...draft.filing, max_new_tags: Number(e.target.value) })
            }
          />
        </div>
      </div>

      {error && <p className="form-error">{error}</p>}
      <button className="primary-btn" onClick={() => void save()} disabled={saving}>
        {saving ? 'Saving…' : 'Save'}
      </button>
    </>
  );
}
