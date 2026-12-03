import { useRouteStore, type SettingsSection } from '@/stores/routeStore';
import ProvidersPanel from './ProvidersPanel';
import AiModelsPanel from './AiModelsPanel';
import McpServersPanel from './McpServersPanel';
import SearchPanel from './SearchPanel';
import SortingLogPanel from './SortingLogPanel';
import HelperModelsPanel from './HelperModelsPanel';
import VaultPanel from './VaultPanel';
import HotkeysPanel from './HotkeysPanel';
import StyleCalibrationPanel from './StyleCalibrationPanel';
import AppearancePanel from './AppearancePanel';
import AdvancedPanel from './AdvancedPanel';

const SECTIONS: { id: SettingsSection; label: string }[] = [
  { id: 'providers', label: 'Providers' },
  { id: 'models', label: 'AI models' },
  { id: 'helpers', label: 'Helper models' },
  { id: 'mcp', label: 'MCP servers' },
  { id: 'search', label: 'Search' },
  { id: 'filing', label: 'Sorting' },
  { id: 'vault', label: 'Vault' },
  { id: 'appearance', label: 'Appearance' },
  { id: 'hotkeys', label: 'Hotkeys' },
  { id: 'style', label: 'Style Calibration' },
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
        {section === 'models' && <AiModelsPanel />}
        {section === 'helpers' && <HelperModelsPanel />}
        {section === 'mcp' && <McpServersPanel />}
        {section === 'search' && <SearchPanel />}
        {section === 'filing' && <SortingLogPanel />}
        {section === 'vault' && <VaultPanel />}
        {section === 'appearance' && <AppearancePanel />}
        {section === 'hotkeys' && <HotkeysPanel />}
        {section === 'style' && <StyleCalibrationPanel />}
        {section === 'advanced' && <AdvancedPanel />}
      </div>
    </div>
  );
}
