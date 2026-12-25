// What Codex's engine tells by codes of its own: each in the person's words, and one row for a
// connection that dropped however often it is tried again.
import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatView } from '../ChatView';
import { type AgentTab, closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { noticeBody, userBody } from '../viewer/fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

afterEach(closeAgentTabs);

type Params = Record<string, string>;

const row = () => document.querySelector('[data-item-id="told"]');
const tryOf = (words: string, more: Params = {}): Params => ({
  detail: `Reconnecting... ${words}`,
  state: 'retrying',
  ...more,
});
const CUT = { half_said: 'true' };

/** A turn in which the daemon tells `code`, with its own words for whoever does not know it. */
async function telling(code: string, params: Params = {}): Promise<AgentTab> {
  const tab = await openAgentTab('codex');
  tab.says((log) => {
    log.add('p1', userBody('go'));
    log.setStatus({ state: 'replying', isLive: true, turnTokens: 0 });
    log.add('told', noticeBody(code, params), '后台自己的话');
  });
  renderWithProviders(<ChatView tabId={tab.id} folder="work" />);
  await screen.findByText('go');
  return tab;
}

describe('what Codex’s engine tells', () => {
  it.each<[string, string, Params, string]>([
    ['which try it is', 'codex_retrying', tryOf('2/5'), '連線中斷了，Codex 正在重試（2/5）…'],
    ['a try nobody counts', 'codex_retrying', { state: 'retrying' }, '連線中斷了，Codex 正在重試…'],
    [
      'a try in words it does not know',
      'codex_retrying',
      { state: 'retrying', detail: 'Something new' },
      '連線中斷了，Codex 正在重試（Something new）…',
    ],
    [
      'that there is no network',
      'codex_retrying',
      tryOf('waiting for network'),
      '連不上網路。Codex 會一直重試，連上後接著做。',
    ],
    [
      'that a reply was cut short',
      'codex_retrying',
      tryOf('1/5', CUT),
      '上面那則沒說完。連線中斷了，Codex 正在重試（1/5）…',
    ],
    [
      'who wants a form',
      'codex_elicitation',
      { server: 'notes', mode: 'form' },
      'MCP 伺服器「notes」要你填一份表單。這裡還不支援，已經替你取消。',
    ],
    [
      'an address nobody signed for',
      'codex_elicitation',
      { mode: 'url' },
      '有個 MCP 伺服器要你開啟一個網址。這裡還不支援，已經替你取消。',
    ],
    [
      'that it wants more permissions',
      'codex_permissions_refused',
      {},
      'Codex 還想要更多權限。這裡還不能給，已經拒絕。',
    ],
    [
      'which subagent wants more',
      'codex_permissions_refused',
      { agent: 'Ada' },
      '子代理「Ada」還想要更多權限。這裡還不能給，已經拒絕。',
    ],
    [
      'that the conversation was compacted',
      'codex_compacted',
      {},
      '對話已經壓縮，Codex 會照摘要繼續。',
    ],
    [
      'what Codex itself warns of, line by line',
      'codex_warning',
      { detail: 'Codex is ignoring 1 unrecognized configuration setting.\n  user: `x`' },
      'Codex 提醒：「Codex is ignoring 1 unrecognized configuration setting.\n  user: `x`」',
    ],
    [
      'a warning that quotes something',
      'codex_warning',
      { detail: '「notes」 did not start.\n' },
      'Codex 提醒：「『notes』 did not start.」',
    ],
  ])('says %s', async (_, code, params, words) => {
    await telling(code, params);
    expect(row()?.textContent).toBe(words);
    expect(screen.queryByText('后台自己的话')).toBeNull();
    // Nothing went wrong that the person must see to.
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

describe('a connection that dropped', () => {
  const goesOn = (tab: AgentTab, params: Params) =>
    tab.says((log) => log.change('told', () => noticeBody('codex_retrying', params)));

  it('has one row, which says in the end that it is back', async () => {
    const tab = await telling('codex_retrying', tryOf('1/5'));
    goesOn(tab, tryOf('2/5'));
    expect(document.querySelectorAll('[data-item-id="told"]')).toHaveLength(1);
    expect(row()?.textContent).toContain('2/5');
    goesOn(tab, { ...tryOf('2/5'), state: 'recovered' });
    expect(row()?.textContent).toBe('連線中斷過，已經恢復。');
  });

  it('says that a reply that was cut short comes again', async () => {
    const tab = await telling('codex_retrying', tryOf('1/5', CUT));
    goesOn(tab, { ...tryOf('1/5', CUT), state: 'recovered' });
    expect(row()?.textContent).toBe('連線中斷過，上面那則沒說完，下面重新說了一次。');
  });

  it('leaves the rest to how the turn ended when it never came back', async () => {
    const tab = await telling('codex_retrying', tryOf('5/5'));
    goesOn(tab, { ...tryOf('5/5'), state: 'over' });
    expect(row()).toBeNull();
    goesOn(tab, { ...tryOf('5/5', CUT), state: 'over' });
    expect(row()?.textContent).toBe('連線中斷了，上面那則沒說完。');
  });
});
