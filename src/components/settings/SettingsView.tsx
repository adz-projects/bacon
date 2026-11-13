import { useRouteStore, type SettingsSection } from '@/stores/routeStore';
import ProvidersPanel from './ProvidersPanel';
import McpServersPanel from './McpServersPanel';
import SearchPanel from './SearchPanel';
import FilingPanel from './FilingPanel';
import AppearancePanel from './AppearancePanel';
import AdvancedPanel from './AdvancedPanel';

const SECTIONS: { id: SettingsSection; label: string }[] = [
  { id: 'providers', label: 'Providers' },
  { id: 'mcp', label: 'MCP servers' },
  { id: 'search', label: 'Search' },
  { id: 'filing', label: 'Auto-filing' },
  { id: 'appearance', label: 'Appearance' },
  { id: 'advanced', label: 'Advanced' },
];

export default function SettingsView() {
  const section = useRouteStore((s) => s.settingsSection);
  const goto = useRouteStore((s) => s.goto);

  return (
    <div className="settings">
      <nav className="settings-nav" aria-label="Settings sections">
        {SECTIONS.map((s) => (
          <button
            key={s.id}
            className={section === s.id ? 'selected' : ''}
            onClick={() => goto('settings', s.id)}
            aria-current={section === s.id}
          >
            {s.label}
          </button>
        ))}
      </nav>
      <div className="settings-panel">
        {section === 'providers' && <ProvidersPanel />}
        {section === 'mcp' && <McpServersPanel />}
        {section === 'search' && <SearchPanel />}
        {section === 'filing' && <FilingPanel />}
        {section === 'appearance' && <AppearancePanel />}
        {section === 'advanced' && <AdvancedPanel />}
      </div>
    </div>
  );
}
