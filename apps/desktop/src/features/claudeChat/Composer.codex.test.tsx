// The message box of a conversation with Codex: which commands it offers, which of them the app
// answers itself, that everything else begun with a slash goes as words, and what is typed while
// it works, which can wait, go in beside its work or stop it.
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DesktopSlashCommand, QueuedMessage } from '@/gen/proto';
import type { Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { Composer } from './Composer';
import { type AgentTab, closeAgentTabs, FOLDER, openAgentTab } from './viewer/agentTabKit';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const OWN: DesktopSlashCommand[] = [
  { name: 'compact', description: '' },
  { name: 'review', description: '' },
];
const SKILLS: DesktopSlashCommand[] = [
  { name: 'changelog', description: 'Writes the entry for what changed', isSkill: true },
  { name: 'tidy', description: 'Tidies up', isSkill: true },
];

let tab: AgentTab;

const field = () => screen.getByRole<HTMLTextAreaElement>('textbox', { hidden: true });
const type = (value: string) => fireEvent.change(field(), { target: { value } });
const press = (key: string, held = {}) => fireEvent.keyDown(field(), { key, ...held });
const rows = () => screen.queryAllByRole('option').map((row) => row.firstElementChild?.textContent);
const sends = () => tab.sent().filter(({ kind }) => kind === 'send');
const texts = () => sends().map(({ text }) => text);
const TELL = '現在就告訴它';
const tellButton = () => screen.queryByRole('button', { name: TELL });
/** A turn runs, and `queue` waits for its end. */
const works = (...queue: QueuedMessage[]) =>
  tab.says((log) => {
    log.setStatus({ state: 'replying', turnStartedAt: '2026-12-24T07:00:00Z' });
    log.setQueue(queue);
  });
const waits = (text: string, stage?: 'handed'): QueuedMessage => ({
  id: `id-${text}`,
  key: `key-${text}`,
  text,
  images: [],
  isFailed: false,
  ...(stage ? { stage } : {}),
});

async function box(provider: Provider = 'codex', commands = [...OWN, ...SKILLS]) {
  tab = await openAgentTab(provider);
  tab.shows({ commands });
  const view = renderWithProviders(<Composer tabId={tab.id} />);
  await screen.findByRole('textbox');
  return view;
}

beforeEach(() => toastQueue.clear());
afterEach(closeAgentTabs);

describe('the commands offered', () => {
  it('has the app’s own, then the skills, which it tells apart', async () => {
    await box();
    type('/');
    expect(rows()).toEqual([
      '/model',
      '/review',
      '/review branch',
      '/review commit',
      '/new',
      '/compact',
      '/skills',
      '/mcp',
      '/usage',
      '/changelog',
      '/tidy',
    ]);
    const [, , , , , , , , , skill] = screen.getAllByRole('option');
    expect(skill).toHaveTextContent('技能');
    expect(screen.getAllByText('技能')).toHaveLength(SKILLS.length);
  });

  it('opens from the ＋ menu too', async () => {
    const { user } = await box();
    await user.click(screen.getByRole('button', { name: '新增內容' }));
    await user.click(await screen.findByRole('menuitem', { name: /指令/ }));
    await waitFor(() => expect(field()).toHaveValue('/'));
    expect(rows()[0]).toBe('/model');
  });

  it.each(['/compact', '/review', '/review the last change', '/changelog for the next version'])(
    'gives %s to the daemon as a message',
    async (typed) => {
      await box();
      type(typed);
      press('Enter');
      await waitFor(() => expect(texts()).toEqual([typed]));
      expect(field()).toHaveValue('');
    },
  );

  it.each(['/clear', '/model gpt-lab', '/usage of the word', '/home/me/notes.md'])(
    'sends %s as the words it is',
    async (typed) => {
      await box();
      type(typed);
      press('Enter');
      await waitFor(() => expect(texts()).toEqual([typed]));
      expect(screen.queryByRole('dialog')).toBeNull();
      expect(screen.queryByRole('menu')).toBeNull();
    },
  );

  it('goes on after /review with what else there is to review', async () => {
    await box();
    type('/review ');
    expect(rows()).toEqual(['/review', '/review branch', '/review commit']);
    type('/review b');
    press('Enter');
    // It waits for the branch's name, and does not go without.
    expect(field()).toHaveValue('/review branch ');
    expect(field().selectionStart).toBe('/review branch '.length);
    expect(screen.getByRole('button', { name: '傳送' })).toBeDisabled();
    press('Escape');
    press('Enter');
    expect(texts()).toEqual([]);
    type('/review branch main');
    expect(rows()).toEqual([]);
    press('Enter');
    await waitFor(() => expect(texts()).toEqual(['/review branch main']));
  });
});

describe('the commands the app answers itself', () => {
  it('/model opens the menu of models', async () => {
    await box();
    type('/model');
    press('Enter');
    expect(await screen.findByRole('menu')).toHaveTextContent('GPT Lab');
    expect(field()).toHaveValue('');
    expect(texts()).toEqual([]);
  });

  it('/usage opens the usage panel, and /mcp has it list every server', async () => {
    await box();
    const server = { name: 'github', status: 'connected', source: 'user', tools: 3, error: '' };
    tab.shows({ commands: OWN, mcpServers: [server as never] });
    type('/usage');
    press('Enter');
    const usage = await screen.findByRole('dialog');
    expect(usage).toHaveTextContent('用量');
    expect(within(usage).queryByText('github')).toBeNull();
    fireEvent.keyDown(usage, { key: 'Escape' });
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    type('/mcp');
    press('Enter');
    expect(await screen.findByRole('dialog')).toHaveTextContent('github');
    expect(texts()).toEqual([]);
  });

  it('/new opens another beside it, with the same agent in the same folder', async () => {
    await box();
    type('/new');
    press('Enter');
    const { tabs, order, closeTab } = useTerminalStore.getState();
    const [first, opened = ''] = order[4] ?? [];
    expect(first).toBe(tab.id);
    expect(tabs[opened]).toMatchObject({ cwd: FOLDER, provider: 'codex', chat: true });
    expect(field()).toHaveValue('');
    expect(texts()).toEqual([]);
    act(() => closeTab(opened));
  });

  it('/skills lists the skills alone, and one picked waits for its words', async () => {
    await box();
    type('/skills');
    press('Enter');
    expect(field()).toHaveValue('/skills ');
    expect(rows()).toEqual(['/changelog', '/tidy']);
    type('/skills ti');
    expect(rows()).toEqual(['/tidy']);
    press('Enter');
    expect(field()).toHaveValue('/tidy ');
    expect(texts()).toEqual([]);
  });

  it('/skills says so where there are none', async () => {
    await box('codex', OWN);
    type('/skills');
    press('Enter');
    expect(await screen.findByText('這段對話還沒有可以用的技能')).toBeInTheDocument();
    expect(field()).toHaveValue('');
    expect(texts()).toEqual([]);
  });

  it('opens while it works, and with no room left for what waits', async () => {
    await box();
    works(...Array.from({ length: 20 }, (_, index) => waits(`${index}`)));
    type('/usage');
    expect(screen.getByRole('button', { name: '排入等待' })).toBeEnabled();
    press('Enter');
    expect(await screen.findByRole('dialog')).toHaveTextContent('用量');
    expect(texts()).toEqual([]);
  });
});

describe('what is typed while it works', () => {
  it('waits on Enter, goes in on ⌥↩ or with its button, and stops it on ⌘↩', async () => {
    const { user } = await box();
    works();
    expect(tellButton()).toBeNull();
    type('one');
    press('Enter');
    await waitFor(() => expect(sends().at(-1)).toMatchObject({ text: 'one', when: 'queue' }));
    await waitFor(() => expect(field()).toHaveValue(''));
    type('two');
    press('Enter', { altKey: true });
    await waitFor(() => expect(sends().at(-1)).toMatchObject({ text: 'two', when: 'nextStep' }));
    await waitFor(() => expect(field()).toHaveValue(''));
    type('three');
    await user.click(tellButton() as HTMLElement);
    await waitFor(() => expect(sends().at(-1)).toMatchObject({ text: 'three', when: 'nextStep' }));
    await waitFor(() => expect(field()).toHaveValue(''));
    expect(field()).toHaveFocus();
    expect(tellButton()).toBeNull();
    type('four');
    press('Enter', { metaKey: true });
    await waitFor(() => expect(sends().at(-1)).toMatchObject({ text: 'four', when: 'now' }));
  });

  it('is no word to it where it is a command or a skill, or with nothing running', async () => {
    await box();
    type('hello');
    expect(tellButton()).toBeNull();
    works();
    expect(tellButton()).not.toBeNull();
    for (const command of ['/compact', '/review the last change', '/usage', '/tidy the form']) {
      type(command);
      expect(tellButton(), command).toBeNull();
    }
    type('/clear');
    expect(tellButton()).not.toBeNull();
    type('/compact');
    press('Escape');
    press('Enter', { altKey: true });
    await waitFor(() => expect(sends()).toMatchObject([{ text: '/compact', when: 'queue' }]));
  });

  it('tells what waits on ⌥↩ with nothing typed', async () => {
    await box();
    tab.fake.answer('chat.desktopCommand', () => null);
    works(waits('one'));
    press('Enter', { altKey: true });
    await waitFor(() =>
      expect(tab.fake.sent('chat.desktopCommand')).toMatchObject([{ action: { kind: 'tellNow' } }]),
    );
    expect(texts()).toEqual([]);
  });

  it('brings back on ↑ only what it does not have yet', async () => {
    await box();
    tab.fake.answer('chat.command', () => ({ outcome: 'withdrawn', text: 'two', images: [] }));
    works(waits('one', 'handed'), waits('two'));
    press('ArrowUp');
    await waitFor(() => expect(field()).toHaveValue('two'));
    const back = tab.sent().filter(({ kind }) => kind === 'unqueue');
    expect(back.map(({ entry }) => entry)).toEqual(['id-two']);
    expect(screen.queryByText(/輸入框放不下/)).toBeNull();
  });

  it('waits with Claude however Enter is held', async () => {
    await box('claude');
    works();
    type('one');
    expect(tellButton()).toBeNull();
    press('Enter', { altKey: true });
    await waitFor(() => expect(sends()).toMatchObject([{ text: 'one', when: 'queue' }]));
  });
});

it('leaves Claude’s commands to Claude Code', async () => {
  await box('claude', [{ name: 'review', description: 'Review a pull request' }]);
  type('/');
  expect(rows()).toEqual(['/review']);
  type('/new');
  press('Enter');
  await waitFor(() => expect(texts()).toEqual(['/new']));
  expect(Object.keys(useTerminalStore.getState().tabs)).toEqual([tab.id]);
});
