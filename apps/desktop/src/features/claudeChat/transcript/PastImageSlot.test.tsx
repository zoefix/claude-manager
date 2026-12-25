// Pictures of what was said before in a conversation with Codex: each is read out of its record
// once it is about to be seen, one after the other, and one that cannot be read says so.
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatImage, ItemBody } from '@/gen/proto';
import { DaemonError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { ErrorCode, InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from '../ChatView';
import { forgetChat } from '../chatTabs';
import { FakeIntersection } from '../kit/intersectionTestKit';
import { type AgentTab, closeAgentTabs, FOLDER, openAgentTab } from '../viewer/agentTabKit';
import { FakeChatClient } from '../viewer/daemonTestKit';
import { chatRef, DaemonLog, SESSION } from '../viewer/fixtures/daemonLog';
import { showPast } from '../viewer/pastView';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const picture = (id: string): ChatImage => ({ id, mediaType: 'image/png', bytes: 0 });
const said = (text: string, ...ids: string[]): ItemBody => ({
  kind: 'user',
  text,
  images: ids.map(picture),
  fromQueue: false,
});
const PNG = { mediaType: 'image/png', data: btoa('png') };
const UNREADABLE = '讀不到這張圖片，按這裡再試一次';
const ASLEEP = '啟動帳號後能看';

const row = (id: string) => document.querySelector(`[data-item-id="${id}"]`) as HTMLElement;
const places = (id: string) => [...row(id).querySelectorAll('.loading')];
const shown = (id: string) => [...row(id).querySelectorAll('img')].map((image) => image.src);
const failed = () => screen.queryAllByRole('button', { name: UNREADABLE });
/** Scrolls a message's pictures close, or away. React watches a place only after drawing it. */
const near = async (id: string, isNear = true) => {
  await waitFor(() => {
    expect(places(id)).not.toEqual([]);
    expect(places(id).filter((place) => !FakeIntersection.isWatched(place))).toEqual([]);
  });
  for (const place of places(id)) FakeIntersection.scroll(place, isNear);
};
type Tab = Pick<AgentTab, 'fake'>;
const asked = (tab: Tab) =>
  tab.fake.sent('chat.image').map((params) => (params as { image: string }).image);

/** What `chat.image` answers each time: held until the test lets the next one go. */
class Answers {
  private readonly held: ((answer: () => unknown) => void)[] = [];

  constructor(tab: Tab) {
    tab.fake.answer('chat.image', () =>
      new Promise<() => unknown>((resolve) => this.held.push(resolve)).then((answer) => answer()),
    );
  }

  async give(answer: () => unknown = () => PNG): Promise<void> {
    await act(async () => {
      this.held.shift()?.(answer);
      await vi.advanceTimersByTimeAsync(0);
    });
  }
}

const refuse = (code: ErrorCode) => () => {
  throw new DaemonError({ code, message: '' });
};

async function view(tab: AgentTab, ...messages: [string, ItemBody][]): Promise<void> {
  tab.says((log) => {
    for (const [id, body] of messages) log.add(id, body);
  });
  renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
  const last = messages.at(-1)?.[0] ?? '';
  await waitFor(() => expect(row(last)).not.toBeNull());
}

let readTab: string | null = null;

/** The words of one that runs nowhere, in a tab that only shows them; its account is stopped. */
async function read(id: string, body: ItemBody) {
  const fake = new FakeChatClient();
  const { openTab, updateTab } = useTerminalStore.getState();
  const research = sampleInstance('research');
  const past = { chat: true, provider: 'codex', resume: SESSION, isPast: true } as const;
  const tabId = openTab(research.instance.slot, 'claude', FOLDER, past);
  readTab = tabId;
  updateTab(tabId, { phase: 'exited' });
  const log = new DaemonLog(chatRef(), 'record', 1);
  log.status = { state: 'finished', isLive: false, turnTokens: 0, cannotSend: 'notRunning' };
  log.add(id, body);
  showPast(tabId, fake as never, chatRef(), FOLDER);
  fake.watch.push('opened', { ...log.opened(), provider: 'codex' });
  const shell = <ChatView tabId={tabId} folder="work" stopped={<p />} />;
  const { queryClient } = renderWithProviders(shell);
  const accounts = () => queryClient.getQueryData<InstanceView[]>(queryKeys.instances);
  await waitFor(() => expect(accounts()).toBeDefined());
  expect(row(id)).not.toBeNull();
  return {
    fake,
    accountStarts: () => {
      const status = { ...research.status, state: { kind: 'running' as const } };
      act(() => void queryClient.setQueryData(queryKeys.instances, [{ ...research, status }]));
    },
  };
}

let nextUrl = 0;

beforeEach(() => {
  nextUrl = 0;
  URL.createObjectURL = vi.fn(() => `blob:past-${nextUrl++}`);
  URL.revokeObjectURL = vi.fn();
  FakeIntersection.install();
  vi.useFakeTimers({ shouldAdvanceTime: true });
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(HTMLImageElement.prototype, 'decode');
  if (readTab) forgetChat(readTab);
  readTab = null;
  closeAgentTabs();
  useTerminalStore.getState().closeAll();
});

describe('a picture of what was said to Codex before', () => {
  it('is read once it is about to be seen, and no other with it', async () => {
    const tab = await openAgentTab('codex');
    const answers = new Answers(tab);
    await view(tab, ['p1', said('first', 'i-m1-0')], ['p2', said('second', 'i-m2-0')]);
    expect([places('p1').length, places('p2').length]).toEqual([1, 1]);
    expect(asked(tab)).toEqual([]);

    await near('p2');
    await waitFor(() => expect(asked(tab)).toEqual(['i-m2-0']));
    expect(tab.fake.sent('chat.image')).toEqual([{ chat: chatRef(), image: 'i-m2-0', offset: 0 }]);
    await answers.give();
    await waitFor(() => expect(shown('p2')).toEqual(['blob:past-0']));
    expect(places('p2')).toEqual([]);
    expect(places('p1')).toHaveLength(1);
    expect(asked(tab)).toEqual(['i-m2-0']);
  });

  it('waits for those before it, and keeps its place among them', async () => {
    const tab = await openAgentTab('codex');
    const answers = new Answers(tab);
    await view(tab, ['p1', said('three', 'i-m1-0', 'i-m1-1', 'i-m1-2')]);
    await near('p1');
    await waitFor(() => expect(asked(tab)).toEqual(['i-m1-0']));
    await answers.give(refuse('not_found'));
    await waitFor(() => expect(asked(tab)).toEqual(['i-m1-0', 'i-m1-1']));
    await answers.give();
    await answers.give();
    await waitFor(() => expect(shown('p1')).toHaveLength(2));
    const slots = [...(row('p1').querySelector('[data-layout="tiles"]')?.children ?? [])];
    expect(slots.map((slot) => slot.textContent || slot.querySelector('img')?.src)).toEqual([
      UNREADABLE,
      'blob:past-0',
      'blob:past-1',
    ]);
  });

  it('is left where it is when nobody looks any more by the time its turn comes', async () => {
    const tab = await openAgentTab('codex');
    const answers = new Answers(tab);
    await view(tab, ['p1', said('first', 'i-m1-0')], ['p2', said('second', 'i-m2-0')]);
    await near('p1');
    await waitFor(() => expect(asked(tab)).toEqual(['i-m1-0']));
    await near('p2');
    await near('p2', false);
    await answers.give();
    await waitFor(() => expect(shown('p1')).toHaveLength(1));
    expect(asked(tab)).toEqual(['i-m1-0']);
    expect(failed()).toEqual([]);

    await near('p2');
    await waitFor(() => expect(asked(tab)).toEqual(['i-m1-0', 'i-m2-0']));
    await answers.give();
    await waitFor(() => expect(shown('p2')).toHaveLength(1));
  });

  it('says that it cannot be read, and is looked for again when pressed', async () => {
    const tab = await openAgentTab('codex');
    const answers = new Answers(tab);
    await view(tab, ['p1', said('look', 'i-m1-0')]);
    await near('p1');
    await waitFor(() => expect(asked(tab)).toHaveLength(1));
    await answers.give(refuse('not_found'));
    await waitFor(() => expect(failed()).toHaveLength(1));

    fireEvent.click(failed()[0] as HTMLElement);
    await near('p1');
    await waitFor(() => expect(asked(tab)).toHaveLength(2));
    await answers.give();
    await waitFor(() => expect(shown('p1')).toHaveLength(1));
    expect(failed()).toEqual([]);
  });

  it.each<[string, ErrorCode]>([
    ['the conversation cannot answer', 'busy'],
    ['its account is not up yet', 'instance_not_running'],
  ])('is asked for again by itself while %s, and not without end', async (_, code) => {
    const tab = await openAgentTab('codex');
    const answers = new Answers(tab);
    await view(tab, ['p1', said('look', 'i-m1-0')]);
    await near('p1');
    for (const [tries, wait] of [2_000, 10_000, 60_000].entries()) {
      await waitFor(() => expect(asked(tab)).toHaveLength(tries + 1));
      await answers.give(refuse(code));
      await act(() => vi.advanceTimersByTimeAsync(wait));
    }
    await waitFor(() => expect(asked(tab)).toHaveLength(4));
    expect(failed()).toEqual([]);
    await answers.give(refuse(code));
    await waitFor(() => expect(failed()).toHaveLength(1));
  });

  it('is one that cannot be read where its bytes make no picture', async () => {
    HTMLImageElement.prototype.decode = () => Promise.reject(new DOMException('', 'EncodingError'));
    const tab = await openAgentTab('codex');
    const answers = new Answers(tab);
    await view(tab, ['p1', said('look', 'i-m1-0')]);
    await near('p1');
    await waitFor(() => expect(asked(tab)).toHaveLength(1));
    await answers.give();
    await waitFor(() => expect(failed()).toHaveLength(1));
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:past-0');
  });

  it('is there without words of the message, too', async () => {
    const tab = await openAgentTab('codex');
    new Answers(tab);
    await view(tab, ['p1', said('', 'i-m1-0')]);
    expect(places('p1')).toHaveLength(1);
  });

  it('is fetched with all the others in a conversation with Claude, seen or not', async () => {
    const tab = await openAgentTab('claude');
    tab.fake.answer('chat.image', () => PNG);
    await view(tab, ['p1', said('first', 'one')], ['p2', said('second', 'two')]);
    await waitFor(() => expect(asked(tab)).toEqual(['one', 'two']));
    await waitFor(() => expect(shown('p1')).toHaveLength(1));
    expect(places('p1')).toEqual([]);
  });
});

describe('a picture of a conversation with Codex that is only read', () => {
  it('is read as in one that runs', async () => {
    const tab = await read('p1', said('look', 'i-m1-0'));
    const answers = new Answers(tab);
    await near('p1');
    await waitFor(() => expect(asked(tab)).toEqual(['i-m1-0']));
    expect(tab.fake.sent('chat.image')).toEqual([{ chat: chatRef(), image: 'i-m1-0', offset: 0 }]);
    await answers.give();
    await waitFor(() => expect(shown('p1')).toEqual(['blob:past-0']));
    expect(failed()).toEqual([]);
  });

  it('says that its account has to run, with no button, and is there once it does', async () => {
    const tab = await read('p1', said('look', 'i-m1-0'));
    const answers = new Answers(tab);
    await near('p1');
    await waitFor(() => expect(asked(tab)).toHaveLength(1));
    await answers.give(refuse('instance_not_running'));
    expect((await screen.findByText(ASLEEP)).closest('button')).toBeNull();
    expect(failed()).toEqual([]);
    await act(() => vi.advanceTimersByTimeAsync(80_000));
    expect(asked(tab)).toHaveLength(1);

    tab.accountStarts();
    await near('p1');
    expect(screen.queryByText(ASLEEP)).toBeNull();
    await waitFor(() => expect(asked(tab)).toHaveLength(2));
    await answers.give();
    await waitFor(() => expect(shown('p1')).toHaveLength(1));
  });

  it('offers another try where the account started before the answer came', async () => {
    const tab = await read('p1', said('look', 'i-m1-0'));
    const answers = new Answers(tab);
    await near('p1');
    await waitFor(() => expect(asked(tab)).toHaveLength(1));
    tab.accountStarts();
    await act(() => vi.advanceTimersByTimeAsync(50));
    await answers.give(refuse('instance_not_running'));
    await waitFor(() => expect(failed()).toHaveLength(1));
    expect(screen.queryByText(ASLEEP)).toBeNull();

    fireEvent.click(failed()[0] as HTMLElement);
    await near('p1');
    await waitFor(() => expect(asked(tab)).toHaveLength(2));
    await answers.give();
    await waitFor(() => expect(shown('p1')).toHaveLength(1));
  });
});
