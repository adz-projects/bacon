import { useCallback, useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import type { McpServer } from '@/lib/types';
import Dialog from '@/components/shared/Dialog';
import InstallBaconMcpSection from './InstallBaconMcpSection';

/** The rows Bacon registers itself (`bigtiny/mcp.rs`). */
const BUILTIN_NAMES = new Set(['kitty-tools', 'kitty-web', 'bacon-library', 'plan']);

function statusBadge(server: McpServer) {
  if (!server.enabled) return <span className="badge">off</span>;
  if (server.status === 'connected') return <span className="badge badge-ok">connected</span>;
  return <span className="badge badge-warn">{server.status || 'disconnected'}</span>;
}

export default function McpServersPanel() {
  const [servers, setServers] = useState<McpServer[]>([]);
  const [toolsEnabled, setToolsEnabled] = useState(true);
  const [webEnabled, setWebEnabled] = useState(true);
  const [libraryEnabled, setLibraryEnabled] = useState(true);
  const [partnerIds, setPartnerIds] = useState<string[]>([]);
  const [braveSet, setBraveSet] = useState(false);
  const [braveKey, setBraveKey] = useState('');
  const [braveSaving, setBraveSaving] = useState(false);
  const [adding, setAdding] = useState(false);
  const [name, setName] = useState('');
  const [url, setUrl] = useState('');
  const [token, setToken] = useState('');
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const [list, enabled, web, library, partner] = await Promise.all([
        ipc.listMcpServers(),
        ipc.getKittyToolsEnabled(),
        ipc.getWebToolsEnabled(),
        ipc.getLibraryToolsEnabled(),
        ipc.getPartnerMcpServers(),
      ]);
      setServers(list);
      setToolsEnabled(enabled);
      setWebEnabled(web);
      setLibraryEnabled(library);
      setPartnerIds(partner);
      setBraveSet(await ipc.getBraveKeySet().catch(() => false));
    } catch {
      setServers([]);
    }
  }, []);

  useEffect(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), 10_000);
    return () => clearInterval(timer);
  }, [refresh]);

  const builtin = servers.find((s) => s.name === 'kitty-tools');
  const web = servers.find((s) => s.name === 'kitty-web');
  const library = servers.find((s) => s.name === 'bacon-library');
  const remote = servers.filter((s) => !BUILTIN_NAMES.has(s.name));

  const toggleTools = async (enabled: boolean) => {
    setError(null);
    try {
      await ipc.setKittyToolsEnabled(enabled);
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  };

  const toggleWeb = async (enabled: boolean) => {
    setError(null);
    try {
      await ipc.setWebToolsEnabled(enabled);
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  };

  const toggleLibrary = async (enabled: boolean) => {
    setError(null);
    try {
      await ipc.setLibraryToolsEnabled(enabled);
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  };

  const togglePartner = async (id: string, on: boolean) => {
    setError(null);
    try {
      await ipc.setMcpServerPartner(id, on);
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  };

  const saveBraveKey = async (key: string) => {
    setError(null);
    setBraveSaving(true);
    try {
      await ipc.setBraveKey(key);
      setBraveKey('');
      await refresh();
    } catch (e) {
      setError(String(e));
    } finally {
      setBraveSaving(false);
    }
  };

  const addRemote = async () => {
    setError(null);
    try {
      const headers: Record<string, string> = {};
      if (token.trim()) headers.Authorization = `Bearer ${token.trim()}`;
      await ipc.addMcpServer({
        name: name.trim(),
        transport: 'streamable_http',
        url: url.trim(),
        headers,
        enabled: true,
      });
      setAdding(false);
      setName('');
      setUrl('');
      setToken('');
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <>
      <h2>MCP servers</h2>
      <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', marginTop: 0 }}>
        Bacon offers its chats read-only file tools, limited to the files you imported. Web search
        and the servers you add below are used only in comments and the writing partner — never in
        Ask, folder chat, auto-filing or image reading. Anything else is denied automatically and
        shown as a notice.
      </p>
      {error && <p className="form-error">{error}</p>}
      <div className="card">
        <div className="card-row">
          <div className="grow">
            <div className="card-title">kitty-tools (read-only)</div>
            <div className="card-sub wrap">
              Read the PDFs, Word, Excel and text files you imported, and files you name in a chat.
              A folder chat reads only its own folder&apos;s. Writes and shell are denied.
            </div>
          </div>
          {builtin && statusBadge(builtin)}
          <label className="field-row" style={{ fontSize: '0.85rem' }}>
            <input
              type="checkbox"
              checked={toolsEnabled}
              onChange={(e) => void toggleTools(e.target.checked)}
            />
            Enabled
          </label>
          {builtin && builtin.enabled && builtin.status !== 'connected' && (
            <button
              className="ghost-btn"
              onClick={() => void ipc.connectMcpServer(builtin.id).then(refresh)}
            >
              Reconnect
            </button>
          )}
        </div>
      </div>
      {library && (
        <div className="card">
          <div className="card-row">
            <div className="grow">
              <div className="card-title">bacon-library (search your library)</div>
              <div className="card-sub wrap">
                Lets Ask everything, folder chat, comments and the writing partner search and read
                your notes and sources while they answer, on top of the passages Bacon finds for
                them. A folder chat searches only its own folder. Never the vault. What the model
                reads goes to that chat&apos;s provider.
              </div>
            </div>
            {statusBadge(library)}
            <label className="field-row" style={{ fontSize: '0.85rem' }}>
              <input
                type="checkbox"
                checked={libraryEnabled}
                onChange={(e) => void toggleLibrary(e.target.checked)}
              />
              Enabled
            </label>
            {library.enabled && library.status !== 'connected' && (
              <button
                className="ghost-btn"
                onClick={() => void ipc.connectMcpServer(library.id).then(refresh)}
              >
                Reconnect
              </button>
            )}
          </div>
        </div>
      )}
      <div className="card">
        <div className="card-row">
          <div className="grow">
            <div className="card-title">kitty-web (web search)</div>
            <div className="card-sub wrap">
              Search the web and read pages, for comments, the writing partner and its deep research
              only — never for Ask, folder chat or filing. Searches go to Firecrawl and Wikipedia,
              or to Brave when you add a key below. If those give nothing, other search engines such
              as DuckDuckGo and Bing are asked.
            </div>
          </div>
          {web && statusBadge(web)}
          <label className="field-row" style={{ fontSize: '0.85rem' }}>
            <input
              type="checkbox"
              checked={webEnabled}
              onChange={(e) => void toggleWeb(e.target.checked)}
            />
            Enabled
          </label>
          {web && web.enabled && web.status !== 'connected' && (
            <button
              className="ghost-btn"
              onClick={() => void ipc.connectMcpServer(web.id).then(refresh)}
            >
              Reconnect
            </button>
          )}
        </div>
        <form
          className="card-row"
          style={{ marginTop: '0.5rem' }}
          onSubmit={(e) => {
            e.preventDefault();
            if (braveKey.trim()) void saveBraveKey(braveKey.trim());
          }}
        >
          <label className="grow" style={{ fontSize: '0.85rem' }}>
            <span className="card-sub">
              Brave Search API key (optional) —{' '}
              {braveSet
                ? 'set; searches prefer Brave.'
                : 'not set; searches use Firecrawl and Wikipedia.'}
            </span>
            <input
              type="password"
              autoComplete="off"
              value={braveKey}
              onChange={(e) => setBraveKey(e.target.value)}
              placeholder={braveSet ? 'Enter a new key to replace it' : 'Paste a Brave API key'}
              aria-label="Brave Search API key"
              style={{ width: '100%' }}
            />
          </label>
          <button type="submit" className="ghost-btn" disabled={braveSaving || !braveKey.trim()}>
            Save key
          </button>
          {braveSet && (
            <button
              type="button"
              className="ghost-btn"
              disabled={braveSaving}
              onClick={() => void saveBraveKey('')}
            >
              Remove key
            </button>
          )}
        </form>
      </div>

      <h3>Your servers</h3>
      <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', marginTop: 0 }}>
        Switch on <strong>Use in comments and partner</strong> for a server to let comment threads
        and the writing partner call its tools. Only those two features ever use them, and they run
        without asking each time — so only switch it on for servers you trust with what the model
        reads in your notes.
      </p>
      {remote.length === 0 && (
        <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)' }}>No servers added yet.</p>
      )}
      {remote.map((s) => (
        <div className="card" key={s.id}>
          <div className="card-row">
            <div className="grow">
              <div className="card-title">{s.name}</div>
              <div className="card-sub">{s.url ?? s.command ?? s.transport}</div>
            </div>
            {statusBadge(s)}
            <label className="field-row" style={{ fontSize: '0.85rem' }}>
              <input
                type="checkbox"
                checked={partnerIds.includes(s.id)}
                onChange={(e) => void togglePartner(s.id, e.target.checked)}
              />
              Use in comments and partner
            </label>
            <button
              className="ghost-btn"
              onClick={() =>
                void ipc
                  .setMcpServerEnabled(s.id, !s.enabled)
                  .then(refresh)
                  .catch((e) => setError(String(e)))
              }
            >
              {s.enabled ? 'Disable' : 'Enable'}
            </button>
            <button
              className="danger-btn"
              onClick={() => void ipc.deleteMcpServer(s.id).then(refresh)}
            >
              Delete
            </button>
          </div>
        </div>
      ))}
      <button className="primary-btn" onClick={() => setAdding(true)}>
        Add remote server
      </button>

      <InstallBaconMcpSection />

      {adding && (
        <Dialog title="Add remote MCP server" onClose={() => setAdding(false)}>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void addRemote();
            }}
          >
            <div className="field">
              <label htmlFor="mcp-name">Name</label>
              <input
                id="mcp-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                required
              />
            </div>
            <div className="field">
              <label htmlFor="mcp-url">URL</label>
              <input
                id="mcp-url"
                value={url}
                onChange={(e) => setUrl(e.target.value)}
                placeholder="https://…"
                required
              />
            </div>
            <div className="field">
              <label htmlFor="mcp-token">Bearer token (optional)</label>
              <input
                id="mcp-token"
                type="password"
                value={token}
                onChange={(e) => setToken(e.target.value)}
                autoComplete="off"
              />
              <span className="hint">Stored encrypted in the engine; never shown again.</span>
            </div>
            <div className="form-actions">
              <button type="submit" className="primary-btn">
                Add and connect
              </button>
              <button
                type="button"
                className="ghost-btn"
                data-close
                onClick={() => setAdding(false)}
              >
                Cancel
              </button>
            </div>
          </form>
        </Dialog>
      )}
    </>
  );
}
