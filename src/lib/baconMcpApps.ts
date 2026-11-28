export type DesktopChatAppId =
  'claude-code' | 'cursor' | 'lm-studio' | 'codex' | 'claude-desktop' | 'other';

export interface AppSnippet {
  label: string;
  code: string;
}

export interface DesktopChatAppGuide {
  id: DesktopChatAppId;
  label: string;
  note?: string;
  steps: string[];
  snippets: AppSnippet[];
}

export const DESKTOP_CHAT_APPS: { id: DesktopChatAppId; label: string }[] = [
  { id: 'claude-code', label: 'Claude Code' },
  { id: 'cursor', label: 'Cursor' },
  { id: 'lm-studio', label: 'LM Studio' },
  { id: 'codex', label: 'ChatGPT / Codex' },
  { id: 'claude-desktop', label: 'Claude Desktop (manual)' },
  { id: 'other', label: 'Other MCP app (stdio)' },
];

const FALLBACK_BINARY = '<path-to-bacon-mcp>';

function mcpServersJson(command: string): string {
  return JSON.stringify(
    {
      mcpServers: {
        bacon: {
          command,
        },
      },
    },
    null,
    2
  );
}

function codexToml(command: string): string {
  return [
    '[mcp_servers.bacon]',
    'type = "stdio"',
    `command = ${JSON.stringify(command)}`,
    'args = []',
  ].join('\n');
}

export function buildAppGuide(
  appId: DesktopChatAppId,
  binaryPath: string | null,
  claudeConfigPath?: string | null
): DesktopChatAppGuide {
  const command = binaryPath && binaryPath.trim() ? binaryPath.trim() : FALLBACK_BINARY;
  const jsonSnippet = mcpServersJson(command);

  switch (appId) {
    case 'claude-code':
      return {
        id: 'claude-code',
        label: 'Claude Code',
        steps: [
          'Open a terminal and run the command below to register Bacon globally (or omit --scope user for the current project only).',
          'Start a new Claude Code session and run /mcp to confirm bacon is connected.',
        ],
        snippets: [
          {
            label: 'Terminal command',
            code: `claude mcp add --scope user bacon -- "${command}"`,
          },
        ],
      };

    case 'cursor':
      return {
        id: 'cursor',
        label: 'Cursor',
        steps: [
          'Open Cursor Settings → Tools & MCP → New MCP Server (or edit ~/.cursor/mcp.json, or %USERPROFILE%\\.cursor\\mcp.json on Windows).',
          'Merge the entry below into your mcpServers object and save.',
          'Toggle Bacon on in Cursor’s MCP list if it does not connect automatically.',
        ],
        snippets: [
          {
            label: 'mcp.json',
            code: jsonSnippet,
          },
        ],
      };

    case 'lm-studio':
      return {
        id: 'lm-studio',
        label: 'LM Studio',
        steps: [
          'In LM Studio, open the Program tab in the right-hand sidebar and choose Install → Edit mcp.json (stored at %USERPROFILE%\\.lmstudio\\mcp.json on Windows or ~/.lmstudio/mcp.json on macOS/Linux).',
          'Merge the entry below into your mcpServers object and save.',
          'Return to chat and enable the bacon toolset for your model.',
        ],
        snippets: [
          {
            label: 'mcp.json',
            code: jsonSnippet,
          },
        ],
      };

    case 'codex':
      return {
        id: 'codex',
        label: 'ChatGPT / Codex',
        note: 'Standard ChatGPT Desktop chat only supports remote HTTP MCP servers (connectors) and cannot launch local stdio servers like bacon-mcp. OpenAI Codex and ChatGPT local/Work mode support local stdio servers through ~/.codex/config.toml.',
        steps: [
          'Run the Codex CLI command below, or open ~/.codex/config.toml (%USERPROFILE%\\.codex\\config.toml on Windows) and add the TOML block.',
          'Start a new Codex or local Work session so it picks up the bacon server.',
        ],
        snippets: [
          {
            label: 'Codex CLI',
            code: `codex mcp add bacon -- "${command}"`,
          },
          {
            label: '~/.codex/config.toml',
            code: codexToml(command),
          },
        ],
      };

    case 'claude-desktop':
      return {
        id: 'claude-desktop',
        label: 'Claude Desktop (manual)',
        steps: [
          claudeConfigPath
            ? `In Claude Desktop, open Settings → Developer → Edit Config (or open ${claudeConfigPath} directly).`
            : 'In Claude Desktop, open Settings → Developer → Edit Config (claude_desktop_config.json).',
          'Merge the entry below into your mcpServers object and save.',
          'Completely quit Claude Desktop from the system tray / menu bar and reopen it.',
        ],
        snippets: [
          {
            label: 'claude_desktop_config.json',
            code: jsonSnippet,
          },
        ],
      };

    case 'other':
      return {
        id: 'other',
        label: 'Other MCP app (stdio)',
        steps: [
          'In your app’s MCP settings, add a local stdio server with the executable path below and no arguments or required environment variables.',
          'If your app accepts a standard mcpServers JSON file, merge the JSON snippet below.',
        ],
        snippets: [
          {
            label: 'Executable (stdio command, no args)',
            code: command,
          },
          {
            label: 'Standard mcpServers JSON',
            code: jsonSnippet,
          },
        ],
      };
  }
}
