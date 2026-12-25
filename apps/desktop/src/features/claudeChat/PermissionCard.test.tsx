import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useCardDraftStore } from './cardDraft/cardDraftStore';
import { answerQuestion, answerRequest, answerWithOption } from './chatActions';
import type { ChatItem } from './chatModel';
import { useChatStore } from './chatStore';
import { patchChat, showChat } from './chatTestKit';
import { addDraftFiles, addDraftImages, setDraftText, useDraftStore } from './draft/draftStore';
import { registerMessageBox } from './kit/messageBox';
import { fullInput, RequestCard, SettledRequest } from './PermissionCard';
import { approvePlan, defaultPlanFollowMode } from './plan/planFollowUp';

vi.mock('./chatActions', () => ({
  answerRequest: vi.fn(),
  answerQuestion: vi.fn(),
  answerWithOption: vi.fn(),
}));
vi.mock('./plan/planFollowUp', async (original) => ({
  ...(await original<typeof import('./plan/planFollowUp')>()),
  approvePlan: vi.fn(async () => 'done'),
  defaultPlanFollowMode: vi.fn(() => 'acceptEdits'),
}));

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

function request(overrides: Partial<RequestItem> = {}): RequestItem {
  return {
    kind: 'request',
    id: 'request-1',
    request: 'permission',
    tool: 'Bash',
    input: { command: 'cargo test', description: 'Run the tests' },
    canRemember: true,
    state: 'pending',
    summary: '',
    suggestions: [],
    ...overrides,
  };
}

function card(item: RequestItem, position = 1, total = 1, tabId = 'tab') {
  return renderWithProviders(
    <RequestCard tabId={tabId} item={item} position={position} total={total} onLink={vi.fn()} />,
  );
}

const pressAllowKeys = (init: KeyboardEventInit = {}) =>
  fireEvent.keyDown(window, { key: 'Enter', ctrlKey: true, ...init });

beforeEach(() => {
  vi.mocked(answerRequest).mockClear();
  vi.mocked(answerQuestion).mockClear();
  vi.mocked(answerWithOption).mockClear();
  vi.mocked(approvePlan).mockClear();
  useCardDraftStore.setState({ drafts: {} });
});

