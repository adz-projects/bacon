import { describe, expect, it } from 'vitest';
import { DESKTOP_CHAT_APPS, buildAppGuide } from './baconMcpApps';

describe('baconMcpApps', () => {
  it('escapes Windows paths in JSON snippets so JSON.parse recovers the exact command', () => {
    const winPath = 'D:\\Coding Projects\\Kitty\\Bacon\\bacon-mcp.exe';
    const guide = buildAppGuide('cursor', winPath);
    const parsed = JSON.parse(guide.snippets[0].code) as {
      mcpServers: { bacon: { command: string } };
    };
    expect(parsed.mcpServers.bacon.command).toBe(winPath);
  });

  it('escapes Windows paths in Codex TOML and explains the ChatGPT Desktop limitation', () => {
    const winPath = 'D:\\Coding Projects\\Kitty\\Bacon\\bacon-mcp.exe';
    const guide = buildAppGuide('codex', winPath);
    expect(guide.note).toMatch(/remote HTTP/i);
    const toml = guide.snippets.find((s) => s.label.includes('config.toml'));
    expect(toml).toBeDefined();
    expect(toml?.code).toContain('type = "stdio"');
    expect(toml?.code).toContain(`command = ${JSON.stringify(winPath)}`);
  });

  it('falls back to a placeholder when binaryPath is null', () => {
    const guide = buildAppGuide('other', null);
    expect(guide.snippets[0].code).toBe('<path-to-bacon-mcp>');
    const parsed = JSON.parse(guide.snippets[1].code) as {
      mcpServers: { bacon: { command: string } };
    };
    expect(parsed.mcpServers.bacon.command).toBe('<path-to-bacon-mcp>');
  });

  it('returns steps and snippets for every supported app entry', () => {
    for (const app of DESKTOP_CHAT_APPS) {
      const guide = buildAppGuide(
        app.id,
        '/usr/local/bin/bacon-mcp',
        '/home/user/.config/Claude/claude_desktop_config.json'
      );
      expect(guide.steps.length).toBeGreaterThan(0);
      expect(guide.snippets.length).toBeGreaterThan(0);
    }
  });
});
