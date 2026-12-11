import type { On } from 'claude-code';
import { type Engine, expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const STEP = {
  turnId: 't1',
  index: 0,
  model: 'claude-opus-5-5',
  effort: 'high' as const,
  messageCount: 1,
};
const RESPONSE = {
  turnId: 't1',
  index: 0,
  answer: 'OK',
  toolUses: [],
  stopReason: 'end_turn' as const,
  usage: null,
};
/** How long the plugin waits for `/model`'s words after the run. */
const PRINT_WAIT_MS = 1000;
const SWITCH = {
  from_model: 'claude-opus-5-5',
  to_model: 'claude-sonnet-5-5',
  requested_model: 'sonnet',
  source: 'command' as const,
  context_tokens: 0,
  prompt_cache_warm: false,
  cache_ttl: '5m' as const,
  estimated_cache_write_usd: 0,
  pricing: 'catalog' as const,
};

/**
 * The CLI beneath: `/model` switches the session's model, or refuses an unknown one, and files
 * what it printed as a row of the conversation, which `print` raises. The bridge reads `model`.
 */
function cli(on: On, print: (words: string) => Promise<unknown>) {
  const session = { model: 'claude-opus-5-5', runs: [] as { command: string; args: string }[] };
  on('command.run', async (_, e) => {
    session.runs.push({ command: e.command, args: e.args });
    if (e.command !== 'model') return { text: '' };
    if (e.args === 'sonnet') {
      session.model = 'claude-sonnet-5-5';
      await print('Set model to `Sonnet 5.5` and saved as your default for new sessions');
    } else {
      await print(`API error: 404 model ${e.args} not found · model not changed`);
    }
    return { text: '' };
  });
  return session;
}

/** A row the CLI appends to the main conversation, carrying a command's output. */
function printer($: Engine) {
  let rows = 0;
  return (words: string) => {
    rows += 1;
    return $.session.append({
      message: {
        type: 'system',
        name: 'local_command',
        content: [{ type: 'text', text: `<local-command-stdout>${words}</local-command-stdout>` }],
      },
      door: 'command',
      origin: { kind: 'composer' },
      uuid: `row-${rows}`,
    });
  };
}

test('a switch from the view runs /model and answers with the model now in force', async ($, on) => {
  const session = cli(on, printer($));
  const view = bridge(on, { model: () => session.model });

  await view.open($);
  await view.command({ type: 'switch_model', requestId: 'm-1', model: 'sonnet' });

  expect(session.runs).toEqual([{ command: 'model', args: 'sonnet' }]);
  expect(await view.sent('model')).toEqual([
    {
      kind: 'model',
      requestId: 'm-1',
      model: 'claude-sonnet-5-5',
      text: 'Set model to `Sonnet 5.5` and saved as your default for new sessions',
      isCacheWarm: false,
      contextTokens: 0,
    },
  ]);
  // The view hears its own switch from the answer; the run is no command of the conversation's.
  expect(await view.sent('command_output')).toEqual([]);
  await view.close();
});

test('a switch the CLI refuses answers with the model kept and the CLI’s reason', async ($, on) => {
  const session = cli(on, printer($));
  const view = bridge(on, { model: () => session.model });

  await view.open($);
  await view.command({ type: 'switch_model', requestId: 'm-2', model: 'nonexistent' });

  expect(await view.sent('model')).toEqual([
    {
      kind: 'model',
      requestId: 'm-2',
      model: 'claude-opus-5-5',
      text: 'API error: 404 model nonexistent not found · model not changed',
      isCacheWarm: false,
      contextTokens: 0,
    },
  ]);
  await view.close();
});

test('a switch whose words never come still answers, with the model in force', async ($, on) => {
  const session = cli(on, async () => {});
  const view = bridge(on, { model: () => session.model });

  await view.open($);
  await view.command({ type: 'switch_model', requestId: 'm-3', model: 'sonnet' });
  await view.clock.advance(PRINT_WAIT_MS);

  expect(await view.sent('model')).toEqual([
    {
      kind: 'model',
      requestId: 'm-3',
      model: 'claude-sonnet-5-5',
      text: '',
      isCacheWarm: false,
      contextTokens: 0,
    },
  ]);
  await view.close();
});

// X8DD9AT2: `/model` alone opens the CLI's menu, which holds the terminal until someone closes it.
test('a blank model is refused without running /model', async ($, on) => {
  const session = cli(on, printer($));
  const view = bridge(on, { model: () => session.model });

  await view.open($);
  await view.command({ type: 'switch_model', requestId: 'm-5', model: '' });
  await view.command({ type: 'switch_model', requestId: 'm-6', model: '  ' });
  await view.clock.advance(PRINT_WAIT_MS);

  expect(session.runs).toEqual([]);
  expect(await view.sent('model')).toEqual([]);
  await view.close();
});

test('a main request goes as the session made it: its model and its effort', async ($, on) => {
  const view = bridge(on);
  const sent: { model: string; effort?: unknown }[] = [];
  on('turn.start', (_, e) => ({ turnId: e.turnId }));
  // biome-ignore lint/correctness/useYield: the request beneath streams nothing here.
  on('turn.step', async function* (_, e) {
    sent.push({ model: e.model, effort: e.effort });
    return RESPONSE;
  });

  await view.open($);
  // What an older view would send to rewrite each request: nothing heeds it any more.
  await view.command({ type: 'set_effort', level: 'xhigh' });
  await $.turn.start({ text: 'Hello.', turnId: 't1' });
  const stream = $.turn.step(STEP);
  while (!(await stream.next()).done) {}

  expect(sent).toEqual([{ model: 'claude-opus-5-5', effort: 'high' }]);
  expect(await view.sent('step')).toEqual([
    { kind: 'step', model: 'claude-opus-5-5', effort: 'high' },
  ]);
  await view.close();
});

test('a switch made anywhere else is told to the view', async ($, on) => {
  const view = bridge(on);
  on('classic.PostModelSwitch', () => ({}));

  await view.open($);
  await $.classic.PostModelSwitch(SWITCH);

  expect(await view.sent('model')).toEqual([
    { kind: 'model', requestId: null, model: 'claude-sonnet-5-5', text: '' },
  ]);
  await view.close();
});

test('a command that fails does not stop the ones after it', async ($, on) => {
  on('config.list', () => ({ deny: 'Not for this plugin.' }));
  on('ui.log', () => ({ value: undefined }));
  const session = cli(on, async () => {});
  const view = bridge(on, { model: () => session.model });

  await view.open($);
  await view.command({ type: 'list_models' });
  await view.command({ type: 'switch_model', requestId: 'm-4', model: 'sonnet' });
  await view.clock.advance(PRINT_WAIT_MS);

  expect(await view.sent('models')).toEqual([]);
  expect(await view.sent('model')).toEqual([
    expect.objectContaining({ requestId: 'm-4', model: 'claude-sonnet-5-5' }),
  ]);
  await view.close();
});

test('a /fast the CLI turns down answers with the words it filed, as /model does', async ($, on) => {
  const print = printer($);
  on('command.run', async (_, e) => {
    if (e.command === 'fast') {
      await print('Fast mode unavailable: Fast mode has been disabled by your organization');
    }
    return { text: '' };
  });
  const view = bridge(on);

  await view.open($);
  await view.command({ type: 'set_fast', requestId: 'm-5', isOn: true });

  expect(await view.sent('fast')).toEqual([
    {
      kind: 'fast',
      requestId: 'm-5',
      isOn: true,
      text: 'Fast mode unavailable: Fast mode has been disabled by your organization',
      setting: false,
    },
  ]);
  await view.close();
});