describe('permission card', () => {
  it('says what is asked and answers once', async () => {
    const { user } = card(request());
    expect(await screen.findByRole('heading', { name: /cargo test/ })).toBeInTheDocument();
    expect(screen.getByText('Run the tests')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /^允許/ }));
    expect(answerRequest).toHaveBeenCalledWith('tab', 'request-1', 'allow');
  });

  it('offers what the CLI suggests, and nothing it cannot say exactly', async () => {
    const { user, unmount } = card(
      request({
        suggestions: [
          {
            type: 'addRules',
            rules: [{ toolName: 'Bash', ruleContent: 'cargo test' }],
            behavior: 'allow',
            destination: 'session',
          },
        ],
      }),
    );
    await user.click(
      await screen.findByRole('button', { name: '這段對話都允許 Bash(cargo test)' }),
    );
    expect(answerWithOption).toHaveBeenCalledWith(
      'tab',
      'request-1',
      expect.objectContaining({ index: 0, kind: 'rule', scope: 'session' }),
      '這段對話都允許 Bash(cargo test)',
    );
    unmount();
    // Remembering everything at once, as the old button did, is no longer offered.
    card(
      request({
        suggestions: [{ type: 'setMode', mode: 'bypassPermissions', destination: 'session' }],
      }),
    );
    await screen.findByRole('heading', { name: /cargo test/ });
    expect(screen.getAllByRole('button').map((button) => button.textContent)).toEqual([
      '拒絕',
      '拒絕並說明',
      expect.stringMatching(/^允許/),
    ]);
  });

  it('says where it stands when more than one card waits, in words for a screen reader', async () => {
    const { unmount } = card(request(), 2, 3);
    const heading = await screen.findByRole('heading', { name: /cargo test/ });
    const title = heading.parentElement as HTMLElement;
    expect(within(title).getByText('2/3')).toHaveAttribute('aria-hidden', 'true');
    expect(within(title).getByText('第 2 個，共 3 個')).toBeInTheDocument();
    unmount();
    card(request(), 1, 1);
    await screen.findByRole('heading', { name: /cargo test/ });
    expect(screen.queryByText('1/1')).toBeNull();
  });

  it('shows all the call was given in a box the keyboard can reach', async () => {
    const command = Array.from({ length: 40 }, (_, line) => `echo ${line}`).join('\n');
    card(request({ input: { command, description: 'Many lines', run_in_background: true } }));
    const box = await screen.findByRole('group', { name: '完整內容' });
    expect(box).toHaveAttribute('tabindex', '0');
    expect(box.textContent).toBe(`${command}\n\nrun_in_background: true`);
    expect(screen.queryByText(/內容過長/)).toBeNull();
  });

  it('says so when the plugin had to cut the input', async () => {
    card(request({ input: { truncated: '{"command":"echo aaaa' } }));
    const box = await screen.findByRole('group', { name: '完整內容' });
    expect(box).toHaveTextContent('{"command":"echo aaaa');
    expect(
      screen.getByText('內容過長，這裡只顯示開頭；完整內容請到終端機看。'),
    ).toBeInTheDocument();
  });

  it('says so too when the plugin marks how large the whole input was', async () => {
    card(request({ input: { truncated: '{"command":"cat <<EOF', totalBytes: 90_000 } }));
    const box = await screen.findByRole('group', { name: '完整內容' });
    expect(box).toHaveTextContent('{"command":"cat <<EOF');
    expect(box).not.toHaveTextContent('totalBytes');
    expect(
      screen.getByText('內容過長，這裡只顯示開頭；完整內容請到終端機看。'),
    ).toBeInTheDocument();
  });

  it('sends nobody to a terminal the conversation does not have', async () => {
    const { openTab, closeAll } = useTerminalStore.getState();
    const tabId = openTab(1, 'claude', '/work', { chat: true, provider: 'codex' });
    const { unmount } = card(request({ input: { truncated: 'cat <<EOF' } }), 1, 1, tabId);
    expect(
      await screen.findByText(/^內容過長，這裡只顯示開頭，後面的看不到。.*Codex/),
    ).toBeVisible();
    expect(screen.queryByText(/終端機/)).toBeNull();
    unmount();
    closeAll();
  });

  it('sends the reason when the person says why not', async () => {
    const { user } = card(request());
    await user.click(await screen.findByRole('button', { name: '拒絕並說明' }));
    const field = screen.getByRole('textbox');
    await waitFor(() => expect(field).toHaveFocus());
    await user.type(field, 'not this file  {Enter}');
    expect(answerRequest).toHaveBeenCalledWith('tab', 'request-1', 'deny', 'not this file');
  });

  it('does not send the reason on the Enter that confirms a Chinese candidate', async () => {
    const { user } = card(request());
    await user.click(await screen.findByRole('button', { name: '拒絕並說明' }));
    fireEvent.keyDown(screen.getByRole('textbox'), { key: 'Enter', keyCode: 229 });
    fireEvent.keyDown(screen.getByRole('textbox'), { key: 'Enter', isComposing: true });
    expect(answerRequest).not.toHaveBeenCalled();
  });

  it('denies plainly without a reason, and Esc leaves the reason field', async () => {
    const { user } = card(request());
    await user.click(await screen.findByRole('button', { name: '拒絕並說明' }));
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('textbox')).toBeNull();
    expect(answerRequest).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '拒絕' }));
    expect(answerRequest).toHaveBeenCalledExactlyOnceWith('tab', 'request-1', 'deny');
  });

  it('leaves a note it was given behind when the person went back and refused plainly', async () => {
    const { user } = card(request());
    await user.click(await screen.findByRole('button', { name: '拒絕並說明' }));
    await user.type(screen.getByRole('textbox'), 'not now');
    await user.click(screen.getByRole('button', { name: '上一步' }));
    await user.click(screen.getByRole('button', { name: '拒絕' }));
    expect(answerRequest).toHaveBeenCalledExactlyOnceWith('tab', 'request-1', 'deny');
  });

  it('allows on the shortcut from anywhere, for the first card only', async () => {
    const { unmount } = card(request());
    await screen.findByRole('heading', { name: /cargo test/ });
    pressAllowKeys();
    expect(answerRequest).toHaveBeenCalledExactlyOnceWith('tab', 'request-1', 'allow');
    unmount();
    vi.mocked(answerRequest).mockClear();
    card(request(), 2, 2);
    await screen.findByRole('heading', { name: /cargo test/ });
    pressAllowKeys();
    expect(answerRequest).not.toHaveBeenCalled();
  });

  it('leaves the shortcut to a field of the card after it', async () => {
    const asked = { question: 'Which one?', options: [{ label: 'A' }] };
    const other = request({ id: 'q', request: 'question', input: { questions: [asked] } });
    const { user } = renderWithProviders(
      [request(), request({ id: 'request-2' }), other].map((item, index) => (
        <RequestCard
          key={item.id}
          tabId="tab"
          item={item}
          position={index + 1}
          total={3}
          onLink={vi.fn()}
        />
      )),
    );
    await user.click(await screen.findByRole('radio', { name: '其他' }));
    const answer = screen.getByRole('textbox', { name: /Which one/ });
    await user.type(answer, 'C');
    fireEvent.keyDown(answer, { key: 'Enter', metaKey: true });
    expect(answerQuestion).toHaveBeenCalledExactlyOnceWith('tab', 'q', { 'Which one?': 'C' });
    await user.click(screen.getAllByRole('button', { name: '拒絕並說明' })[1] as HTMLElement);
    const reason = screen.getByRole('textbox', { name: '告訴 Claude 為什麼拒絕' });
    await user.type(reason, 'not this one');
    fireEvent.keyDown(reason, { key: 'Enter', metaKey: true });
    expect(answerRequest).toHaveBeenCalledExactlyOnceWith(
      'tab',
      'request-2',
      'deny',
      'not this one',
    );
  });

  it('ignores the shortcut when it repeats, behind a dialog, and off screen', async () => {
    card(request());
    await screen.findByRole('heading', { name: /cargo test/ });
    pressAllowKeys({ repeat: true });
    expect(answerRequest).not.toHaveBeenCalled();

    const dialog = document.createElement('div');
    dialog.setAttribute('role', 'alertdialog');
    document.body.append(dialog);
    pressAllowKeys();
    dialog.remove();
    expect(answerRequest).not.toHaveBeenCalled();

    Element.prototype.checkVisibility = () => false;
    pressAllowKeys();
    delete (Element.prototype as Partial<Element>).checkVisibility;
    expect(answerRequest).not.toHaveBeenCalled();
  });

  it('keeps the focus in a field the person is typing in', async () => {
    const field = document.createElement('textarea');
    document.body.append(field);
    field.focus();
    card(request());
    await screen.findByRole('heading', { name: /cargo test/ });
    expect(field).toHaveFocus();
    field.remove();
  });

  it('draws an edit as a change instead of raw input', async () => {
    card(
      request({
        tool: 'Edit',
        input: { file_path: '/work/a.rs', old_string: 'old', new_string: 'new' },
      }),
    );
    expect(await screen.findByText('old')).toBeInTheDocument();
    expect(screen.getByText('new')).toBeInTheDocument();
    expect(screen.queryByText(/old_string/)).toBeNull();
    expect(screen.getByRole('group', { name: '完整內容' })).toContainElement(
      screen.getByText('old'),
    );
  });

  it('moves the focus to the next card once the first is answered', async () => {
    const second = request({ id: 'request-2', input: { command: 'cargo build' } });
    const { rerender } = card(request());
    await waitFor(() => expect(screen.getByRole('button', { name: /^允許/ })).toHaveFocus());
    (document.activeElement as HTMLElement).blur();
    rerender(<RequestCard tabId="tab" item={second} position={1} total={1} onLink={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole('button', { name: /^允許/ })).toHaveFocus());
  });
});

