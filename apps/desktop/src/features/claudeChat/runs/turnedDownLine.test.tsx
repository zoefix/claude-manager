import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ToolItem } from '../chatModel';
import { ToolGroup } from '../ToolGroup';
import { toolTitle } from '../toolActivity';
import { ToolRow } from '../tools/ToolRow';

const START = Date.UTC(2026, 2, 2, 10);
/** Half a minute went by until the person answered. */
const TIMES = { startedAt: START, endedAt: START + 30_000 };

function tool(id: string, name: string, input: unknown, more: Partial<ToolItem> = {}): ToolItem {
  return { kind: 'tool', id, tool: name, input, state: 'done', output: '', ...TIMES, ...more };
}
const ran = (id: string, command: string) => tool(id, 'Bash', { command }, { output: 'fine' });
const DENIED = { state: 'stopped', isRefused: true } as const;
const denied = (id: string, name: string, input: unknown) => tool(id, name, input, DENIED);
const notRun = (id: string, command: string) => denied(id, 'Bash', { command });
const change = (id: string, name: string) =>
  denied(id, 'Edit', { file_path: `/w/src/${name}`, old_string: 'old', new_string: `new ${name}` });

const show = (...tools: ToolItem[]) =>
  renderWithProviders(<ToolGroup entries={tools} tools={tools} />);
const lines = () => screen.getAllByRole('button').map((line) => line.textContent);
/** What it is called by whoever hears it: its words, then its numbers and its end. */
const heard = (name: RegExp) => screen.findByRole('button', { name });

describe('a call that was turned down', () => {
  it('says that it did not run, with a quiet word and no time', async () => {
    const { user } = show(notRun('a', 'git push origin main'));
    const line = await heard(/^沒有執行 git push origin main\s*已拒絕$/);
    for (const word of ['已停止', '失敗', '成功', '30s']) {
      expect(screen.queryByText(word)).not.toBeInTheDocument();
    }
    expect(line).not.toHaveAccessibleDescription();
    await user.click(line);
    expect(screen.getByText('這一步沒有獲准執行。')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('tells a command whole where its line has only a part', async () => {
    const { user } = show(notRun('a', 'cd /w/app && pnpm publish'));
    await user.click(await heard(/^沒有執行 pnpm publish\s*已拒絕$/));
    expect(screen.getByText('cd /w/app && pnpm publish')).toBeInTheDocument();
  });

  it('shows the change that was not made, and never as one that was', async () => {
    const { user } = show(change('a', 'a.rs'));
    await user.click(await heard(/^沒有編輯 a\.rs\s*已拒絕$/));
    expect(screen.getByText('這次修改沒有獲准，檔案沒有改動。')).toBeInTheDocument();
    expect(screen.getByText('new a.rs')).toBeInTheDocument();
    expect(screen.queryByText('+1')).not.toBeInTheDocument();
  });

  it('shows what a tool was to be given', async () => {
    const { user } = show(denied('a', 'mcp__notes__add', { text: 'Ship it' }));
    await user.click(await heard(/^沒有使用 notes · add\s*已拒絕$/));
    expect(screen.getByText('這一步沒有獲准執行。')).toBeInTheDocument();
    expect(screen.getByText('Ship it')).toBeInTheDocument();
  });

  it('keeps apart from those that ran, which are counted without it', async () => {
    show(ran('a', 'pnpm vitest run a'), notRun('b', 'pnpm vitest run b'));
    expect(await heard(/^執行了 pnpm vitest run a\s*30s\s*成功$/)).toBeInTheDocument();
    expect(await heard(/^沒有執行 pnpm vitest run b\s*已拒絕$/)).toBeInTheDocument();
    expect(lines()).toHaveLength(2);
  });

  it('is counted apart where several like it ran', async () => {
    const more = [ran('c', 'pnpm vitest run c'), ran('d', 'pnpm vitest run d')];
    show(ran('a', 'pnpm vitest run a'), notRun('b', 'pnpm vitest run b'), ...more);
    expect(await heard(/^執行了 pnpm vitest\s*2 次\s*30s\s*成功$/)).toBeInTheDocument();
    expect(await heard(/^沒有執行 pnpm vitest run b\s*已拒絕$/)).toBeInTheDocument();
  });

  it('shares a line with the next one like it', async () => {
    const { user } = show(notRun('a', 'git push origin main'), notRun('b', 'git push --force'));
    const line = await heard(/^沒有執行 git push\s*2 次\s*已拒絕$/);
    expect(line).toHaveAccessibleDescription('--force');
    await user.click(line);
    expect(await heard(/^1\s*origin main\s*已拒絕$/)).toBeInTheDocument();
    expect(await heard(/^2\s*--force\s*已拒絕$/)).toBeInTheDocument();
  });

  it('has one line for a change of several files, which names them', async () => {
    const { user } = show(change('a', 'a.rs'), change('b', 'b.rs'), change('c', 'c.rs'));
    const line = await heard(/^沒有修改 3 個檔案\s*已拒絕$/);
    expect(line).toHaveAccessibleDescription('a.rs、b.rs、c.rs');
    await user.click(line);
    await user.click(await heard(/^2\s*b\.rs\s*已拒絕$/));
    expect(screen.getByText('new b.rs')).toBeInTheDocument();
  });

  it('has one line for one file changed in two places', async () => {
    show(change('a', 'a.rs'), change('b', 'a.rs'));
    expect(await heard(/^沒有編輯 a\.rs\s*2 次\s*已拒絕$/)).toBeInTheDocument();
  });

  it('is told the same among the steps of a subagent', async () => {
    const step = notRun('a', 'git push origin main');
    const title = toolTitle(step, false, i18n.t.bind(i18n));
    const { user } = renderWithProviders(<ToolRow item={step} title={title} isCompact />);
    const row = await heard(/^沒有執行 git push origin main\s*已拒絕$/);
    await user.click(row);
    expect(screen.getByText('這一步沒有獲准執行。')).toBeInTheDocument();
  });
});

it('leaves a call that was cut short as it was', async () => {
  show(tool('a', 'Bash', { command: 'git push origin main' }, { state: 'stopped' }));
  expect(await heard(/^執行了 git push origin main\s*30s\s*已停止$/)).toBeInTheDocument();
});
