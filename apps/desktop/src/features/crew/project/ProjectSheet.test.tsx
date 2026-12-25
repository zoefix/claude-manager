import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { latestMockCrew } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import { HOME } from '@/ipc/mock/fixtures';
import type { CrewProject, CrewTask, NewCrewProject, Provider } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { markIn } from '../crewTestKit';
import { crewMock, resetCrew, useSampleProject } from '../lineup/testKit';
import { NewProjectSheet } from './NewProjectSheet';
import { ProjectSheet } from './ProjectSheet';

function Live({ id, onOpenChange }: { id?: string; onOpenChange: (open: boolean) => void }) {
  const project = useSampleProject(id);
  return project ? <ProjectSheet project={project} isOpen onOpenChange={onOpenChange} /> : null;
}

async function open(id?: string, arrange?: (project: CrewProject) => void) {
  const { connection, call } = crewMock();
  const shown = latestMockCrew()?.project(id ?? crewIds.app);
  if (shown) arrange?.(shown);
  const onOpenChange = vi.fn();
  const view = renderWithProviders(<Live id={id} onOpenChange={onOpenChange} />, {
    connection,
    path: '/team',
    route: '/team',
  });
  const sheet = await screen.findByRole('dialog', { name: '專案設定' });
  const project = async () =>
    (await connection.client.call('crew.projects', null)).find(
      (each) => each.id === (id ?? crewIds.app),
    ) as CrewProject;
  return { ...view, connection, call, sheet, project, onOpenChange };
}

afterEach(() => {
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
});

const part = (name: string) => screen.getByRole('region', { name });

