import { describe, expect, it } from 'vitest';
import { connectSnippets } from './Settings';

describe('connectSnippets', () => {
  const s = connectSnippets('https://sync.example', 'tok123', '');
  it('builds a Claude Code command for the remote MCP', () => {
    expect(s.claude).toBe('claude mcp add --transport http --scope user supersync https://sync.example/mcp --header "Authorization: Bearer tok123"');
  });
  it('emits valid JSON and omits the project for all-project tokens', () => {
    expect(JSON.parse(s.json).mcpServers.supersync.url).toBe('https://sync.example/mcp');
    expect(s.cli).not.toContain('SUPERSYNC_PROJECT');
    expect(connectSnippets('https://sync.example', 't', 'p1').cli).toContain('SUPERSYNC_PROJECT=p1');
  });
});
