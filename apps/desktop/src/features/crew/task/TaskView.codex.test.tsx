// A task that an account's Codex does: its conversation, which has no terminal behind it, and who
// this app offers it to where going on would only stop again (docs/codex.md).
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { forgetDraft } from '@/features/claudeChat/draft/draftStore';
import type { MockConnection } from '@/ipc/mock';
import type { MockCrew } from '@/ipc/mock/crew';
import { type CodexScene, codexIds } from '@/ipc/mock/crew/codex';
import { crewIds } from '@/ipc/mock/crew/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../CrewPage';
import { showPane } from '../chat/chatPane';
import { taskChatKey } from '../chat/watchedChat';
import { crewMock, findRail, findTask, unfoldRail } from '../crewTestKit';
import { taskDraftKey } from './useTaskSend';

const TITLE = '登入回呼頁';
const CHAT = taskChatKey(codexIds.task);
const ASKS = '在對話裡問了一件事，等你回答';

let dispose = () => {};

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  forgetDraft(taskDraftKey(codexIds.task));
  act(() => showPane(CHAT, 'chat'));
  dispose();
  dispose = () => {};
});

type Prepare = (connection: MockConnection, crew: MockCrew) => void;

/**
 * Personal's Codex is a member of the first project, with the task as `scene` has it; `others`,
 * by their slots, have one too.
 */
function open({
  scene = 'working',
  path = `/team?task=${codexIds.task}`,
  others = [],
  prepare,
}: {
  scene?: CodexScene;
  path?: string;
  others?: number[];
  prepare?: Prepare;
} = {}) {
  const { connection, crew } = crewMock();
  for (const slot of [2, ...others]) connection.scenarios.codex.play(slot, 'signedIn');
  crew.showCodex(scene);
  prepare?.(connection, crew);
  const call = vi.spyOn(connection.client, 'call');
  const view = renderWithProviders(<CrewPage />, { path, route: '/team', connection });
  dispose = view.unmount;
  return { ...view, call };
}

describe('a task that an account’s Codex does', () => {
  it('is its conversation alone, though a terminal showed there before', async () => {
    // While somebody did it who has one.
    showPane(CHAT, 'terminal');
    open();
    const view = await findTask(TITLE);
    expect(await within(view).findByText(/^回呼頁接好了：登入後/)).toBeInTheDocument();
    expect(within(view).queryByRole('radio', { name: '終端機' })).toBeNull();
    expect(within(view).queryByRole('region', { name: /終端機$/ })).toBeNull();
    expect(within(view).getByRole('textbox').closest('[inert]')).toBeNull();
  });

  it('asks in that conversation, and goes on once it is answered there', async () => {
    const { user, call } = open({ scene: 'asking' });
    const view = await findTask(TITLE);
    const note = await within(view).findByRole('region', { name: ASKS });
    expect(note).toHaveTextContent('用上面的卡片回答。測試要先跑哪一邊？');
    expect(within(note).queryByRole('button')).toBeNull();
    const card = await within(view).findByRole('region', { name: 'Codex 的問題' });
    await user.click(within(card).getByRole('radio', { name: /^macOS/ }));
    await user.click(within(card).getByRole('button', { name: '送出' }));
    await waitFor(() => expect(within(view).queryByRole('region', { name: ASKS })).toBeNull());
    const answer = { kind: 'question', answers: [{ labels: ['macOS'] }] };
    expect(call).toHaveBeenCalledWith(
      'chat.command',
      expect.objectContaining({ action: expect.objectContaining({ kind: 'answer', answer }) }),
    );
  });

  it('says in its header until when it rests, and who does it once', async () => {
    open({ scene: 'resting' });
    const view = await findTask(TITLE);
    const says = await within(view).findByText(/^休息到 /);
    expect(says.closest('p')).toHaveTextContent(/^串接 · Personal · Codex\s*休息到 [^P]+$/);
  });

  it('says whose sign-in ended where that stopped it, and signs in from there', async () => {
    const stop = { reason: 'error', cause: 'signed_out' } as const;
    const { user } = open({
      prepare: (connection, crew) => {
        connection.scenarios.codex.play(2, 'ended');
        crew.changeTask(codexIds.task, { state: 'stopped', next: 'you', stop });
      },
    });
    const view = await findTask(TITLE);
    const note = await within(view).findByRole('region', {
      name: 'Personal 的 Codex 要重新登入。登入後按「繼續」。',
    });
    await user.click(await within(note).findByRole('button', { name: '登入 Codex' }));
    expect(await screen.findByRole('dialog', { name: '登入 Personal 的 Codex' })).toBeVisible();
  });

  it('is given pictures as Claude is', async () => {
    URL.createObjectURL = vi.fn(() => 'blob:preview');
    URL.revokeObjectURL = vi.fn();
    const { user, call } = open();
    const view = await findTask(TITLE);
    const box = await within(view).findByRole('textbox', { name: '傳話給串接' });
    const picture = new File([Uint8Array.of(137, 80, 78, 71)], 'a.png', { type: 'image/png' });
    fireEvent.paste(box, { clipboardData: { files: [picture] } });
    await within(view).findByRole('img', { name: '相片預覽' });
    await user.type(box, '像這樣{Enter}');
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('crew.send', {
        task: codexIds.task,
        text: '像這樣',
        images: [expect.any(String)],
      }),
    );
  });
});