describe('專案設定', () => {
  it('keeps the name as it is typed, and goes by the folder when emptied', async () => {
    const view = await open();
    const name = within(view.sheet).getByRole('textbox', { name: '名稱' });
    await view.user.clear(name);
    await view.user.type(name, '管家');
    await waitFor(async () => expect((await view.project()).name).toBe('管家'));
    await view.user.clear(name);
    await view.user.tab();
    await waitFor(async () => expect((await view.project()).name).toBeUndefined());
    expect(name).toHaveAttribute('placeholder', 'claude-manager');
    view.unmount();
  });

  it('asks before landing once its switch is on', async () => {
    const view = await open();
    await view.user.click(screen.getByRole('switch', { name: '合併前問我' }));
    expect(screen.getByRole('switch', { name: '合併前問我' })).toBeChecked();
    await waitFor(async () => expect((await view.project()).askBeforeLanding).toBe(true));
    view.unmount();
  });

  it('adds, changes and removes folders, and takes a removal back', async () => {
    const view = await open();
    const site = `${HOME}/Developer/company-site`;
    vi.spyOn(view.connection.host, 'pickFolder').mockResolvedValue(site);
    await view.user.click(within(part('資料夾')).getByRole('button', { name: '加入資料夾…' }));
    await waitFor(async () => expect((await view.project()).folders).toHaveLength(2));
    await view.user.click(
      within(part('資料夾')).getByRole('button', { name: '把「company-site」設為主要' }),
    );
    await waitFor(async () => expect((await view.project()).folders[0]).toBe(site));
    await view.user.click(
      within(part('資料夾')).getByRole('button', { name: '移出「company-site」' }),
    );
    await waitFor(async () => expect((await view.project()).folders).toHaveLength(1));
    await view.user.click(await screen.findByRole('button', { name: '復原' }));
    await waitFor(async () => expect((await view.project()).folders).toHaveLength(2));
    view.unmount();
  });

  it('deletes a project after saying what stays', async () => {
    const view = await open(crewIds.site);
    await view.user.click(within(view.sheet).getByRole('button', { name: '刪除專案…' }));
    const ask = await screen.findByRole('alertdialog', { name: '刪除「company-site」？' });
    expect(ask).toHaveTextContent('分支、對話與還沒收掉的任務的 worktree 會留著，已收掉的會清掉。');
    await view.user.click(within(ask).getByRole('button', { name: '刪除' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.deleteProject', { project: crewIds.site }),
    );
    expect(await screen.findByText('已刪除「company-site」')).toBeInTheDocument();
    view.unmount();
  });
});

// The person sets how many watches each goal's pilot keeps at once.
describe('駕駛員同時等的條件', () => {
  const most = () => screen.getByRole('textbox', { name: '每個目標同時等的條件上限' });

  it('is thirty-two when the project says nothing, and steps from there', async () => {
    const view = await open();
    expect(most()).toHaveValue('32');
    const row = most().closest('[data-limit]') as HTMLElement;
    await view.user.click(within(row).getByRole('button', { name: /增加一個/ }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.updateProject', {
        project: crewIds.app,
        maxWatches: 33,
      }),
    );
    await waitFor(async () => expect((await view.project()).maxWatches).toBe(33));
    view.unmount();
  });

  it('goes no lower than eight', async () => {
    const view = await open(undefined, (project) => {
      project.maxWatches = 8;
    });
    const row = most().closest('[data-limit]') as HTMLElement;
    expect(within(row).getByRole('button', { name: /減少一個/ })).toBeDisabled();
    view.unmount();
  });
});

describe('駕駛員開的目標', () => {
  const allowed = () => screen.getByRole('switch', { name: '駕駛員可以開新目標' });
  const most = () => screen.queryByRole('textbox', { name: '最多同時開著的目標' });

  it('is on, up to twelve open goals, when the project says nothing', async () => {
    const view = await open();
    expect(allowed()).toBeChecked();
    expect(most()).toHaveValue('12');
    view.unmount();
  });

  it('steps how many goals may be open', async () => {
    const view = await open();
    const row = most()?.closest('[data-limit]') as HTMLElement;
    await view.user.click(within(row).getByRole('button', { name: /增加一個/ }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.updateProject', {
        project: crewIds.app,
        maxOpenGoals: 13,
      }),
    );
    await waitFor(async () => expect((await view.project()).maxOpenGoals).toBe(13));
    view.unmount();
  });

  it('is turned off, the number going with it, and back on as it was', async () => {
    const view = await open(undefined, (project) => {
      project.maxOpenGoals = 30;
    });
    expect(most()).toHaveValue('30');
    await view.user.click(allowed());
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.updateProject', {
        project: crewIds.app,
        leadsOpenGoals: false,
      }),
    );
    await waitFor(async () => expect((await view.project()).leadsOpenGoals).toBe(false));
    await waitFor(() => expect(most()).toBeNull());
    await view.user.click(allowed());
    await waitFor(async () => expect((await view.project()).leadsOpenGoals).toBe(true));
    expect(await screen.findByRole('textbox', { name: '最多同時開著的目標' })).toHaveValue('30');
    view.unmount();
  });

  it('shows a project whose leads open none as it is', async () => {
    const view = await open(undefined, (project) => {
      project.leadsOpenGoals = false;
    });
    expect(allowed()).not.toBeChecked();
    expect(most()).toBeNull();
    await view.user.click(screen.getByRole('button', { name: '駕駛員可以開新目標' }));
    expect(await screen.findByRole('dialog', { name: '駕駛員可以開新目標' })).toHaveTextContent(
      '每開一個，都會在「等你決定」通知你',
    );
    view.unmount();
  });
});

