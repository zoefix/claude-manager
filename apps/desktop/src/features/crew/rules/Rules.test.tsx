// A goal's 免問規則 (docs/crew.md〈指令核准〉): proposed by 駕駛員 on a card of the tray, in force
// only once the person confirms it, and listed with what they let through on the goal's sheet.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { goalIds } from '@/ipc/mock/crew';
import { FOLDER } from '@/ipc/mock/crew/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from '../CrewPage';
import { crewMock, findLead, findRail } from '../crewTestKit';
import { resetReplies } from '../rail/inbox/useReplies';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  resetReplies();
  dispose?.();
  dispose = null;
});

const PROPOSED = 'r2b3c4d5e6f70';
const ACTIVE = 'r1a2b3c4d5e6f';

/** The showcase, whose goal 登入頁改版並補測試 has a rule in force and one proposed. */
function open() {
  const { connection, crew } = crewMock();
  crew.showOps();
  dispose = connection.dispose;
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(<CrewPage />, {
    path: `/team?goal=${goalIds.signIn}`,
    route: '/team',
    connection,
  });
  return { ...rendered, crew, call };
}

const ruleCard = async () =>
  within(await findRail()).findByRole('article', { name: '免問規則：登入頁改版並補測試' });

const ruleOf = (crew: ReturnType<typeof open>['crew'], id: string) =>
  crew.goal(goalIds.signIn).rules?.find((rule) => rule.id === id);

describe('a rule 駕駛員 proposes', () => {
  it('says why, what it lets through, and is in force once the person confirms it', async () => {
    const { user, call, crew } = open();
    const card = await ruleCard();
    expect(card).toHaveTextContent('前端要對照設計稿，只會讀，不會改。');
    expect(card).toHaveTextContent('讀取資料夾');
    expect(card).toHaveTextContent(`${FOLDER}/design`);
    expect(card).toHaveTextContent(
      '涵蓋用只讀的程式讀取這個資料夾的檔案，或把它們複製到任務自己的資料夾。確認後，這個目標的成員跑它涵蓋的指令不必再問，可以隨時撤銷。',
    );
    expect(ruleOf(crew, PROPOSED)?.state).toBe('proposed');

    await user.click(
      within(card).getByRole('button', { name: `確認生效：讀取資料夾 ${FOLDER}/design` }),
    );
    expect(call).toHaveBeenCalledWith('crew.decideRule', {
      goal: goalIds.signIn,
      rule: PROPOSED,
      decision: 'confirm',
    });
    await waitFor(() =>
      expect(screen.queryByRole('article', { name: '免問規則：登入頁改版並補測試' })).toBeNull(),
    );
    expect(ruleOf(crew, PROPOSED)?.state).toBe('active');
  });

  it('is gone once the person declines it', async () => {
    const { user, call, crew } = open();
    const card = await ruleCard();
    await user.click(
      within(card).getByRole('button', { name: `不採用：讀取資料夾 ${FOLDER}/design` }),
    );
    expect(call).toHaveBeenCalledWith('crew.decideRule', {
      goal: goalIds.signIn,
      rule: PROPOSED,
      decision: 'decline',
    });
    await waitFor(() => expect(ruleOf(crew, PROPOSED)).toBeUndefined());
    expect(ruleOf(crew, ACTIVE)?.state).toBe('active');
  });

  it('says so when it was decided elsewhere meanwhile', async () => {
    const { user, crew } = open();
    const card = await ruleCard();
    const rule = ruleOf(crew, PROPOSED);
    if (rule) rule.state = 'active';
    await user.click(within(card).getByRole('button', { name: /^確認生效：/ }));
    expect(await screen.findByText('現在不能這樣做')).toBeInTheDocument();
  });
});

describe('the goal’s rules', () => {
  async function showRules(view: ReturnType<typeof open>) {
    const lead = await findLead();
    await view.user.click(within(lead).getByRole('button', { name: '目標選項' }));
    await view.user.click(await screen.findByRole('menuitem', { name: '免問規則（1 條生效中）' }));
    return screen.findByRole('dialog', { name: '免問規則' });
  }

  it('lists those proposed and in force, and what they let through', async () => {
    const view = open();
    const sheet = await showRules(view);
    const proposed = within(sheet).getByRole('region', { name: /^等你確認/ });
    expect(proposed).toHaveTextContent(`${FOLDER}/design`);
    expect(proposed).toHaveTextContent('駕駛員的理由前端要對照設計稿，只會讀，不會改。');
    expect(within(proposed).getByRole('button', { name: /^確認生效：/ })).toBeInTheDocument();

    const active = within(sheet).getByRole('region', { name: /^生效中/ });
    expect(active).toHaveTextContent('指令開頭');
    expect(active).toHaveTextContent('pnpm --filter desktop vitest run');
    expect(active).toHaveTextContent('放行了 3 次');
    expect(active).toHaveTextContent(/最近一次 /);

    const hits = within(sheet).getByRole('region', { name: '最近直接放行的指令' });
    const rows = await within(hits).findAllByRole('listitem');
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringMatching(
        /^pnpm --filter desktop vitest run src\/features\/auth\/SignIn\.test\.tsx登入頁表單樣式/,
      ),
      expect.stringMatching(
        /^pnpm --filter desktop vitest run src\/auth\/limit\.test\.ts登入狀態與權杖更新/,
      ),
      expect.stringMatching(/^pnpm --filter desktop vitest run src\/features\/auth登入頁表單樣式/),
    ]);
    expect(view.call).toHaveBeenCalledWith('crew.ruleHits', { goal: goalIds.signIn });
  });

  it('revokes one in force only after a second look', async () => {
    const view = open();
    const sheet = await showRules(view);
    const active = within(sheet).getByRole('region', { name: /^生效中/ });
    await view.user.click(
      within(active).getByRole('button', {
        name: '撤銷：指令開頭 pnpm --filter desktop vitest run',
      }),
    );
    const ask = await screen.findByRole('alertdialog', { name: '撤銷這條免問規則？' });
    expect(ask).toHaveTextContent('撤銷後，它涵蓋的指令會重新問你；已經放行的不受影響。');
    expect(view.call).not.toHaveBeenCalledWith('crew.decideRule', expect.anything());
    await view.user.click(within(ask).getByRole('button', { name: '撤銷' }));
    expect(view.call).toHaveBeenCalledWith('crew.decideRule', {
      goal: goalIds.signIn,
      rule: ACTIVE,
      decision: 'revoke',
    });
    expect(await screen.findByText('已撤銷，它涵蓋的指令會重新問你')).toBeInTheDocument();
    await waitFor(() =>
      expect(within(sheet).queryByRole('region', { name: /^生效中/ })).toBeNull(),
    );
    expect(ruleOf(view.crew, ACTIVE)).toBeUndefined();
  });
});