describe('one of its that going on would only stop again', () => {
  /** The cards somebody else does, then those of a Codex: this computer's own, and Work's. */
  const OTHERS = ['前端', '介面設計', '測試', '調研', '文件'];
  const CODEX = ['後端', '發布'];

  const others = [1];

  const stopped: Prepare = (_, crew) => {
    const project = crew.project(crewIds.app);
    project.members.push(crew.member({ name: '發布', worker: { codex: ids.work } }, 'm9cdx2'));
    const stop = { reason: 'error', cause: 'context_full' } as const;
    crew.changeTask(codexIds.task, { state: 'stopped', next: 'lead', stop });
  };

  /** Which of the cards the menu that is open names. */
  const offered = () => {
    const menu = within(screen.getByRole('menu'));
    return [...OTHERS, ...CODEX].filter((name) =>
      menu.queryByRole('menuitem', { name: new RegExp(`^${name}`) }),
    );
  };

  it('is offered to everybody but another Codex, which is for the person to think of', async () => {
    const { user } = open({ others, prepare: stopped });
    const view = await findTask(TITLE);
    const note = await within(view).findByRole('region', { name: /^對話太長/ });
    await user.click(within(note).getByRole('button', { name: '換人' }));
    await waitFor(() => expect(offered()).toEqual(OTHERS));
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    const actions = within(view).getByRole('toolbar', { name: '任務動作' });
    await user.click(within(actions).getByRole('button', { name: '換人' }));
    await waitFor(() => expect(offered()).toEqual([...OTHERS, ...CODEX]));
  });

  it('is offered so from the list too', async () => {
    const { user } = open({ path: '/team', others, prepare: stopped });
    const rail = await findRail();
    await unfoldRail(rail, '停下了', user);
    const actions = await within(rail).findByRole('group', { name: `「${TITLE}」的動作` });
    await user.click(within(actions).getByRole('button', { name: '換人' }));
    await waitFor(() => expect(offered()).toEqual(OTHERS));
  });

  it('leads with going on where only another Codex is left to take it', async () => {
    open({
      others,
      prepare: (connection, crew) => {
        stopped(connection, crew);
        const project = crew.project(crewIds.app);
        const kept = ['駕駛員', '串接', ...CODEX];
        project.members = project.members.filter(({ name }) => kept.includes(name));
      },
    });
    const view = await findTask(TITLE);
    const note = await within(view).findByRole('region', { name: /^對話太長/ });
    await waitFor(() =>
      expect(within(note).getByRole('button', { name: '繼續' })).toBeInTheDocument(),
    );
    expect(within(note).queryByRole('button', { name: '換人' })).toBeNull();
  });
});