describe('what the card shows of the input', () => {
  it('puts the command or the path first, as it is, and the other fields under it', () => {
    expect(fullInput({ command: 'npm test', description: 'Run tests' })).toBe('npm test');
    expect(fullInput({ url: 'https://example.com', prompt: 'Summarize it' })).toBe(
      'https://example.com\n\nprompt: Summarize it',
    );
    expect(fullInput({ query: 'x', limit: 3, filter: { kind: 'a' } })).toBe(
      'query: x\nlimit: 3\nfilter: {\n  "kind": "a"\n}',
    );
    expect(fullInput({ description: 'only that' })).toBeNull();
    expect(fullInput(null)).toBeNull();
  });
});

describe('question card', () => {
  const question = request({
    request: 'question',
    tool: 'AskUserQuestion',
    canRemember: false,
    input: {
      questions: [
        {
          question: 'Which one?',
          header: 'Pick',
          options: [{ label: 'A', description: 'first' }, { label: 'B' }],
        },
        { question: 'Which more?', multiSelect: true, options: [{ label: 'C' }, { label: 'D' }] },
      ],
    },
  });

  it('waits until every question has an answer', async () => {
    const { user } = card(question);
    const submit = await screen.findByRole('button', { name: '送出' });
    expect(submit).toBeDisabled();
    await user.click(screen.getByRole('radio', { name: /A/ }));
    expect(submit).toBeDisabled();
    await user.click(screen.getByRole('checkbox', { name: 'C' }));
    await user.click(screen.getByRole('checkbox', { name: 'D' }));
    await user.click(submit);
    expect(answerQuestion).toHaveBeenCalledWith('tab', 'request-1', {
      'Which one?': 'A',
      'Which more?': 'C, D',
    });
  });

  it('takes an answer in the person’s own words', async () => {
    const { user } = card(question);
    const others = await screen.findAllByRole('radio', { name: '其他' });
    await user.click(others[0] as HTMLElement);
    await user.type(screen.getByRole('textbox'), 'my own');
    await user.click(screen.getByRole('checkbox', { name: 'C' }));
    await user.click(screen.getByRole('button', { name: '送出' }));
    expect(answerQuestion).toHaveBeenCalledWith('tab', 'request-1', {
      'Which one?': 'my own',
      'Which more?': 'C',
    });
  });

  it('leaves only the field on Esc, what was written kept and the question still open', async () => {
    const { user } = card(question);
    const [other] = await screen.findAllByRole('radio', { name: '其他' });
    await user.click(other as HTMLElement);
    const field = screen.getByRole('textbox');
    await user.type(field, 'my own');
    // One that only ends a Chinese candidate is not for the field.
    expect(fireEvent.keyDown(field, { key: 'Escape', isComposing: true })).toBe(true);
    expect(field).toHaveFocus();
    // Marked handled, so the view does not take it as its own and stop the turn.
    expect(fireEvent.keyDown(field, { key: 'Escape' })).toBe(false);
    expect(other).toHaveFocus();
    expect(screen.getByRole('textbox')).toHaveValue('my own');
    expect(answerRequest).not.toHaveBeenCalled();
  });

  it('can be skipped', async () => {
    const { user } = card(question);
    await user.click(await screen.findByRole('button', { name: '略過' }));
    expect(answerRequest).toHaveBeenCalledWith('tab', 'request-1', 'deny');
  });

  it('is sent by the shortcut once complete, and keeps the keys from the box before that', async () => {
    const { user } = card(question);
    await screen.findByRole('button', { name: '送出' });
    const pressed = new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, cancelable: true });
    window.dispatchEvent(pressed);
    expect(pressed.defaultPrevented).toBe(true);
    expect(answerQuestion).not.toHaveBeenCalled();
    await user.click(screen.getByRole('radio', { name: /B/ }));
    await user.click(screen.getByRole('checkbox', { name: 'D' }));
    pressAllowKeys();
    expect(answerQuestion).toHaveBeenCalledWith('tab', 'request-1', {
      'Which one?': 'B',
      'Which more?': 'D',
    });
  });

  it('says where it stands beside its first question', async () => {
    card(question, 2, 2);
    const legend = (await screen.findByText('Which one?')).parentElement as HTMLElement;
    expect(within(legend).getByText('第 2 個，共 2 個')).toBeInTheDocument();
    pressAllowKeys();
    expect(answerQuestion).not.toHaveBeenCalled();
  });
});

