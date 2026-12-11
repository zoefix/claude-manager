import { screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { usePanelTab } from '../board/panelTab';
import { crewMock } from '../crewTestKit';
import { TaskNotes } from '../task/TaskNotes';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

function notes(patch: Record<string, unknown>) {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  // The sample board, whose review thread is 「登入頁表單樣式」's.
  crew.showBoard();
  const handlers = crew.handlers();
  const project = (handlers['crew.projects'](null as never) as CrewProject[]).find(
    (one) => one.id === 'g1cmdv',
  ) as CrewProject;
  const task = { ...(crew.tasks.find((one) => one.id === 't00006') as CrewTask), ...patch };
  const onOpen = vi.fn();
  function Tab() {
    return <span data-testid="tab">{usePanelTab(project.id)}</span>;
  }
  const view = renderWithProviders(
    <>
      <TaskNotes project={project} task={task} onOpen={onOpen} />
      <Tab />
    </>,
    { connection },
  );
  return { ...view, onOpen };
}

const VERIFIER = { member: 'm6test', memberName: '測試', chosen: 'named' };

it('says who verifies a task before it is done', async () => {
  notes({ state: 'working', verification: { ...VERIFIER, state: 'pending', chosen: 'default' } });
  expect(await screen.findByText('做完後由「測試」驗證（專案預設）')).toBeInTheDocument();
});

it('says how far its verification went, and opens the verifier’s task and their thread', async () => {
  const { user, onOpen } = notes({
    id: 't00002',
    verification: { ...VERIFIER, state: 'sent_back', round: 2, review: 'tvrfy1' },
  });
  expect(await screen.findByText('由「測試」驗證')).toBeInTheDocument();
  expect(screen.getByText('退回修改，第 2／3 輪')).toBeInTheDocument();
  await user.click(screen.getByRole('button', { name: '看驗證任務' }));
  expect(onOpen).toHaveBeenCalledWith('tvrfy1');
  await user.click(await screen.findByRole('button', { name: '看討論' }));
  expect(screen.getByTestId('tab')).toHaveTextContent('board');
});

it('says why a task is not verified, but not for a review', async () => {
  notes({ verification: { state: 'skipped', skip: 'no_branch' } });
  expect(await screen.findByText('不驗證：它沒有自己的分支')).toBeInTheDocument();
});
