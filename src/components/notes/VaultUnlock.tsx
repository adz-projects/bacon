import { useState } from 'react';
import LockIcon from '@/components/shared/LockIcon';
import { useVaultStore } from '@/stores/vaultStore';

/** Shown in place of the vault's list while it is encrypted and locked. */
export default function VaultUnlock() {
  const unlock = useVaultStore((s) => s.unlock);
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      await unlock(password);
      setPassword('');
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="vault-unlock">
      <LockIcon closed size={36} />
      <h2>The vault is locked</h2>
      <p>Enter the vault password to read these notes.</p>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <div className="field">
          <label htmlFor="vault-password" className="sr-only">
            Vault password
          </label>
          <input
            id="vault-password"
            type="password"
            autoFocus
            autoComplete="off"
            placeholder="Password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
          />
          {error && (
            <span className="form-error" role="alert">
              {error}
            </span>
          )}
        </div>
        <button type="submit" className="primary-btn" disabled={busy || !password}>
          {busy ? 'Unlocking…' : 'Unlock'}
        </button>
      </form>
    </div>
  );
}
