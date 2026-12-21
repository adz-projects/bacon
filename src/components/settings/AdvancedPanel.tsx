import { useEffect, useState } from 'react';
import { ipc, onApprovalRulesChanged } from '@/lib/ipc';
import type { ApprovalRule, EngineInfo } from '@/lib/types';
import { useStackStore } from '@/stores/stackStore';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import { useConfigDraft } from './useConfigDraft';

export default function AdvancedPanel() {
  const { draft, set, save, saving, error } = useConfigDraft();
  const status = useStackStore((s) => s.status);
  const [engine, setEngine] = useState<EngineInfo | null>(null);
  const [restartMsg, setRestartMsg] = useState<string | null>(null);
  const [resetting, setResetting] = useState<'database' | 'everything' | null>(null);
  const [resetError, setResetError] = useState<string | null>(null);
  const [approvalRules, setApprovalRules] = useState<ApprovalRule[]>([]);

  useEffect(() => {
    const loadRules = () => {
      void ipc
        .listApprovalRules()
        .then(setApprovalRules)
        .catch(() => setApprovalRules([]));
    };
    loadRules();
    const un = onApprovalRulesChanged(loadRules);
    return () => {
      void un.then((fn) => fn());
    };
  }, []);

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

      <h3>File access in chats</h3>
      <label className="field-row" style={{ fontSize: '0.9rem' }}>
        <input
          type="checkbox"
          checked={draft.grant_mentioned_paths}
          onChange={(e) => set('grant_mentioned_paths', e.target.checked)}
        />
        Let the model read files and folders you name in a chat
      </label>
      <p className="hint">
        When a message in a comment, the writing partner, Ask or a folder chat includes a path (for
        example D:\Projects\report.pdf), the model may read that file — or anything in that folder —
        for the rest of that conversation. Read-only; Bacon&apos;s own database and settings stay
        off limits. Turning this off withdraws every such access.
      </p>
      {approvalRules.length > 0 && (
        <div className="card" style={{ marginTop: '0.6rem' }}>
          <div className="card-title" style={{ marginBottom: '0.4rem' }}>
            Always allowed folders (read-only)
          </div>
          {approvalRules.map((rule) => (
            <div
              key={rule.id}
              className="card-row"
              style={{ padding: '0.35rem 0', borderTop: '1px solid var(--border)' }}
            >
              <div className="grow">
                <div style={{ fontSize: '0.88rem', fontWeight: 500 }}>{rule.label}</div>
                <div className="card-sub" style={{ fontFamily: 'var(--font-mono, monospace)' }}>
                  {rule.root_path}
                </div>
              </div>
              <button
                type="button"
                className="ghost-btn"
                onClick={() => {
                  void ipc
                    .deleteApprovalRule(rule.id)
                    .then(() =>
                      setApprovalRules((prev) => prev.filter((item) => item.id !== rule.id))
                    )
                    .catch(() => {});
                }}
              >
                Remove
              </button>
            </div>
          ))}
        </div>
      )}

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

      <h3>Danger zone</h3>
      <div className="card danger-zone">
        <div className="danger-row">
          <div>
            <strong>Reset the database</strong>
            <p className="hint">
              Deletes every note, folder, tag, source, comment, version and the vault. Settings,
              providers and keys are kept. Bacon restarts.
            </p>
          </div>
          <button className="danger-btn" onClick={() => setResetting('database')}>
            Reset database…
          </button>
        </div>
        <div className="danger-row">
          <div>
            <strong>Reset everything</strong>
            <p className="hint">
              The database reset, plus all settings and the keys Bacon stored for providers. Bacon
              restarts as if newly installed. Downloaded models are kept.
            </p>
          </div>
          <button className="danger-btn" onClick={() => setResetting('everything')}>
            Reset everything…
          </button>
        </div>
        {resetError && <p className="form-error">{resetError}</p>}
      </div>
      {resetting && (
        <ConfirmDialog
          title={resetting === 'database' ? 'Reset the database?' : 'Reset everything?'}
          message={
            resetting === 'database'
              ? 'Every note, folder, tag, source, comment and version is deleted, and the vault with it. This cannot be undone. Export anything you want to keep first.'
              : 'All notes and sources, every setting, and the provider keys Bacon stored are deleted. This cannot be undone. Export anything you want to keep first.'
          }
          confirmLabel={resetting === 'database' ? 'Delete all notes' : 'Delete everything'}
          danger
          onConfirm={() => {
            const kind = resetting;
            void ipc.resetApp(kind).catch((e) => setResetError(String(e)));
          }}
          onClose={() => setResetting(null)}
        />
      )}
    </>
  );
}