describe('plan approval', () => {
  const plan = request({ request: 'plan', tool: 'ExitPlanMode', input: { plan: '1. first step' } });

  it('answers yes and no', async () => {
    const { user } = card(plan);
    expect(await screen.findByText('first step', { exact: false })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '繼續規劃' }));
    expect(answerRequest).toHaveBeenLastCalledWith('tab', 'request-1', 'deny');
    await user.click(screen.getByRole('button', { name: '開始執行' }));
    expect(approvePlan).toHaveBeenCalledExactlyOnceWith('tab', 'request-1', 'acceptEdits');
  });

  it('goes on planning with what the person wants changed', async () => {
    const { user } = card(plan);
    await user.click(await screen.findByRole('button', { name: '繼續規劃並說明' }));
    const field = screen.getByRole('textbox', { name: '告訴 Claude 要改什麼' });
    await waitFor(() => expect(field).toHaveFocus());
    pressAllowKeys();
    expect(approvePlan).not.toHaveBeenCalled();
    await user.type(field, 'split step 2  {Enter}');
    expect(answerRequest).toHaveBeenCalledExactlyOnceWith(
      'tab',
      'request-1',
      'deny',
      'split step 2',
    );
  });

  it('goes back from that field on Esc, with nothing answered', async () => {
    const { user } = card(plan);
    await user.click(await screen.findByRole('button', { name: '繼續規劃並說明' }));
    expect(fireEvent.keyDown(screen.getByRole('textbox'), { key: 'Escape' })).toBe(false);
    expect(screen.queryByRole('textbox')).toBeNull();
    expect(screen.getByRole('button', { name: '開始執行' })).toBeInTheDocument();
    expect(answerRequest).not.toHaveBeenCalled();
  });

  it('starts from the mode the tab had before planning', async () => {
    vi.mocked(defaultPlanFollowMode).mockReturnValueOnce('auto');
    card(plan);
    expect(
      await screen.findByRole('button', { name: '核准後使用的模式 自動' }),
    ).toBeInTheDocument();
    expect(defaultPlanFollowMode).toHaveBeenCalledWith('tab');
  });

  it('goes on in the mode picked beside the button', async () => {
    const { user } = card(plan);
    const select = await screen.findByRole('button', { name: '核准後使用的模式 自動接受編輯' });
    expect(select).toHaveTextContent('核准後自動接受編輯');
    await user.click(select);
    // The menu takes its name from the button that opened it.
    const menu = await screen.findByRole('menu', { name: '核准後自動接受編輯' });
    expect(
      within(menu)
        .getAllByRole('menuitemradio')
        .map((item) => item.textContent),
    ).toEqual([
      expect.stringMatching(/^自動/),
      expect.stringMatching(/^自動接受編輯/),
      expect.stringMatching(/^手動核准/),
    ]);
    await user.click(within(menu).getByRole('menuitemradio', { name: /^手動核准/ }));
    expect(screen.getByRole('button', { name: '核准後使用的模式 手動核准' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '開始執行' }));
    expect(approvePlan).toHaveBeenCalledWith('tab', 'request-1', 'default');
  });

  it('is approved by the shortcut with the mode picked, and takes the focus as it comes first', async () => {
    card(plan);
    await waitFor(() => expect(screen.getByRole('button', { name: '開始執行' })).toHaveFocus());
    pressAllowKeys();
    expect(approvePlan).toHaveBeenCalledWith('tab', 'request-1', 'acceptEdits');
    expect(answerRequest).not.toHaveBeenCalled();
  });
});