describe('資源名額', () => {
  it('adds one, names it once only, steps it and takes it out', async () => {
    const view = await open();
    await view.user.click(within(part('資源名額')).getByRole('button', { name: '加入名額' }));
    const names = () => within(part('資源名額')).getAllByRole('textbox', { name: '名額的名稱' });
    await waitFor(() => expect(names()).toHaveLength(2));
    const second = names()[1] as HTMLElement;
    expect(second).toHaveFocus();
    await view.user.type(second, '建置');
    expect(within(part('資源名額')).getByText('已經有了')).toBeVisible();
    await view.user.type(second, '機');
    expect(within(part('資源名額')).queryByText('已經有了')).toBeNull();
    await waitFor(async () =>
      expect((await view.project()).capacities).toEqual([
        { name: '建置', limit: 3 },
        { name: '建置機', limit: 1 },
      ]),
    );
    const steps = within(part('資源名額')).getAllByRole('button', { name: /增加一個/ });
    await view.user.click(steps[1] as HTMLElement);
    await waitFor(async () =>
      expect((await view.project()).capacities[1]).toEqual({ name: '建置機', limit: 2 }),
    );
    await view.user.click(within(part('資源名額')).getByRole('button', { name: '移除「建置」' }));
    await waitFor(async () =>
      expect((await view.project()).capacities).toEqual([{ name: '建置機', limit: 2 }]),
    );
    view.unmount();
  });
});

describe('手冊', () => {
  const area = () => screen.findByRole('textbox', { name: '手冊' });

  it('keeps itself as it is typed', async () => {
    const view = await open();
    await waitFor(async () => expect(await area()).toBeEnabled());
    await view.user.type(await area(), '先讀 docs');
    await waitFor(
      () =>
        expect(view.call).toHaveBeenCalledWith('crew.setHandbook', {
          project: crewIds.app,
          text: '先讀 docs',
        }),
      { timeout: 3000 },
    );
    expect(await screen.findByRole('img', { name: '已存好' })).toBeInTheDocument();
    view.unmount();
  });

  it('never keeps a line that looks like a secret, and shows which', async () => {
    const view = await open();
    await waitFor(async () => expect(await area()).toBeEnabled());
    await view.user.click(await area());
    await view.user.paste('慣例\npassword: hunter2');
    expect(await screen.findByText('第 2 行看起來像密碼或金鑰，沒有存下')).toBeVisible();
    await view.user.tab();
    expect(view.call.mock.calls.some(([method]) => method === 'crew.setHandbook')).toBe(false);
    view.unmount();
  });

  it('offers what 駕駛員 wrote meanwhile instead of writing over it', async () => {
    const view = await open();
    await waitFor(async () => expect(await area()).toBeEnabled());
    await view.user.type(await area(), '我');
    await view.connection.client.call('crew.setHandbook', {
      project: crewIds.app,
      text: '駕駛員寫的',
    });
    expect(await screen.findByText('駕駛員剛改過手冊')).toBeVisible();
    await view.user.click(screen.getByRole('button', { name: '用它的' }));
    expect(await area()).toHaveValue('駕駛員寫的');
    view.unmount();
  });

  it('goes back to the person’s words after 駕駛員 changed them', async () => {
    const view = await open();
    await waitFor(async () => expect(await area()).toBeEnabled());
    act(() =>
      latestMockCrew()?.runtime.emit({
        event: 'crew.handbook',
        data: { project: crewIds.app, text: '駕駛員寫的', by: 'lead', before: '我寫的' },
      }),
    );
    expect(await screen.findByText('駕駛員改過這份手冊')).toBeVisible();
    await view.user.click(screen.getByRole('button', { name: '回到我的版本' }));
    await waitFor(async () => expect(await area()).toHaveValue('我寫的'));
    expect(screen.queryByText('駕駛員改過這份手冊')).toBeNull();
    view.unmount();
  });
});

