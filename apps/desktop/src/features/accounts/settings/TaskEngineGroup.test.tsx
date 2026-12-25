import { screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LinuxSection } from './LinuxSection';

function Sandbox({ id }: { id: string }) {
  const view = useInstanceById(id);
  return view ? <LinuxSection view={view} /> : null;
}

async function buildPlaceOf(id: string, connection: ReturnType<typeof createMockConnection>) {
  const views = (await connection.client.call('instance.list', null)) as InstanceView[];
  return views.find((view) => view.instance.id === id)?.instance.buildPlace;
}

describe('the 任務引擎 in an account’s settings', () => {
  beforeEach(() => pretendPlatform('mac'));

  it('shows the account’s engine and moves the whole account to the other one', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { user } = renderWithProviders(<Sandbox id={ids.work} />, { connection });

    const engines = await screen.findByRole('radiogroup', { name: '任務引擎' });
    expect(within(engines).getAllByRole('radio')).toHaveLength(2);
    const host = within(engines).getByRole('radio', { name: '硬體加速' });
    const linux = within(engines).getByRole('radio', { name: '沙箱隔離' });
    expect(host).toBeChecked();
    expect(linux).not.toBeChecked();
    expect(host).toHaveAccessibleDescription(
      'Mac 原生效能，編譯與測試交給這台 Mac 執行，沙箱只跑對話',
    );
    expect(linux).toHaveAccessibleDescription('一般效能，編譯與測試全部留在沙箱裡，不動用這台 Mac');
    expect(screen.getByText(/桌面版都照這個選擇/)).toBeVisible();

    await user.click(linux);
    await waitFor(() => expect(linux).toBeChecked());
    expect(
      call.mock.calls
        .filter(([method]) => method === 'instance.update')
        .map(([, params]) => params),
    ).toEqual([{ id: ids.work, patch: { buildPlace: 'linux' } }]);
    expect(await buildPlaceOf(ids.work, connection)).toBe('linux');
    connection.dispose();
  });

  it('leaves the engine alone when the chosen one is pressed again', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { user } = renderWithProviders(<Sandbox id={ids.research} />, { connection });

    const linux = await screen.findByRole('radio', { name: '沙箱隔離' });
    expect(linux).toBeChecked();
    await user.click(linux);
    expect(call.mock.calls.some(([method]) => method === 'instance.update')).toBe(false);
    connection.dispose();
  });

  it('names Windows instead of a Mac there', async () => {
    pretendPlatform('windows');
    const connection = createMockConnection({ live: false, latency: 0 });
    renderWithProviders(<Sandbox id={ids.work} />, { connection });

    const engines = await screen.findByRole('radiogroup', { name: '任務引擎' });
    const host = within(engines).getByRole('radio', { name: '硬體加速' });
    expect(within(engines).getByText('Windows 原生效能')).toBeVisible();
    expect(host).toHaveAccessibleDescription(
      'Windows 原生效能，編譯與測試交給這台電腦執行，沙箱只跑對話',
    );
    expect(within(engines).queryByText(/Mac/)).toBeNull();
    connection.dispose();
  });
});
