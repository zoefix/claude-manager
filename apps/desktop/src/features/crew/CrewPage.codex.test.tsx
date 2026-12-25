// The accounts' Codex on the 協作 page: whose agent each member is, by project, and a goal that a
// Codex leads (docs/codex.md).
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { forgetDraft } from '@/features/claudeChat/draft/draftStore';
import type { MockConnection } from '@/ipc/mock';
import { goalIds, type MockCrew } from '@/ipc/mock/crew';
import { codexIds } from '@/ipc/mock/crew/codex';
import { leadChatsOf } from '@/ipc/mock/crew/leadChats';
import { crewIds } from '@/ipc/mock/crew/samples';
import type { Provider } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { CrewPage } from './CrewPage';
import { showPane } from './chat/chatPane';
import { clearSaid } from './chat/outbox';
import { leadChatKey } from './chat/watchedChat';
import { crewMock, findLead, findRail, markIn, rowOf } from './crewTestKit';
import { cardLabel, findCard } from './lineup/testKit';

const CHAT = leadChatKey(goalIds.signIn);
const SESSION = '0192f7a0-0008-7000-8000-00000000c0de';

let dispose = () => {};

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  clearSaid(goalIds.signIn);
  forgetDraft(CHAT);
  act(() => showPane(CHAT, 'chat'));
  dispose();
  dispose = () => {};
});

type Prepare = (connection: MockConnection, crew: MockCrew) => void;

function open(path: string, prepare?: Prepare) {
  const { connection, crew } = crewMock();
  prepare?.(connection, crew);
  const call = vi.spyOn(connection.client, 'call');
  const view = renderWithProviders(<CrewPage />, { path, route: '/team', connection });
  dispose = view.unmount;
  return { ...view, call };
}

/** Personal has Codex beside its Claude. */
const hasCodex: Prepare = ({ scenarios }) => scenarios.codex.play(2, 'signedIn');

/** And that has a card in the first project, 「串接」, with a task at work. */
const hasCard: Prepare = (connection, crew) => {
  hasCodex(connection, crew);
  crew.showCodex('working');
};

/** The project's cards by name, each with what its face says. */
const cards = () =>
  [...document.querySelectorAll('[data-card]')].map((card) => [
    card.querySelector('button')?.getAttribute('aria-label')?.split('，')[0],
    markIn(card),
  ]);

describe('whose agent each member is', () => {
  it('shows on the face of every account where the project has several', async () => {
    open('/team?tab=lineup', hasCard);
    await findCard('串接');
    expect(cards()).toEqual([
      ['駕駛員', 'claude'],
      ['備援駕駛員', 'claude'],
      // This computer's own programs, its Codex among them, are no account's.
      ['後端', null],
      ['前端', 'claude'],
      ['介面設計', 'claude'],
      ['測試', null],
      ['調研', null],
      ['文件', null],
      ['串接', 'codex'],
    ]);
  });

  it.each<[string, string, Prepare | undefined]>([
    ['an account’s Codex has no card in it', '由 Personal · Claude 做', hasCodex],
    ['no account has Codex', '由 Personal 做', undefined],
  ])('shows nowhere in a project where %s', async (_, done, prepare) => {
    open('/team?tab=lineup', prepare);
    await findCard('前端');
    await waitFor(() => expect(cardLabel('前端')).toContain(done));
    expect(cards().map(([, mark]) => mark)).toEqual(Array(8).fill(null));
  });

  it('is each project’s own to show, whatever another has', async () => {
    open(`/team?project=${crewIds.site}&tab=lineup`, hasCard);
    await findCard('駕駛員');
    expect(cards()).toEqual([['駕駛員', null]]);
  });

  it.each<[string, Prepare, Record<string, Provider | null>]>([
    ['has several', hasCard, { t00002: 'claude', t00003: null, [codexIds.task]: 'codex' }],
    ['has Claude alone', hasCodex, { t00002: null, t00003: null }],
  ])('shows on its goals and tasks alike, where it %s', async (_, prepare, marks) => {
    open(`/team?goal=${goalIds.signIn}`, prepare);
    const rail = await findRail();
    await waitFor(() => expect(rowOf(rail, 't00002')).not.toBeNull());
    for (const [id, mark] of Object.entries(marks)) {
      expect(rowOf(rail, id)).not.toBeNull();
      expect(markIn(rowOf(rail, id))).toBe(mark);
    }
    const goals = within(screen.getByRole('navigation', { name: '目標' }));
    expect(markIn(goals.getByRole('button', { name: /桌面版捲動卡頓/ }))).toBe(marks.t00002);
  });
});