describe('本機 agent', () => {
  it('opens the agent’s settings, without the old 同時執行', async () => {
    const view = await open();
    const agents = await screen.findByRole('region', { name: '本機 agent' });
    await view.user.click(await within(agents).findByRole('button', { name: '編輯「Codex」' }));
    const sheet = await screen.findByRole('dialog', { name: '編輯「Codex」' });
    expect(within(sheet).queryByText('同時執行')).toBeNull();
    const name = within(sheet).getByRole('textbox', { name: '名稱' });
    await view.user.clear(name);
    await view.user.type(name, 'Codex 主力');
    await view.user.click(within(sheet).getByRole('button', { name: '儲存' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith(
        'team.updateAgent',
        expect.objectContaining({ agent: 'a1cx', name: 'Codex 主力' }),
      ),
    );
    view.unmount();
  });

  it('checks one that cannot run, and removes one once confirmed', async () => {
    const view = await open();
    const agents = await screen.findByRole('region', { name: '本機 agent' });
    await view.user.click(await within(agents).findByRole('button', { name: '重新檢查' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('team.checkAgent', { agent: 'a2cl' }),
    );
    await view.user.click(within(agents).getByRole('button', { name: '移除「Goose」' }));
    const ask = await screen.findByRole('alertdialog', { name: '移除「Goose」？' });
    await view.user.click(within(ask).getByRole('button', { name: '移除' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('team.removeAgent', { agent: 'a4gs' }),
    );
    await waitFor(() => expect(within(agents).queryByText('Goose')).toBeNull());
    view.unmount();
  });
});

describe('新專案', () => {
  it('needs a folder and an account to lead, nothing else', async () => {
    const { connection, call } = crewMock();
    const folder = `${HOME}/Developer/claude-manager`;
    vi.spyOn(connection.host, 'pickFolder').mockResolvedValue(folder);
    const onCreated = vi.fn<(project: CrewProject) => void>();
    const view = renderWithProviders(
      <NewProjectSheet isOpen onOpenChange={() => {}} onCreated={onCreated} />,
      { connection, path: '/team', route: '/team' },
    );
    const sheet = await screen.findByRole('dialog', { name: '新專案' });
    expect(within(sheet).getByRole('button', { name: '建立' })).toBeDisabled();
    await view.user.click(within(sheet).getByRole('button', { name: '選擇資料夾…' }));
    await view.user.click(await within(sheet).findByRole('radio', { name: /Research/ }));
    await view.user.click(within(sheet).getByRole('button', { name: '建立' }));
    await waitFor(() => expect(onCreated).toHaveBeenCalled());
    const [, params] = call.mock.calls.find(([method]) => method === 'crew.createProject') ?? [];
    expect(params).toEqual({ folders: [folder], lead: expect.any(String) });
    expect(onCreated.mock.lastCall?.[0].members[0]).toMatchObject({
      isLead: true,
      workerName: 'Research',
    });
    view.unmount();
  });

  it.each<[Provider, string, Partial<NewCrewProject>]>([
    ['claude', 'Personal · Claude', {}],
    ['codex', 'Personal · Codex', { leadProvider: 'codex' }],
  ])('is led by whichever of an account’s two is chosen: %s', async (provider, name, asked) => {
    const { connection, call } = crewMock();
    connection.scenarios.codex.play(2, 'signedIn');
    const folder = `${HOME}/Developer/claude-manager`;
    vi.spyOn(connection.host, 'pickFolder').mockResolvedValue(folder);
    const onCreated = vi.fn<(project: CrewProject) => void>();
    const view = renderWithProviders(
      <NewProjectSheet isOpen onOpenChange={() => {}} onCreated={onCreated} />,
      { connection, path: '/team', route: '/team' },
    );
    const sheet = within(await screen.findByRole('dialog', { name: '新專案' }));
    await view.user.click(sheet.getByRole('button', { name: '選擇資料夾…' }));
    const lead = await sheet.findByRole('radio', { name: new RegExp(`^${name}`) });
    // Research has Claude alone, which its name says nothing of.
    const other = sheet.getByRole('radio', { name: /^Research，Claude/ });
    const markOf = (radio: HTMLElement) => markIn(radio.closest('label'));
    expect([lead, other].map(markOf)).toEqual([provider, 'claude']);
    await view.user.click(lead);
    await view.user.click(sheet.getByRole('button', { name: '建立' }));
    await waitFor(() => expect(onCreated).toHaveBeenCalled());
    const [, params] = call.mock.calls.find(([method]) => method === 'crew.createProject') ?? [];
    expect(params).toEqual({ folders: [folder], lead: ids.personal, ...asked });
    expect(onCreated.mock.lastCall?.[0].members[0]).toMatchObject({
      isLead: true,
      workerName: name,
    });
    view.unmount();
  });

  it('says what old tasks left, and cleans it up only once the person says so', async () => {
    const { connection } = crewMock();
    const crew = latestMockCrew();
    crew?.leaveOld(crewIds.app, 3);
    const view = renderWithProviders(<Live onOpenChange={() => {}} />, {
      connection,
      path: '/team',
      route: '/team',
    });
    const sheet = await screen.findByRole('dialog', { name: '專案設定' });
    expect(await within(sheet).findByText('3 個舊任務還留著工作資料夾')).toBeInTheDocument();
    const look = within(sheet).getByRole('button', { name: '查看' });
    act(() => look.focus());
    await view.user.keyboard('{Enter}');
    const list = await screen.findByRole('dialog', { name: '舊任務的工作資料夾' });
    expect(list).toHaveTextContent('資料庫、編譯產物等');
    const rows = within(list).getAllByRole('listitem');
    expect(rows).toHaveLength(3);
    expect(rows[1]).toHaveTextContent('cm-lucky-told1');
    expect(rows[1]).toHaveTextContent('還留著：new files that look like secrets (.env)');
    expect(crew?.oldWorktrees(crewIds.app).isAgreed).toBe(false);
    await view.user.click(within(list).getByRole('button', { name: '清理' }));
    await within(list).findByText(/還有 3 個，在背景一個一個清理/);
    expect(crew?.oldWorktrees(crewIds.app).isAgreed).toBe(true);
    expect(within(list).queryByRole('button', { name: '清理' })).toBeNull();

    // One could not go; asked again, it is tried again.
    crew?.leaveOld(crewIds.app, 2);
    const old = crew?.oldWorktrees(crewIds.app);
    if (old) old.isAgreed = true;
    const closed = crew?.tasks.find((task) => task.state === 'closed') as CrewTask;
    act(() => crew?.runtime.emit({ event: 'crew.task', data: { ...closed, id: 'told0' } }));
    await within(list).findByText(/還有 2 個/);
    await view.user.click(within(list).getByRole('button', { name: '再試一次' }));
    await waitFor(() => expect(old?.tasks.some((task) => task.kept)).toBe(false));
    view.unmount();
  });
});

describe('消息匯總間隔', () => {
  const minutes = () => screen.getByRole('textbox', { name: '消息匯總間隔（分鐘）' });

  it('is five minutes, questions at two, when the project says nothing', async () => {
    const view = await open();
    expect(minutes()).toHaveValue('5');
    expect(
      screen.getByText('急事立刻送，提問每 2 分鐘、其他每 5 分鐘最多一則'),
    ).toBeInTheDocument();
    view.unmount();
  });

  it('steps down to telling each piece of news as it comes', async () => {
    const view = await open(undefined, (project) => {
      project.newsMinutes = 1;
    });
    expect(screen.getByText('急事立刻送，其他每 1 分鐘最多一則')).toBeInTheDocument();
    await view.user.click(screen.getByRole('button', { name: '少 1 分鐘' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.updateProject', {
        project: crewIds.app,
        newsMinutes: 0,
      }),
    );
    await waitFor(async () => expect((await view.project()).newsMinutes).toBe(0));
    expect(await screen.findByText('每則消息一到就送給駕駛員')).toBeInTheDocument();
    expect(minutes()).toHaveValue('0');
    expect(screen.getByRole('button', { name: '少 1 分鐘' })).toBeDisabled();
    view.unmount();
  });
});
