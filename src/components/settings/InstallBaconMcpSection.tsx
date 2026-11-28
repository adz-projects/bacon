import { useEffect, useState } from 'react';
import { DESKTOP_CHAT_APPS, buildAppGuide, type DesktopChatAppId } from '@/lib/baconMcpApps';
import { ipc } from '@/lib/ipc';
import type { AppMcpState, BaconMcpStatus } from '@/lib/types';
import { useToastStore } from '@/stores/toastStore';

const KITTY_RELEASES_URL = 'https://github.com/adz-projects/Kitty/releases';

function appBadge(state: AppMcpState) {
  switch (state) {
    case 'installed':
      return <span className="badge badge-ok">installed</span>;
    case 'outdated':
      return <span className="badge badge-warn">update available</span>;
    case 'invalid_config':
      return <span className="badge badge-danger">invalid config</span>;
    case 'not_installed':
      return <span className="badge">not installed</span>;
  }
}

export default function InstallBaconMcpSection() {
  const [status, setStatus] = useState<BaconMcpStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selectedApp, setSelectedApp] = useState<DesktopChatAppId>('claude-code');
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const showToast = useToastStore((s) => s.show);

  useEffect(() => {
    let active = true;
    void ipc
      .baconMcpStatus()
      .then((s) => {
        if (active) setStatus(s);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  if (!status || !status.supported) return null;

  const guide = buildAppGuide(selectedApp, status.binary_path, status.claude_config_path);

  const handleInstallKitty = async () => {
    setError(null);
    setBusy(true);
    try {
      const next = await ipc.installBaconMcpKitty();
      setStatus(next);
      showToast(
        "Saved Bacon MCP in Kitty's settings. Restart Kitty (and toggle Bacon Notebook off and on in Kitty → Settings → MCP servers if it hasn't connected yet)."
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleUninstallKitty = async () => {
    setError(null);
    setBusy(true);
    try {
      const next = await ipc.uninstallBaconMcpKitty();
      setStatus(next);
      showToast("Removed Bacon MCP from Kitty's settings. Restart Kitty to apply.");
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleInstallClaude = async () => {
    setError(null);
    setBusy(true);
    try {
      const next = await ipc.installBaconMcpClaude();
      setStatus(next);
      showToast(
        'Installed Bacon MCP for Claude Desktop. Quit and reopen Claude Desktop to use it.'
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleUninstallClaude = async () => {
    setError(null);
    setBusy(true);
    try {
      const next = await ipc.uninstallBaconMcpClaude();
      setStatus(next);
      showToast('Removed Bacon MCP from Claude Desktop. Quit and reopen Claude Desktop to apply.');
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const copyText = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      setTimeout(() => {
        setCopiedKey((cur) => (cur === key ? null : cur));
      }, 1500);
    } catch {
      setError('Could not copy to the clipboard.');
    }
  };

  const kittyConfigDisplay = status.kitty_config_path ?? '%APPDATA%\\Kitty\\config.json';
  const claudeConfigDisplay =
    status.claude_config_path ?? '%APPDATA%\\Claude\\claude_desktop_config.json';

  return (
    <section aria-labelledby="install-bacon-mcp-heading">
      <h3 id="install-bacon-mcp-heading">Install Bacon MCP</h3>
      <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', marginTop: 0 }}>
        Let other desktop AI apps search and read your Bacon notes and sources, or create and append
        notes. Notes in the Vault are always excluded.
      </p>
      {error && <p className="form-error">{error}</p>}

      <div className="card">
        <div className="card-row">
          <div className="grow">
            <div className="card-title">Kitty</div>
            <div className="card-sub" title={kittyConfigDisplay}>
              {status.kitty_detected
                ? kittyConfigDisplay
                : `${kittyConfigDisplay} (will be created on install)`}
            </div>
          </div>
          {appBadge(status.kitty_state)}
          {status.kitty_state === 'not_installed' && (
            <button
              type="button"
              className="primary-btn"
              disabled={busy || !status.binary_path}
              onClick={() => void handleInstallKitty()}
            >
              Install for Kitty
            </button>
          )}
          {status.kitty_state === 'outdated' && (
            <>
              <button
                type="button"
                className="primary-btn"
                disabled={busy || !status.binary_path}
                onClick={() => void handleInstallKitty()}
              >
                Update Kitty
              </button>
              <button
                type="button"
                className="ghost-btn"
                disabled={busy}
                onClick={() => void handleUninstallKitty()}
              >
                Remove
              </button>
            </>
          )}
          {status.kitty_state === 'installed' && (
            <button
              type="button"
              className="ghost-btn"
              disabled={busy}
              onClick={() => void handleUninstallKitty()}
            >
              Remove
            </button>
          )}
        </div>

        <p className="mcp-card-blurb">
          Bacon&apos;s sibling desktop chat app — shares the same local engine and model setup so
          you don&apos;t have to paste your API keys twice, though you&apos;re welcome to wire Bacon
          into Claude or whatever else you prefer below. Don&apos;t have it?{' '}
          <a
            href={KITTY_RELEASES_URL}
            className="mcp-inline-link"
            onClick={(e) => {
              e.preventDefault();
              void ipc.openLink(KITTY_RELEASES_URL).catch(() => {});
            }}
          >
            Download Kitty
          </a>
          .
        </p>

        {status.kitty_state === 'outdated' && (
          <p className="hint" style={{ margin: '0.5rem 0 0' }}>
            {status.kitty_installed_command ? (
              <>
                Currently points to <code>{status.kitty_installed_command}</code>, which differs
                from this build.
              </>
            ) : (
              <>
                Enabled in Kitty without a saved binary path — click Update Kitty to pin this build.
              </>
            )}
          </p>
        )}
        {status.kitty_state === 'invalid_config' && (
          <p className="form-error" style={{ margin: '0.5rem 0 0' }}>
            Could not parse <code>{kittyConfigDisplay}</code>. Fix the JSON manually before
            installing automatically.
          </p>
        )}
      </div>

      <div className="card">
        <div className="card-row">
          <div className="grow">
            <div className="card-title">Claude Desktop</div>
            <div className="card-sub" title={claudeConfigDisplay}>
              {status.claude_detected
                ? claudeConfigDisplay
                : `${claudeConfigDisplay} (will be created on install)`}
            </div>
          </div>
          {appBadge(status.claude_state)}
          {status.claude_state === 'not_installed' && (
            <button
              type="button"
              className="primary-btn"
              disabled={busy || !status.binary_path}
              onClick={() => void handleInstallClaude()}
            >
              Install for Claude Desktop
            </button>
          )}
          {status.claude_state === 'outdated' && (
            <>
              <button
                type="button"
                className="primary-btn"
                disabled={busy || !status.binary_path}
                onClick={() => void handleInstallClaude()}
              >
                Update Claude Desktop
              </button>
              <button
                type="button"
                className="ghost-btn"
                disabled={busy}
                onClick={() => void handleUninstallClaude()}
              >
                Remove
              </button>
            </>
          )}
          {status.claude_state === 'installed' && (
            <button
              type="button"
              className="ghost-btn"
              disabled={busy}
              onClick={() => void handleUninstallClaude()}
            >
              Remove
            </button>
          )}
        </div>

        {status.claude_state === 'outdated' && status.installed_command && (
          <p className="hint" style={{ margin: '0.5rem 0 0' }}>
            Currently points to <code>{status.installed_command}</code>, which differs from this
            build.
          </p>
        )}
        {status.claude_state === 'invalid_config' && (
          <p className="form-error" style={{ margin: '0.5rem 0 0' }}>
            Could not parse <code>{claudeConfigDisplay}</code>. Fix the JSON manually before
            installing automatically.
          </p>
        )}
        {!status.binary_path && (
          <p className="form-error" style={{ margin: '0.5rem 0 0' }}>
            Could not find <code>bacon-mcp</code>. Build <code>crates/bacon-mcp</code> with{' '}
            <code>cargo build --release</code> first.
          </p>
        )}
      </div>

      <div className="card">
        <div className="card-row">
          <div className="grow">
            <div className="card-title">Manual setup for other desktop chat apps</div>
            <div className="card-sub">
              Choose an app to see where its MCP config lives and copy the entry.
            </div>
          </div>
          <label className="field-row" htmlFor="bacon-mcp-app" style={{ fontSize: '0.85rem' }}>
            <span>Desktop chat app</span>
            <select
              id="bacon-mcp-app"
              value={selectedApp}
              onChange={(e) => setSelectedApp(e.target.value as DesktopChatAppId)}
            >
              {DESKTOP_CHAT_APPS.map((app) => (
                <option key={app.id} value={app.id}>
                  {app.label}
                </option>
              ))}
            </select>
          </label>
        </div>

        {guide.note && <div className="mcp-install-note">{guide.note}</div>}

        <ol className="mcp-install-steps">
          {guide.steps.map((step, i) => (
            <li key={i}>{step}</li>
          ))}
        </ol>

        {guide.snippets.map((snippet, i) => {
          const key = `${guide.id}:${i}`;
          return (
            <div className="mcp-snippet" key={key}>
              <div className="mcp-snippet-head">
                <span>{snippet.label}</span>
                <button
                  type="button"
                  className="ghost-btn"
                  onClick={() => void copyText(key, snippet.code)}
                >
                  {copiedKey === key ? 'Copied' : 'Copy'}
                </button>
              </div>
              <pre className="mcp-code-block">
                <code>{snippet.code}</code>
              </pre>
            </div>
          );
        })}

        <div className="mcp-binary-row">
          {status.binary_path ? (
            <>
              <span className="card-sub grow" title={status.binary_path}>
                Executable: <code>{status.binary_path}</code>
              </span>
              <button
                type="button"
                className="ghost-btn"
                onClick={() => void copyText('binary-path', status.binary_path!)}
              >
                {copiedKey === 'binary-path' ? 'Copied' : 'Copy path'}
              </button>
            </>
          ) : (
            <span className="card-sub">
              <code>bacon-mcp</code> executable not found — build <code>crates/bacon-mcp</code> with{' '}
              <code>cargo build --release</code>.
            </span>
          )}
        </div>
      </div>
    </section>
  );
}
