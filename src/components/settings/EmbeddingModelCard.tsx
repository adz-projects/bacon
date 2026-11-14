import { useCallback, useEffect, useState } from 'react';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import { ipc, onModelsProgress, onModelsReady } from '@/lib/ipc';
import type { EmbeddingStatus } from '@/lib/types';
import { useStackStore } from '@/stores/stackStore';

function mb(bytes: number): string {
  return (bytes / 1_000_000).toFixed(0);
}

/** The local embedding model (semantic search). Bacon uses EmbeddingGemma 2
    only: Bacon's own copy, else one Kitty already downloaded (read-only). The
    card always says which file is in use and offers download, re-download and
    remove (of Bacon's own copy). */
export default function EmbeddingModelCard() {
  const [status, setStatus] = useState<EmbeddingStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<'remove' | 'redownload' | null>(null);
  const stack = useStackStore((s) => s.status);

  const refresh = useCallback(async () => {
    try {
      setStatus(await ipc.embeddingStatus());
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
    const un1 = onModelsProgress(() => void refresh());
    const un2 = onModelsReady(() => void refresh());
    const timer = setInterval(() => void refresh(), 5000);
    return () => {
      clearInterval(timer);
      void un1.then((f) => f());
      void un2.then((f) => f());
    };
  }, [refresh, stack]);

  const download = async () => {
    setError(null);
    try {
      await ipc.downloadEmbeddingModel();
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  };

  const cancel = async () => {
    if (!status?.download_id) return;
    setError(null);
    try {
      await ipc.cancelDownload(status.download_id);
    } catch (e) {
      setError(String(e));
    }
    await refresh();
  };

  const remove = async (thenDownload: boolean) => {
    setError(null);
    try {
      await ipc.removeEmbeddingModel();
      if (thenDownload) await ipc.downloadEmbeddingModel();
    } catch (e) {
      setError(String(e));
    }
    await refresh();
  };

  const restart = async () => {
    setError(null);
    try {
      await ipc.restartBackend(false);
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  };

  if (!status) return error ? <p className="form-error">{error}</p> : null;

  return (
    <>
      <h3>Embedding model</h3>
      <div className="card">
        <div className="card-row">
          <div className="grow">
            <div className="card-title">
              EmbeddingGemma 2 · 270M{' '}
              {status.engine_has_model ? (
                <span className="badge badge-ok">loaded</span>
              ) : status.model_on_disk ? (
                <span className="badge badge-warn">on disk, not loaded</span>
              ) : (
                <span className="badge">not installed</span>
              )}
            </div>
            <div className="card-sub">
              {status.path ? (
                <>
                  In use: {status.path}
                  {status.using_kitty_copy && ' (Kitty’s copy, read-only)'}
                </>
              ) : (
                'Not on this computer yet. Apache 2.0 · ~160 MB · no sign-in needed. Without it, search is keyword-only.'
              )}
            </div>
          </div>
        </div>
        {status.downloading && (
          <div style={{ marginTop: '0.6rem' }}>
            <div className="card-sub">
              Downloading… {mb(status.received)} MB
              {status.total ? ` of ${mb(status.total)} MB` : ''}
            </div>
            <div
              style={{
                height: 6,
                background: 'var(--surface-2)',
                borderRadius: 3,
                marginTop: '0.3rem',
                overflow: 'hidden',
              }}
              role="progressbar"
              aria-valuenow={
                status.total ? Math.round((status.received / status.total) * 100) : undefined
              }
              aria-valuemin={0}
              aria-valuemax={100}
            >
              <div
                style={{
                  height: '100%',
                  width: status.total ? `${(status.received / status.total) * 100}%` : '5%',
                  background: 'var(--accent)',
                }}
              />
            </div>
          </div>
        )}
        {status.restart_needed && (
          <p className="form-ok" style={{ marginTop: '0.6rem' }}>
            The model is installed. Restart the engine to load it (Bacon started this engine, so the
            restart is safe to ask for).
          </p>
        )}
        <div className="form-actions">
          {!status.downloading && !status.model_on_disk && (
            <button className="primary-btn" onClick={() => void download()}>
              {status.partial ? 'Resume download' : 'Download model'}
            </button>
          )}
          {!status.downloading && status.using_kitty_copy && (
            <button className="ghost-btn" onClick={() => void download()}>
              Download Bacon&apos;s own copy
            </button>
          )}
          {!status.downloading && status.model_on_disk && !status.using_kitty_copy && (
            <>
              <button className="ghost-btn" onClick={() => setConfirm('redownload')}>
                Re-download
              </button>
              <button className="ghost-btn" onClick={() => setConfirm('remove')}>
                Remove
              </button>
            </>
          )}
          {status.downloading && (
            <button className="ghost-btn" onClick={() => void cancel()}>
              Cancel
            </button>
          )}
          {status.restart_needed && (
            <button className="ghost-btn" onClick={() => void restart()}>
              Restart engine
            </button>
          )}
        </div>
      </div>

      {confirm && (
        <ConfirmDialog
          title={confirm === 'remove' ? 'Remove the embedding model?' : 'Download it again?'}
          message={
            confirm === 'remove'
              ? 'Bacon’s copy of EmbeddingGemma 2 is deleted. Search falls back to keywords only until it is downloaded again (Kitty’s copy is used instead if it has one).'
              : 'Bacon’s copy of EmbeddingGemma 2 is deleted and downloaded fresh (~160 MB).'
          }
          confirmLabel={confirm === 'remove' ? 'Remove' : 'Re-download'}
          danger={confirm === 'remove'}
          onConfirm={() => void remove(confirm === 'redownload')}
          onClose={() => setConfirm(null)}
        />
      )}
      {error && <p className="form-error">{error}</p>}
    </>
  );
}
