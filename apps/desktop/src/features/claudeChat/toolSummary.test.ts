import { describe, expect, it } from 'vitest';
import manifest from '../../../guest/claude-gui/plugin/.claude-plugin/plugin.json?raw';
import register from '../../../guest/claude-gui/plugin/hooks/register.ts?raw';
import { isQuietTool, isReadOnlyTool, toolTarget } from './toolSummary';

describe('isQuietTool', () => {
  it('hides the plan tool under the name the plugin gives it', () => {
    const tool = `mcp__${JSON.parse(manifest).name}__update_plan`;
    expect(register).toContain(`'${tool}'`);
    expect(isQuietTool(tool)).toBe(true);
  });

  it('still hides it in sessions recorded under the old plugin name', () => {
    expect(isQuietTool('mcp__cm-claude-gui__update_plan')).toBe(true);
    expect(isQuietTool('Bash')).toBe(false);
  });
});

describe('how calls are drawn', () => {
  it('lets the calls that only look share a line', () => {
    for (const tool of ['Read', 'Grep', 'Glob', 'WebFetch', 'WebSearch', 'ToolSearch']) {
      expect(isReadOnlyTool(tool)).toBe(true);
    }
    expect(isReadOnlyTool('Bash')).toBe(false);
    expect(isReadOnlyTool('Edit')).toBe(false);
    expect(isReadOnlyTool('mcp__x__read')).toBe(false);
  });
});

describe('toolTarget', () => {
  it('names a file without its folder, whichever name Linux has for that', () => {
    for (const folder of ['/Users/me/app', '/mnt/cm-host/c/Users/me/app']) {
      const file = `${folder}/src/auth.rs`;
      expect(toolTarget({ file_path: file })).toEqual({ short: 'auth.rs', full: file });
    }
  });
});