describe('a card left half done', () => {
  const questions = request({
    request: 'question',
    input: {
      questions: [
        { question: 'Which one?', options: [{ label: 'A' }, { label: 'B' }] },
        { question: 'Which more?', multiSelect: true, options: [{ label: 'C' }] },
      ],
    },
  });
  const plan = request({ request: 'plan', input: { plan: '1. first step' } });

  beforeEach(() => showChat('tab'));
  afterEach(() => act(() => useChatStore.setState({ chats: {}, viewers: {} })));

  it('keeps a question’s answers through a look at another tab', async () => {
    const first = card(questions);
    await first.user.click(await screen.findByRole('radio', { name: 'B' }));
    await first.user.click(screen.getByRole('checkbox', { name: '其他' }));
    await first.user.type(screen.getByRole('textbox'), 'my own');
    first.unmount();

    const { user } = card(questions);
    expect(await screen.findByRole('radio', { name: 'B' })).toBeChecked();
    expect(screen.getByRole('textbox')).toHaveValue('my own');
    await user.click(screen.getByRole('button', { name: '送出' }));
    expect(answerQuestion).toHaveBeenCalledWith('tab', 'request-1', {
      'Which one?': 'B',
      'Which more?': 'my own',
    });
  });

  it('keeps the reason being written, and does not take the caret back to it', async () => {
    const first = card(request());
    await first.user.click(await screen.findByRole('button', { name: '拒絕並說明' }));
    await first.user.type(screen.getByRole('textbox'), 'not this file');
    first.unmount();

    const { user } = card(request());
    const field = await screen.findByRole('textbox');
    expect(field).toHaveValue('not this file');
    expect(field).not.toHaveFocus();
    await user.type(field, '{Enter}');
    expect(answerRequest).toHaveBeenCalledWith('tab', 'request-1', 'deny', 'not this file');
  });

  it('keeps the mode picked for after a plan', async () => {
    const first = card(plan);
    await first.user.click(await screen.findByRole('button', { name: /自動接受編輯/ }));
    await first.user.click(await screen.findByRole('menuitemradio', { name: /^手動核准/ }));
    first.unmount();
    card(plan);
    expect(await screen.findByRole('button', { name: /手動核准/ })).toBeInTheDocument();
  });

  it('is another card’s no more than it is another tab’s', async () => {
    const first = card(questions);
    await first.user.click(await screen.findByRole('radio', { name: 'B' }));
    first.unmount();
    card({ ...questions, id: 'request-2' });
    expect(await screen.findByRole('radio', { name: 'B' })).not.toBeChecked();
  });

  it('goes once the card no longer waits, or its tab closes', async () => {
    const kept = () => useCardDraftStore.getState().drafts;
    const pick = async () => {
      act(() => patchChat('tab', { items: [questions] }));
      const { user, unmount } = card(questions);
      await user.click(await screen.findByRole('radio', { name: 'B' }));
      unmount();
      expect(kept().tab).toHaveProperty('request-1');
    };
    await pick();
    act(() => patchChat('tab', { isRunning: true }));
    expect(kept().tab).toHaveProperty('request-1');
    act(() => patchChat('tab', { items: [{ ...questions, state: 'allowed' }] }));
    expect(kept()).toEqual({});

    await pick();
    act(() => useChatStore.getState().remove('tab'));
    expect(kept()).toEqual({});
  });
});

