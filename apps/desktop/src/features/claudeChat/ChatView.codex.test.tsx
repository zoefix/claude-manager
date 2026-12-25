// A conversation with Codex, held against the same one with Claude: whose name it is told in.
import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useHostRecoveries } from '@/features/terminal/hostRecovery';
import { tabEndOf } from '@/features/terminal/tabEnd';
import type { CardAsk, ItemBody } from '@/gen/proto';
import { i18n } from '@/i18n';
import type { ChatRecoveryCause, Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from './ChatView';
import { setDraftText } from './draft/draftStore';
import { type AgentTab, closeAgentTabs, openAgentTab } from './viewer/agentTabKit';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const AGENTS = [
  { provider: 'claude', name: 'Claude', program: 'Claude Code' },
  { provider: 'codex', name: 'Codex', program: 'Codex' },
] as const satisfies readonly { provider: Provider; name: string; program: string }[];

/** All a person reads or hears there. */
function wordsOn(element: Element): string {
  const labelled = [element, ...element.querySelectorAll('[aria-label]')];
  return [...labelled.map((one) => one.getAttribute('aria-label')), element.textContent].join('\n');
}

const says =
  (...bodies: ItemBody[]) =>
  (tab: AgentTab) =>
    tab.says((log) => {
      bodies.forEach((body, at) => {
        log.add(`item-${at}`, body);
      });
    });
const asks = (ask: CardAsk) => says({ kind: 'card', ask, state: { state: 'pending' } });
const notice = (code: string, detail = '') => says({ kind: 'notice', code, params: { detail } });
/** A turn that failed, in the words the daemon tells it by. */
const failed = (detail: string) => notice('turn_error', detail);
const breaks = (cause: ChatRecoveryCause) => (tab: AgentTab) =>
  act(() => {
    const recovery = {
      state: 'rebuilding' as const,
      cause,
      attempt: 1,
      at: '2026-12-20T08:00:00Z',
    };
    useHostRecoveries.setState({ tabs: { [tab.id]: recovery } });
  });

const COMMAND: CardAsk = {
  kind: 'permission',
  tool: 'Bash',
  subject: 'npm test',
  options: [],
  detail: 'npm test',
};
const QUESTION: CardAsk = {
  kind: 'question',
  questions: [{ text: 'Which one?', options: [{ label: 'A' }, { label: 'B' }], isMulti: false }],
};

interface Sight {
  what: string;
  /** Brings it on screen. */
  comes: (tab: AgentTab) => void;
  /** The button that opens it. */
  press?: string;
  said: string;
}

const SIGHTS: readonly Sight[] = [
  {
    what: 'the view',
    comes: says({ kind: 'user', text: 'hi', images: [], fromQueue: false }),
    said: '{name} 對話',
  },
  { what: 'a question', comes: asks(QUESTION), said: '{name} 的問題' },
  {
    what: 'a plan to go by',
    // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
    comes: asks({ kind: 'planReview', plan: '1. Fix it', then: ['default'] }),
    said: '{name} 想照這個計畫開始',
  },
  {
    what: 'why it is refused',
    comes: asks(COMMAND),
    press: '拒絕並說明',
    said: '告訴 {name} 為什麼拒絕',
  },
  { what: 'servers too busy', comes: failed('Overloaded'), said: '{name} 的伺服器現在太忙' },
  {
    what: 'servers in trouble',
    comes: failed('API Error: 503 · x'),
    said: '{name} 的伺服器出了問題',
  },
  {
    what: 'requests held back',
    comes: failed('API Error: 429 · x'),
    said: '{name} 的伺服器暫時限制了請求',
  },
  {
    what: 'a lost connection',
    comes: failed('Connection lost · x'),
    said: '和 {name} 的連線出了問題',
  },
  {
    what: 'a sign-in that ended',
    comes: failed('API Error: 401 · x'),
    said: '{name} 的登入失效了',
  },
  {
    what: 'a message too long by itself',
    comes: failed('Prompt is too long · x cannot be compacted'),
    said: '超過了 {name} 一次能讀的長度',
  },
  { what: 'a turn cut off', comes: notice('turn_interrupted'), said: '傳一則訊息告訴 {name}。' },
  { what: 'a past not read', comes: notice('history_failed'), said: '但 {name} 仍記得' },
  { what: 'a dropped connection', comes: breaks('bridgeEnded'), said: '和 {program} 的連線中斷了' },
  { what: 'a program that quit', comes: breaks('claudeEnded'), said: '{program} 意外結束了' },
  { what: 'one that did not start', comes: breaks('startFailed'), said: '{program} 沒能開起來' },
];

afterEach(() => {
  closeAgentTabs();
  useHostRecoveries.setState({ tabs: {} });
});

describe.each(AGENTS)('in a conversation with $name', ({ provider, name, program }) => {
  const view = async (tab: AgentTab) => {
    const { user } = renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
    const chat = await screen.findByRole('region', { name: `${name} 對話` });
    return { user, chat };
  };
  const isOnlyCodex = () => {
    if (provider === 'codex') expect(wordsOn(document.body)).not.toContain('Claude');
  };

  it.each(SIGHTS)('$what is told in its name', async ({ comes, press, said }) => {
    const tab = await openAgentTab(provider);
    comes(tab);
    const { user, chat } = await view(tab);
    if (press) await user.click(screen.getByRole('button', { name: press }));
    const words = said.replace('{name}', name).replace('{program}', program);
    await waitFor(() => expect(wordsOn(chat)).toContain(words));
    isOnlyCodex();
  });

  it('a conversation too long to go on says what can be done about it', async () => {
    const tab = await openAgentTab(provider);
    failed('Prompt is too long · x')(tab);
    const { chat } = await view(tab);
    expect(chat).toHaveTextContent(`內容超過了 ${name} 一次能讀的長度`);
    expect(chat).toHaveTextContent('送出 /compact 壓縮對話');
    isOnlyCodex();
  });

  it('one that opened without its tools says so over the box, and how to get them', async () => {
    const tab = await openAgentTab(provider);
    tab.shows({ lacksTools: true });
    const { chat } = await view(tab);
    expect(chat).toHaveTextContent('電腦太忙，這段對話沒接上 Claude Manager 的工具。');
    expect(chat).toHaveTextContent('關掉這段對話再打開，就會接上。');
    tab.shows({});
    expect(chat).not.toHaveTextContent('沒接上');
  });

  it('one that broke too often says what broke', () => {
    const recovery = { state: 'stopped', cause: 'claudeEnded', attempt: 3, at: '' } as const;
    const tab = { endedByStop: false, exitCode: null, provider };
    const { message } = tabEndOf(i18n.getFixedT('zh-TW'), { tab, recovery });
    expect(message).toBe(`${program} 意外結束，對話接連中斷 3 次，已停止自動重新接上。`);
  });

  it('a shell command in the box goes to it as words', async () => {
    const tab = await openAgentTab(provider);
    act(() => setDraftText(tab.id, '!ls'));
    const { chat } = await view(tab);
    expect(chat).toHaveTextContent(new RegExp(`這裡不會執行 ! 指令，會當成一句話.給 ${name}。`));
    isOnlyCodex();
    act(() => setDraftText(tab.id, ''));
  });
});
