import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { crewIds } from '@/ipc/mock/crew/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { crewMock, resetCrew, useSampleProject } from '../lineup/testKit';
import { ProjectSheet } from './ProjectSheet';

function Live() {
  const project = useSampleProject(crewIds.app);
  return project ? <ProjectSheet project={project} isOpen onOpenChange={() => {}} /> : null;
}

async function open() {
  const { connection, call } = crewMock();
  const view = renderWithProviders(<Live />, { connection, path: '/team', route: '/team' });
  const sheet = await screen.findByRole('dialog', { name: '專案設定' });
  return { ...view, call, sheet };
}

afterEach(() => {
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
});

const updates = (call: ReturnType<typeof crewMock>['call']) =>
  call.mock.calls.filter(([method]) => method === 'crew.updateProject').map(([, params]) => params);

describe('the board’s settings', () => {
  it('reach every member, 駕駛員 only, or nobody', async () => {
    const { sheet, user, call } = await open();
    const modes = within(sheet).getByRole('radiogroup', { name: '討論板' });
    expect(within(modes).getByRole('radio', { name: '開' })).toBeChecked();
    await user.click(within(modes).getByRole('radio', { name: '只給駕駛員' }));
    await waitFor(() =>
      expect(updates(call)).toContainEqual({ project: crewIds.app, board: 'lead_only' }),
    );
  });

  it('check the files that never count before they are kept', async () => {
    const { sheet, user, call } = await open();
    await user.click(within(sheet).getByRole('button', { name: /^不算改動的檔案/ }));
    const files = await screen.findByRole('dialog', { name: '不算改動的檔案' });
    expect(within(files).getByText('Cargo.lock')).toBeInTheDocument();
    const field = within(files).getByRole('textbox', { name: '加入檔案' });
    const add = within(files).getByRole('button', { name: '加入' });
    for (const [typed, problem] of [
      ['/srv/app/gen.ts', '寫相對於儲存庫的路徑'],
      ['src/../../secret', '不能用 .. 指到儲存庫外'],
      ['pnpm-lock.yaml', '這個已經一律不算'],
    ] as const) {
      await user.clear(field);
      await user.type(field, typed);
      expect(within(files).getByText(problem)).toBeInTheDocument();
      expect(add).toBeDisabled();
    }
    await user.clear(field);
    await user.type(field, './src/gen/api.ts{Enter}');
    await waitFor(() =>
      expect(updates(call)).toContainEqual({
        project: crewIds.app,
        boardIgnored: ['src/gen/api.ts'],
      }),
    );
  });
});