/** Personal's Codex leads the goal, in a conversation of its own. */
const codexLeads: Prepare = (connection, crew) => {
  hasCodex(connection, crew);
  leadChatsOf(crew.runtime).put(SESSION, [], undefined, 'codex');
  crew.changeGoal(goalIds.signIn, {
    lead: { worker: { codex: ids.personal }, name: 'Personal · Codex' },
    session: SESSION,
    chat: { instance: ids.personal, session: SESSION },
  });
};

async function openLead() {
  const { call, user } = open(`/team?goal=${goalIds.signIn}`, codexLeads);
  const lead = await findLead();
  const box = await within(lead).findByRole('textbox', { name: /^跟駕駛員說話/ });
  const sent = (method: string) =>
    call.mock.calls.filter(([name]) => name === method).map(([, params]) => params);
  return { user, lead, box, sent };
}

describe('a goal that an account’s Codex leads', () => {
  it('is its conversation alone, though a terminal showed there before', async () => {
    // While somebody led it who has one.
    showPane(CHAT, 'terminal');
    const { lead, box } = await openLead();
    expect(within(lead).queryByRole('radio', { name: '終端機' })).toBeNull();
    expect(within(lead).queryByRole('region', { name: /終端機$/ })).toBeNull();
    expect(box.closest('[inert]')).toBeNull();
  });

  it('hears what is no command of its own as any other words', async () => {
    const { user, lead, box, sent } = await openLead();
    await user.type(box, '/clear{Enter}');
    const talk = within(await within(lead).findByRole('log'));
    expect(await talk.findByText('/clear')).toBeInTheDocument();
    expect(sent('crew.sendGoal')).toMatchObject([{ goal: goalIds.signIn, text: '/clear' }]);
    expect(sent('chat.command')).toEqual([]);
    expect(box).toHaveValue('');
  });

  it.each(['/compact', '/review the last change'])(
    'is given its own commands in its conversation, not by the goal: %s',
    async (command) => {
      const { user, box, sent } = await openLead();
      await waitFor(() => expect(useChatStore.getState().chats[CHAT]?.phase).toBe('active'));
      await user.type(box, `${command}{Enter}`);
      await waitFor(() =>
        expect(sent('chat.command')).toMatchObject([
          { chat: { session: SESSION }, action: { kind: 'send', text: command } },
        ]),
      );
      expect(sent('crew.sendGoal')).toEqual([]);
      expect(box).toHaveValue('');
    },
  );

  it('may begin with what its conversation would take for a command', async () => {
    const { call, user } = open('/team?goal=new', (connection, crew) => {
      hasCodex(connection, crew);
      const lead = crew.project(crewIds.app).members.find((member) => member.isLead);
      if (lead) lead.worker = { codex: ids.personal };
    });
    const box = await screen.findByRole('textbox', { name: '跟駕駛員說新目標' });
    await user.type(box, '/review the last change{Enter}');
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith(
        'crew.startGoal',
        expect.objectContaining({ text: '/review the last change' }),
      ),
    );
    await waitFor(() => expect(box).not.toBeInTheDocument());
  });

  it('is given pictures as Claude is', async () => {
    URL.createObjectURL = vi.fn(() => 'blob:preview');
    URL.revokeObjectURL = vi.fn();
    const { user, lead, box, sent } = await openLead();
    const picture = new File([Uint8Array.of(137, 80, 78, 71)], 'a.png', { type: 'image/png' });
    fireEvent.paste(box, { clipboardData: { files: [picture] } });
    await within(lead).findByRole('img', { name: '相片預覽' });
    await user.type(box, '像這樣{Enter}');
    await waitFor(() =>
      expect(sent('crew.sendGoal')).toMatchObject([
        { goal: goalIds.signIn, text: '像這樣', images: [expect.any(String)] },
      ]),
    );
  });
});
