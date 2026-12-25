import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { ShortcutStatus } from '@/ipc/types';
import { ids, pretendPlatform, stubShortcuts } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { useOnboardingFlow } from '../useOnboardingFlow';
import { CommandsStep } from './CommandsStep';

const flow = { back: vi.fn(), next: vi.fn() } as unknown as ReturnType<typeof useOnboardingFlow>;

function notOnPath(dir: string): ShortcutStatus {
  return {
    installed: false,
    dir,
    managerName: 'cm',
    shell: null,
    dirOnPath: false,
    shellProblem: null,
    rcFile: null,
    commands: [{ name: 'cm', instance: null, link: 'missing', resolution: { kind: 'notFound' } }],
  };
}

describe('commands step', () => {
  it('says what it is checking', async () => {
    pretendPlatform('windows');
    const connection = createMockConnection({ live: false, latency: 0 });
    stubShortcuts(connection, null);
    const first = renderWithProviders(<CommandsStep flow={flow} />, {
      connection,
      language: 'en',
    });
    expect(await screen.findByText('Checking your PATH settings…')).toBeVisible();
    first.unmount();

    pretendPlatform('mac');
    const macConnection = createMockConnection({ live: false, latency: 0 });
    stubShortcuts(macConnection, null);
    const second = renderWithProviders(<CommandsStep flow={flow} />, {
      connection: macConnection,
    });
    expect(await screen.findByText('正在向登入 shell 確認…')).toBeVisible();
    second.unmount();
  });

  it('offers to add the folder to the user PATH variable on Windows', async () => {
    pretendPlatform('windows');
    const dir = String.raw`C:\Users\me\.local\bin`;
    const connection = createMockConnection({ live: false, latency: 0 });
    stubShortcuts(connection, notOnPath(dir));
    const { unmount } = renderWithProviders(<CommandsStep flow={flow} />, {
      connection,
      language: 'en',
    });

    expect(await screen.findByText(`${dir} isn’t in your PATH`)).toBeVisible();
    expect(
      screen.getByText(
        'Adds the folder to your user PATH environment variable. Uninstalling removes it.',
      ),
    ).toBeVisible();
    expect(screen.getByRole('button', { name: 'Add to PATH for me' })).toBeEnabled();
    expect(document.body.textContent).not.toContain('.zshrc');
    unmount();
  });

  it('offers to edit the shell startup file on macOS', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    stubShortcuts(connection, notOnPath('/Users/me/.local/bin'));
    const { unmount } = renderWithProviders(<CommandsStep flow={flow} />, { connection });

    expect(await screen.findByText('~/.local/bin 不在 PATH 中')).toBeVisible();
    expect(screen.getByText('會在 ~/.zshrc 加入一段設定，解除安裝時移除。')).toBeVisible();
    expect(screen.getByRole('button', { name: '幫我加入 PATH' })).toBeEnabled();
    unmount();
  });

  it('says which program each command of an account opens', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('instance.addProvider', { instance: ids.work, provider: 'codex' });
    const { unmount } = renderWithProviders(<CommandsStep flow={flow} />, { connection });

    const rowOf = async (name: string) => (await screen.findByText(name)).closest('li');
    expect(await rowOf('claude1')).toHaveTextContent('用 Work 開啟 Claude Code');
    expect(await rowOf('codex1')).toHaveTextContent('用 Work 開啟 Codex');
    expect(await rowOf('claude2')).toHaveTextContent('用 Personal 開啟 Claude Code');
    expect(screen.queryByText('codex2')).toBeNull();
    unmount();
  });

  it('marks installed commands and names what took a command’s name instead', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    stubShortcuts(connection, {
      installed: true,
      dir: '/Users/me/.local/bin',
      managerName: 'cm',
      shell: null,
      dirOnPath: true,
      shellProblem: null,
      rcFile: '/Users/me/.zshrc',
      commands: [
        { name: 'cm', instance: null, link: 'installed', resolution: { kind: 'ours' } },
        {
          name: 'claude1',
          instance: null,
          link: 'installed',
          resolution: { kind: 'alias', definition: 'ssh old-vm claude' },
        },
      ],
    });
    const { unmount } = renderWithProviders(<CommandsStep flow={flow} />, { connection });

    expect(await screen.findByText('安裝位置：~/.local/bin · 已在 PATH 中')).toBeVisible();
    expect(screen.getByText("已被占用：alias claude1='ssh old-vm claude'")).toBeVisible();
    // Only the command that really runs ours gets the check mark.
    expect(screen.getAllByRole('img', { name: '已安裝' })).toHaveLength(1);
    expect(screen.queryByText(/不在 PATH 中/)).toBeNull();
    expect(screen.getByRole('button', { name: '繼續' })).toBeEnabled();
    unmount();
  });
});
