import { useState } from 'react';
import { ipc } from '@/lib/ipc';
import LockIcon from '@/components/shared/LockIcon';
import { useConfigStore } from '@/stores/configStore';
import { useVaultStore } from '@/stores/vaultStore';

type Action = 'encrypt' | 'change' | 'decrypt' | null;

const MIN_LENGTH = 8;

/** Settings → Vault. The vault is a folder whose notes no model ever reads;
    here it can also be encrypted with a password. */
export default function VaultPanel() {
  const status = useVaultStore((s) => s.status);
  const refresh = useVaultStore((s) => s.refresh);
  const lock = useVaultStore((s) => s.lock);
  const unlock = useVaultStore((s) => s.unlock);
  const autolock = useConfigStore((s) => s.config?.vault_autolock_minutes ?? 15);

  const [action, setAction] = useState<Action>(null);
  const [current, setCurrent] = useState('');
  const [password, setPassword] = useState('');
  const [again, setAgain] = useState('');
  const [acknowledged, setAcknowledged] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const [autolockText, setAutolockText] = useState<string | null>(null);

  if (!status) return null;

  const reset = () => {
    setAction(null);
    setCurrent('');
    setPassword('');
    setAgain('');
    setAcknowledged(false);
  };

  const run = async (fn: () => Promise<unknown>, done: string) => {
    setBusy(true);
    setMessage(null);
    try {
      await fn();
      await refresh();
      setMessage({ ok: true, text: done });
      reset();
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    } finally {
      setBusy(false);
    }
  };

  const newPasswordProblem =
    password.length < MIN_LENGTH
      ? `At least ${MIN_LENGTH} characters.`
      : password !== again
        ? 'The two passwords differ.'
        : null;

  const saveAutolock = async () => {
    if (autolockText === null) return;
    const minutes = Math.min(1440, Math.max(0, Math.round(Number(autolockText)) || 0));
    setAutolockText(null);
    if (minutes === autolock) return;
    try {
      await ipc.patchConfig({ vault_autolock_minutes: minutes });
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    }
  };

  const locked = status.encrypted && !status.unlocked;

  return (
    <>
      <h2>Vault</h2>
      <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', marginTop: 0 }}>
        The Vault is a folder for notes that must stay private. No model ever reads them: they are
        left out of search and retrieval, never filed or tagged, cannot be commented on, and the MCP
        server cannot see them. Only notes can live there — no sources or subfolders. You can also
        encrypt it with a password.
      </p>

      <div className="card">
        <div className="card-row">
          <LockIcon closed={status.encrypted} size={22} />
          <div className="grow">
            <div className="card-title">
              {status.encrypted
                ? locked
                  ? 'Encrypted · locked'
                  : 'Encrypted · unlocked'
                : 'Not encrypted'}
            </div>
            <div className="card-sub">
              {status.note_count} {status.note_count === 1 ? 'note' : 'notes'}
              {status.encrypted
                ? ' · stored sealed with AES-256-GCM, key from your password (Argon2id)'
                : ' · stored as ordinary text, still hidden from every model'}
            </div>
          </div>
          {status.encrypted && !locked && (
            <button className="ghost-btn" onClick={() => void lock()}>
              Lock now
            </button>
          )}
        </div>
      </div>

      {locked && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void run(() => unlock(current), 'Unlocked.');
          }}
        >
          <div className="field">
            <label htmlFor="vault-unlock-pw">Password</label>
            <input
              id="vault-unlock-pw"
              type="password"
              autoComplete="off"
              value={current}
              onChange={(e) => setCurrent(e.target.value)}
            />
          </div>
          <div className="form-actions">
            <button className="primary-btn" type="submit" disabled={busy || !current}>
              Unlock
            </button>
          </div>
        </form>
      )}

      {action === null && (
        <div className="form-actions">
          {!status.encrypted && (
            <button className="primary-btn" onClick={() => setAction('encrypt')}>
              Encrypt the vault…
            </button>
          )}
          {status.encrypted && (
            <>
              <button className="ghost-btn" onClick={() => setAction('change')}>
                Change password…
              </button>
              <button className="ghost-btn" onClick={() => setAction('decrypt')}>
                Turn off encryption…
              </button>
            </>
          )}
        </div>
      )}

      {action === 'encrypt' && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (!newPasswordProblem && acknowledged)
              void run(() => ipc.vaultEnableEncryption(password), 'The vault is encrypted.');
          }}
        >
          <h3>Encrypt the vault</h3>
          <div className="field">
            <label htmlFor="vault-new-pw">New password</label>
            <input
              id="vault-new-pw"
              type="password"
              autoComplete="new-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
          </div>
          <div className="field">
            <label htmlFor="vault-new-pw2">Repeat it</label>
            <input
              id="vault-new-pw2"
              type="password"
              autoComplete="new-password"
              value={again}
              onChange={(e) => setAgain(e.target.value)}
            />
            {password && newPasswordProblem && <span className="hint">{newPasswordProblem}</span>}
          </div>
          <label className="field-row" style={{ gap: '0.5rem', marginBottom: '0.6rem' }}>
            <input
              type="checkbox"
              checked={acknowledged}
              onChange={(e) => setAcknowledged(e.target.checked)}
            />
            I understand that a forgotten password cannot be recovered, and the notes would be lost.
          </label>
          <p className="hint">
            Existing vault notes are sealed now, and their version history is removed (it holds the
            old text). Encrypted notes keep no history.
          </p>
          <div className="form-actions">
            <button
              className="primary-btn"
              type="submit"
              disabled={busy || !!newPasswordProblem || !acknowledged}
            >
              {busy ? 'Encrypting…' : 'Encrypt'}
            </button>
            <button className="ghost-btn" type="button" onClick={reset}>
              Cancel
            </button>
          </div>
        </form>
      )}

      {action === 'change' && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (!newPasswordProblem)
              void run(() => ipc.vaultChangePassword(current, password), 'Password changed.');
          }}
        >
          <h3>Change password</h3>
          <div className="field">
            <label htmlFor="vault-old-pw">Current password</label>
            <input
              id="vault-old-pw"
              type="password"
              autoComplete="off"
              value={current}
              onChange={(e) => setCurrent(e.target.value)}
            />
          </div>
          <div className="field">
            <label htmlFor="vault-new-pw">New password</label>
            <input
              id="vault-new-pw"
              type="password"
              autoComplete="new-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
          </div>
          <div className="field">
            <label htmlFor="vault-new-pw2">Repeat it</label>
            <input
              id="vault-new-pw2"
              type="password"
              autoComplete="new-password"
              value={again}
              onChange={(e) => setAgain(e.target.value)}
            />
            {password && newPasswordProblem && <span className="hint">{newPasswordProblem}</span>}
          </div>
          <div className="form-actions">
            <button
              className="primary-btn"
              type="submit"
              disabled={busy || !current || !!newPasswordProblem}
            >
              {busy ? 'Changing…' : 'Change password'}
            </button>
            <button className="ghost-btn" type="button" onClick={reset}>
              Cancel
            </button>
          </div>
        </form>
      )}

      {action === 'decrypt' && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void run(
              () => ipc.vaultDisableEncryption(current),
              'Encryption is off. The notes are stored as ordinary text.'
            );
          }}
        >
          <h3>Turn off encryption</h3>
          <p className="hint">
            The notes are decrypted and stored as ordinary text. They stay in the vault and stay
            hidden from every model.
          </p>
          <div className="field">
            <label htmlFor="vault-off-pw">Password</label>
            <input
              id="vault-off-pw"
              type="password"
              autoComplete="off"
              value={current}
              onChange={(e) => setCurrent(e.target.value)}
            />
          </div>
          <div className="form-actions">
            <button className="danger-btn" type="submit" disabled={busy || !current}>
              {busy ? 'Decrypting…' : 'Turn off encryption'}
            </button>
            <button className="ghost-btn" type="button" onClick={reset}>
              Cancel
            </button>
          </div>
        </form>
      )}

      {message && (
        <p className={message.ok ? 'form-ok' : 'form-error'} role="status">
          {message.text}
        </p>
      )}

      {status.encrypted && (
        <div className="field">
          <label htmlFor="vault-autolock">Lock automatically after</label>
          <div className="field-row" style={{ gap: '0.5rem' }}>
            <input
              id="vault-autolock"
              type="number"
              min={0}
              max={1440}
              style={{ width: '5rem' }}
              value={autolockText ?? String(autolock)}
              onChange={(e) => setAutolockText(e.target.value)}
              onBlur={() => void saveAutolock()}
            />
            minutes without use (0 = only when I lock it)
          </div>
        </div>
      )}
    </>
  );
}
