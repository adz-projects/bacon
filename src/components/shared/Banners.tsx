import { useStackStore } from '@/stores/stackStore';
import { useConfigStore } from '@/stores/configStore';
import { useRouteStore } from '@/stores/routeStore';

export default function Banners() {
  const status = useStackStore((s) => s.status);
  const phase = useStackStore((s) => s.phase);
  const engine = useStackStore((s) => s.engine);
  const refresh = useStackStore((s) => s.refresh);
  const config = useConfigStore((s) => s.config);
  const recovered = useConfigStore((s) => s.recovered);
  const goto = useRouteStore((s) => s.goto);

  return (
    <div className="banners">
      {phase === 'ready' && status === 'backend_down' && (
        <div className="banner banner-danger" role="alert">
          <span>
            The engine is not reachable. Notes, folders and export still work; AI features are
            paused.
            {engine?.startup_error ? ` (${engine.startup_error})` : ''}
          </span>
          <button onClick={() => void refresh()}>Retry</button>
        </div>
      )}
      {config?.setup_completed && config.needs_default_provider && (
        <div className="banner banner-warn" role="status">
          <span>No provider is set, so AI features are off.</span>
          <button onClick={() => goto('settings', 'providers')}>Add a provider</button>
        </div>
      )}
      {recovered && (
        <div className="banner banner-warn" role="status">
          <span>
            Settings could not be read and were reset. The unreadable file was backed up beside
            config.json.
          </span>
        </div>
      )}
    </div>
  );
}
