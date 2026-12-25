import { screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { beforeEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import type { InstanceView, Provider } from '@/ipc/types';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { BuildPlacePicker } from './BuildPlacePicker';

const TAB = 'build-tab';

function Picker() {
  const [isOpen, setOpen] = useState(false);
  return <BuildPlacePicker tabId={TAB} isOpen={isOpen} onOpenChange={setOpen} />;
}

/** A chat tab of the mock account in `slot`: Work (1) builds on this computer, Research in Linux. */
function openTab(slot: number, provider: Provider = 'claude') {
  useTerminalStore.setState((state) => ({
    tabs: {
      ...state.tabs,
      [TAB]: {
        id: TAB,
        slot,
        kind: 'claude',
        cwd: '/Users/me/Projects/app',
        chat: true,
        provider,
        title: 'app',
        phase: 'ready',
        exitCode: null,
        endedByStop: false,
        error: null,
      },
    },
  }));
}

async function slotOf(name: string, connection: ReturnType<typeof createMockConnection>) {
  const views = (await connection.client.call('instance.list', null)) as InstanceView[];
  const view = views.find((item) => item.instance.name === name);
  if (!view) throw new Error(`no mock account ${name}`);
  return view;
}

describe('BuildPlacePicker', () => {
  beforeEach(() => pretendPlatform('mac'));

  it('says where the account builds and moves it for the whole account', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const work = await slotOf('Work', connection);
    openTab(work.instance.slot);
    const { user } = renderWithProviders(<Picker />, { connection });

    const chip = await screen.findByRole('button', { name: '硬體加速' });
    await user.click(chip);
    const menu = await screen.findByRole('menu');
    expect(menu).toHaveAttribute('aria-label', '編譯與測試在哪裡跑');
    expect(within(menu).getByText('任務引擎')).toBeInTheDocument();

    const host = within(menu).getByRole('menuitemradio', { name: '硬體加速' });
    expect(host).toHaveAttribute('aria-checked', 'true');
    expect(within(host).getByText('Mac 原生效能')).toBeVisible();
    expect(host).toHaveAccessibleDescription(
      'Mac 原生效能，編譯與測試交給這台 Mac 執行，沙箱只跑對話',
    );
    const linux = within(menu).getByRole('menuitemradio', { name: '沙箱隔離' });
    expect(linux).toHaveAttribute('aria-checked', 'false');
    expect(within(linux).getByText('一般效能')).toBeVisible();
    expect(linux).toHaveAccessibleDescription('一般效能，編譯與測試全部留在沙箱裡，不動用這台 Mac');

    await user.click(linux);
    await screen.findByRole('button', { name: '沙箱隔離' });
    const updated = await slotOf('Work', connection);
    expect(updated.instance.buildPlace).toBe('linux');
  });

  it('shows an account that builds in Linux', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const research = await slotOf('Research', connection);
    openTab(research.instance.slot);
    renderWithProviders(<Picker />, { connection });
    expect(await screen.findByRole('button', { name: '沙箱隔離' })).toBeInTheDocument();
  });

  it('names Windows instead of a Mac there', async () => {
    pretendPlatform('windows');
    const connection = createMockConnection({ live: false, latency: 0 });
    const work = await slotOf('Work', connection);
    openTab(work.instance.slot);
    const { user } = renderWithProviders(<Picker />, { connection });
    await user.click(await screen.findByRole('button', { name: '硬體加速' }));
    const menu = await screen.findByRole('menu');
    const host = within(menu).getByRole('menuitemradio', { name: '硬體加速' });
    expect(within(host).getByText('Windows 原生效能')).toBeVisible();
    expect(host).toHaveAccessibleDescription(
      'Windows 原生效能，編譯與測試交給這台電腦執行，沙箱只跑對話',
    );
    expect(within(menu).queryByText(/Mac/)).toBeNull();
  });

  it('is the same choice in a conversation with Codex', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const work = await slotOf('Work', connection);
    openTab(work.instance.slot, 'codex');
    const { user } = renderWithProviders(<Picker />, { connection });
    await user.click(await screen.findByRole('button', { name: '硬體加速' }));
    await user.click(await screen.findByRole('menuitemradio', { name: '沙箱隔離' }));
    await screen.findByRole('button', { name: '沙箱隔離' });
    expect((await slotOf('Work', connection)).instance.buildPlace).toBe('linux');
  });

  it('shows nothing for a tab whose account is unknown', async () => {
    openTab(999);
    const { container } = renderWithProviders(<Picker />);
    await waitFor(() => expect(container.querySelector('button')).toBeNull());
  });
});
