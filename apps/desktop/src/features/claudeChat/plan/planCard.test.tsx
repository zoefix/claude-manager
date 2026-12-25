// A plan the person is asked about, with either agent: the modes its card names for the work after
// it, what sending it back takes, and what stays in the conversation once it was answered.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { CardAnswer, PermissionModeId, ViewerKind } from '@/gen/proto';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from '../ChatView';
import { type AgentTab, closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { iso, START_MS } from '../viewer/fixtures/daemonLog';
import { noticeBody, userBody } from '../viewer/fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const PLAN = '1. Read it\n2. Change it';
/** The modes each one's card names. */
const THEN: Record<Provider, PermissionModeId[]> = {
  claude: ['auto', 'acceptEdits', 'default'],
  codex: ['acceptEdits', 'default'],
};
const AGENTS = [
  { provider: 'claude', name: 'Claude' },
  { provider: 'codex', name: 'Codex' },
] as const satisfies readonly { provider: Provider; name: string }[];

afterEach(closeAgentTabs);

const button = (name: string | RegExp) => screen.getByRole('button', { name });
const answers = (tab: AgentTab) => tab.sent().map(({ answer }) => answer);
const planAsk = (provider: Provider) => {
  const then = THEN[provider];
  return { kind: 'planReview' as const, plan: PLAN, then };
};

/** A conversation that plans, from `before` on, and waits for the person's word on its plan. */
async function waits(provider: Provider, before: PermissionModeId = 'default') {
  const tab = await openAgentTab(provider);
  tab.says((log) => {
    log.setControls({ mode: before });
    log.setControls({ mode: 'plan' });
    log.add('p1', userBody('plan it'));
    log.add('plan', { kind: 'card', ask: planAsk(provider), state: { state: 'pending' } });
  });
  const { user } = renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
  await screen.findByText('Change it');
  return { tab, user };
}

/** What the daemon makes of the card once it was answered. */
function settles(tab: AgentTab, provider: Provider, answer: CardAnswer, by: ViewerKind): void {
  const state = { state: 'answered' as const, answer, by, at: iso(START_MS) };
  tab.says((log) => {
    log.change('plan', () => ({ kind: 'card', ask: planAsk(provider), state }));
    log.add('e1', { kind: 'turnEnd', reason: 'done', files: [], durationMs: 1000 });
  });
}

const approved = (then: PermissionModeId): CardAnswer => {
  const decision = { kind: 'approve' as const, then };
  return { kind: 'plan', decision };
};

describe.each(AGENTS)('a plan of $name’s', ({ provider, name }) => {
  const isClaude = provider === 'claude';

  it('goes on in one of the modes its card names, each with what the agent does in it', async () => {
    const { tab, user } = await waits(provider);
    expect(screen.getByRole('heading', { name: `${name} 想照這個計畫開始` })).toBeVisible();
    await user.click(button('核准後使用的模式 手動核准'));
    const rows = within(await screen.findByRole('menu')).getAllByRole('menuitemradio');
    expect(rows.map((row) => row.textContent)).toEqual(
      isClaude
        ? [
            expect.stringMatching(/^自動由分類器/),
            expect.stringMatching(/^自動接受編輯檔案編輯直接套用/),
            expect.stringMatching(/^手動核准每次編輯/),
          ]
        : [
            expect.stringMatching(/^自動接受編輯直接修改專案裡的檔案/),
            expect.stringMatching(/^手動核准可以直接查看檔案/),
          ],
    );
    await user.click(screen.getByRole('menuitemradio', { name: /^自動接受編輯/ }));
    await user.click(button(/^開始執行/));
    expect(answers(tab)).toEqual([approved('acceptEdits')]);
  });

  it.each<[PermissionModeId, string]>([
    ['acceptEdits', '自動接受編輯'],
    ['default', '手動核准'],
    ['bypass', '自動接受編輯'],
  ])('after %s goes on, unless told otherwise, in %s', async (before, mode) => {
    await waits(provider, before);
    expect(button(`核准後使用的模式 ${mode}`)).toBeVisible();
  });

  it('is sent back with what to change', async () => {
    const { tab, user } = await waits(provider);
    await user.click(button('繼續規劃並說明'));
    const field = screen.getByRole('textbox', { name: `告訴 ${name} 要改什麼` });
    await waitFor(() => expect(field).toHaveFocus());
    await user.type(field, 'split step 2 {Enter}');
    expect(answers(tab)).toEqual([
      { kind: 'plan', decision: { kind: 'keepPlanning', note: 'split step 2' } },
    ]);
  });

  it('stays, once it was approved, with the mode it went on in', async () => {
    const { tab } = await waits(provider);
    settles(tab, provider, approved('acceptEdits'), 'desktop');
    expect(await screen.findByText('計畫 · 已核准 · 之後用「自動接受編輯」')).toBeVisible();
    expect(screen.queryByText('Change it')).toBeNull();
  });
});

describe('a plan of Codex’s, which waits for nobody', () => {
  const GO_AHEAD = noticeBody('codex_plan_go_ahead');
  const SAID = '計畫已核准，開始執行。';

  it('is put away without a word, as Codex would do nothing with it', async () => {
    const { tab, user } = await waits('codex');
    expect(screen.queryByRole('button', { name: '繼續規劃' })).toBeNull();
    await user.click(button('先不執行'));
    expect(answers(tab)).toEqual([{ kind: 'plan', decision: { kind: 'keepPlanning', note: '' } }]);
    // It stands in the conversation again as it was said.
    tab.says((log) =>
      log.change('plan', () => ({ kind: 'assistant', text: PLAN, isStreaming: false })),
    );
    await waitFor(() => expect(screen.queryByRole('heading', { name: /想照這個計畫/ })).toBeNull());
    expect(screen.getByText('Change it')).toBeVisible();
  });

  it('is not sent back before there is something to change', async () => {
    const { tab, user } = await waits('codex');
    await user.click(button('繼續規劃並說明'));
    const field = screen.getByRole('textbox', { name: '告訴 Codex 要改什麼' });
    expect(field).toHaveAttribute('placeholder', '例如：把第 2 步拆小一點');
    expect(button('繼續規劃')).toBeDisabled();
    await user.type(field, '  {Enter}');
    expect(answers(tab)).toEqual([]);
    await user.type(field, 'test first');
    await user.click(button('繼續規劃'));
    expect(answers(tab)).toEqual([
      { kind: 'plan', decision: { kind: 'keepPlanning', note: 'test first' } },
    ]);
  });

  it('says once that it was approved', async () => {
    const { tab } = await waits('codex');
    settles(tab, 'codex', approved('default'), 'desktop');
    tab.says((log) => {
      log.add('yes', GO_AHEAD, '照这份计划做');
      log.add('a1', { kind: 'assistant', text: 'On it.', isStreaming: false });
    });
    expect(await screen.findByText('On it.')).toBeVisible();
    expect(screen.getByText('計畫 · 已核准 · 之後用「手動核准」')).toBeVisible();
    expect(screen.queryByText(SAID)).toBeNull();
  });

  it('names no mode where it was approved in another app', async () => {
    const { tab } = await waits('codex');
    settles(tab, 'codex', approved('unknown'), 'unknown');
    expect(await screen.findByText('計畫 · 已核准')).toBeVisible();
  });

  it('is said to be approved where only its words are left', async () => {
    const tab = await openAgentTab('codex');
    tab.says((log) => {
      log.add('plan', { kind: 'assistant', text: PLAN, isStreaming: false });
      log.add('e1', { kind: 'turnEnd', reason: 'done', files: [], durationMs: 1000 });
      log.add('yes', GO_AHEAD, '照这份计划做');
    });
    renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
    expect(await screen.findByText(SAID)).toBeVisible();
    expect(screen.queryByText('照这份计划做')).toBeNull();
  });
});

it('sent back without a word, one of Claude’s is planned further', async () => {
  const { tab, user } = await waits('claude');
  await user.click(button('繼續規劃並說明'));
  await user.type(screen.getByRole('textbox', { name: '告訴 Claude 要改什麼' }), '{Enter}');
  expect(answers(tab)).toEqual([{ kind: 'plan', decision: { kind: 'keepPlanning', note: '' } }]);
});