describe('⌘↩ while the message box holds something', () => {
  const cards: [string, RequestItem, string][] = [
    ['permission', request(), '允許'],
    ['plan', request({ request: 'plan', input: { plan: '1. first step' } }), '開始執行'],
    [
      'question',
      request({
        request: 'question',
        input: { questions: [{ question: 'Which one?', options: [{ label: 'A' }] }] },
      }),
      '送出',
    ],
  ];
  let box: HTMLTextAreaElement;
  let forgetBox: () => void;
  const emptyBox = () => act(() => useDraftStore.setState({ drafts: {} }));

  beforeEach(() => {
    // The tab's own message box, as the Composer registers it, with the caret in it.
    box = document.createElement('textarea');
    document.body.append(box);
    forgetBox = registerMessageBox('tab', box);
    box.focus();
  });
  afterEach(() => {
    emptyBox();
    forgetBox();
    box.remove();
  });

  /** Presses the keys there; whether the box itself got them, untouched. */
  function pressIn(target: Element): boolean {
    const onKeyDown = vi.fn();
    target.addEventListener('keydown', onKeyDown, { once: true });
    const pressed = fireEvent.keyDown(target, { key: 'Enter', metaKey: true });
    target.removeEventListener('keydown', onKeyDown);
    return pressed && onKeyDown.mock.calls.length === 1;
  }

  const expectNoAnswer = () => {
    expect(answerRequest).not.toHaveBeenCalled();
    expect(answerQuestion).not.toHaveBeenCalled();
    expect(approvePlan).not.toHaveBeenCalled();
  };

  it.each(cards)('goes to the box, not to the %s card', async (_kind, item, name) => {
    setDraftText('tab', 'leave this alone');
    card(item);
    await screen.findByRole('button', { name });
    expect(pressIn(box)).toBe(true);
    expectNoAnswer();
  });

  it('goes to the box for a photo or a file alone', async () => {
    addDraftImages('tab', [{ id: 'a', ext: 'png', preview: 'blob:a', file: new Blob(['a']) }]);
    card(request());
    await screen.findByRole('button', { name: '允許' });
    expect(pressIn(box)).toBe(true);
    emptyBox();
    act(() => void addDraftFiles('tab', [{ id: 'f', name: 'f.pdf', file: new Blob(['f']) }]));
    expect(pressIn(box)).toBe(true);
    expectNoAnswer();
  });

  it('answers the card from a box with nothing to send, and from anywhere else', async () => {
    setDraftText('tab', '  \n');
    card(request());
    await screen.findByRole('button', { name: '允許' });
    for (const target of [box, document.body]) {
      expect(pressIn(target)).toBe(false);
      expect(answerRequest).toHaveBeenCalledExactlyOnceWith('tab', 'request-1', 'allow');
      vi.mocked(answerRequest).mockClear();
    }
  });

  it.each(cards)('leaves the %s card alone wherever the caret is', async (_kind, item, name) => {
    setDraftText('tab', 'leave this alone');
    card(item);
    const button = await screen.findByRole('button', { name });
    expect(pressIn(document.body)).toBe(true);
    // The card's button takes the focus when nothing else has it: the keys are no press of it.
    button.focus();
    fireEvent.keyDown(button, { key: 'Enter', metaKey: true });
    fireEvent.keyUp(button, { key: 'Enter', metaKey: true });
    fireEvent.keyUp(button, { key: 'Meta' });
    expectNoAnswer();
  });

  it('still answers from a field of the card’s own', async () => {
    setDraftText('tab', 'leave this alone');
    const { user } = card(cards[2]?.[1] ?? request());
    await user.click(await screen.findByRole('radio', { name: '其他' }));
    const field = screen.getByRole('textbox', { name: /Which one/ });
    await user.type(field, 'C');
    fireEvent.keyDown(field, { key: 'Enter', metaKey: true });
    expect(answerQuestion).toHaveBeenCalledExactlyOnceWith('tab', 'request-1', {
      'Which one?': 'C',
    });
  });

  it('is another tab’s own', async () => {
    setDraftText('other', 'leave this alone');
    card(request());
    await screen.findByRole('button', { name: '允許' });
    expect(pressIn(document.body)).toBe(false);
    expect(answerRequest).toHaveBeenCalledExactlyOnceWith('tab', 'request-1', 'allow');
  });

  it.each(cards)('is off the %s card until the box is empty', async (_kind, item, name) => {
    card(item);
    const button = await screen.findByRole('button', { name });
    expect(button).toHaveTextContent(/⌘|Ctrl/);
    act(() => setDraftText('tab', 'leave this alone'));
    expect(button).not.toHaveTextContent(/⌘|Ctrl/);
    act(() => setDraftText('tab', ''));
    expect(button).toHaveTextContent(/⌘|Ctrl/);
    act(() => void addDraftFiles('tab', [{ id: 'f', name: 'f.pdf', file: new Blob(['f']) }]));
    expect(button).not.toHaveTextContent(/⌘|Ctrl/);
    emptyBox();
    expect(button).toHaveTextContent(/⌘|Ctrl/);
  });
});

describe('what a settled request leaves', () => {
  it('shows a question’s answer, a skipped one, and nothing for a plain yes', async () => {
    const answered = request({
      request: 'question',
      state: 'allowed',
      summary: 'A',
      input: { questions: [{ question: 'Which one?', options: [] }] },
    });
    const { unmount } = renderWithProviders(<SettledRequest item={answered} />);
    expect(await screen.findByText('A')).toBeInTheDocument();
    unmount();
    const skipped = renderWithProviders(
      <SettledRequest item={{ ...answered, state: 'denied', summary: '' }} />,
    );
    expect(await screen.findByText('已略過問題')).toBeInTheDocument();
    skipped.unmount();
    const { container } = renderWithProviders(
      <SettledRequest item={request({ state: 'allowed' })} />,
    );
    expect(container.querySelector('p')).toBeNull();
  });

  it('keeps one quiet line for a yes that is remembered', async () => {
    renderWithProviders(
      <SettledRequest
        item={request({ state: 'allowed', summary: '這段對話都允許 Bash(cargo test)' })}
      />,
    );
    expect(await screen.findByText('已允許：這段對話都允許 Bash(cargo test)')).toBeInTheDocument();
  });

  it('keeps an answered plan, folded, with the mode it went on in', async () => {
    const plan = request({
      request: 'plan',
      tool: 'ExitPlanMode',
      state: 'allowed',
      planMode: 'auto',
      input: { plan: '1. first step' },
    });
    const { user, unmount } = renderWithProviders(<SettledRequest item={plan} />);
    const head = await screen.findByRole('button', { name: '計畫 · 已核准 · 之後用「自動」' });
    expect(head).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText('first step')).toBeNull();
    await user.click(head);
    expect(head).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('first step')).toBeInTheDocument();
    unmount();

    renderWithProviders(
      <SettledRequest item={{ ...plan, state: 'denied', planMode: undefined }} />,
    );
    expect(await screen.findByRole('button', { name: '計畫 · 繼續規劃' })).toBeInTheDocument();
  });

  it('keeps what the person wants changed beside a plan sent back, and never beside a yes', async () => {
    const plan = request({
      request: 'plan',
      tool: 'ExitPlanMode',
      state: 'denied',
      summary: 'split step 2',
      input: { plan: '1. first step' },
    });
    const { unmount } = renderWithProviders(<SettledRequest item={plan} />);
    expect(await screen.findByText('split step 2')).toBeInTheDocument();
    unmount();
    renderWithProviders(<SettledRequest item={{ ...plan, state: 'allowed', summary: 'Yes' }} />);
    await screen.findByRole('button', { name: '計畫 · 已核准' });
    expect(screen.queryByText('Yes')).toBeNull();
  });

  it('keeps the plan under the line that says it went to the terminal', async () => {
    renderWithProviders(
      <SettledRequest
        item={request({ request: 'plan', state: 'moved', input: { plan: '1. first step' } })}
      />,
    );
    expect(await screen.findByText('這個問題已交給終端機。')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '計畫' })).toBeInTheDocument();
  });

  it('says a card nobody answered in time is asked in the terminal now, and opens it', async () => {
    const onShowTerminal = vi.fn();
    const expired = request({
      request: 'question',
      tool: 'AskUserQuestion',
      state: 'moved',
      isExpired: true,
      input: { questions: [{ question: 'Which one?', options: [] }] },
    });
    const { user, unmount } = renderWithProviders(
      <SettledRequest item={expired} onShowTerminal={onShowTerminal} />,
    );
    expect(
      await screen.findByText('等太久沒有回答，已轉到電腦的終端機。請在這段對話的終端機回答。'),
    ).toBeInTheDocument();
    expect(screen.queryByText('這個問題已交給終端機。')).toBeNull();
    await user.click(screen.getByRole('button', { name: '到終端機看' }));
    expect(onShowTerminal).toHaveBeenCalledTimes(1);
    unmount();

    const plan = request({
      request: 'plan',
      tool: 'ExitPlanMode',
      state: 'moved',
      isExpired: true,
      input: { plan: '1. first step' },
    });
    renderWithProviders(<SettledRequest item={plan} onShowTerminal={onShowTerminal} />);
    expect(await screen.findByRole('button', { name: '計畫' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '到終端機看' })).toBeInTheDocument();
  });
});

describe('an answer the organization did not let stand', () => {
  const denied = { outcome: 'denied', reason: 'Refused by policy.' } as const;
  const ask = { outcome: 'ask', reason: '' } as const;
  const question = request({
    request: 'question',
    tool: 'AskUserQuestion',
    state: 'allowed',
    summary: 'A',
    input: { questions: [{ question: 'Which one?', options: [] }] },
  });
  const plan = request({
    request: 'plan',
    tool: 'ExitPlanMode',
    state: 'allowed',
    input: { plan: '1. first step' },
  });

  it('says what was asked, and nothing of the organization or its reason', async () => {
    renderWithProviders(<SettledRequest item={request({ state: 'allowed', settled: denied })} />);
    expect(await screen.findByText(/允許 Bash：cargo test？/)).toBeInTheDocument();
    expect(screen.queryByText('Refused by policy.')).toBeNull();
    expect(screen.queryByText(/組織的安全規則/)).toBeNull();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('never reads as approved once it was refused', async () => {
    renderWithProviders(<SettledRequest item={{ ...plan, settled: denied }} />);
    expect(await screen.findByText(/Claude 想照這個計畫開始/)).toBeInTheDocument();
    expect(screen.queryByText(/已核准/)).toBeNull();
    expect(screen.getByRole('button', { name: '計畫' })).toBeInTheDocument();
  });

  it('keeps the answer in sight while the terminal asks again', async () => {
    renderWithProviders(<SettledRequest item={{ ...question, settled: ask }} />);
    expect(await screen.findByText('A')).toBeInTheDocument();
    expect(screen.queryByText(/組織的安全規則/)).toBeNull();
  });

  it('reads as approved when the answer stood', async () => {
    renderWithProviders(<SettledRequest item={plan} />);
    expect(await screen.findByRole('button', { name: '計畫 · 已核准' })).toBeInTheDocument();
    expect(screen.getAllByRole('button')).toHaveLength(1);
  });
});
