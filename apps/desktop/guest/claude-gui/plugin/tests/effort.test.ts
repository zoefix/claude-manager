import type { On } from 'claude-code';
import { type Engine, expect, test } from 'claude-code/testing';
import { effortIn } from '../hooks/effort.ts';
import { bridge } from './bridge.ts';

/** How long the plugin waits for a command's words after the run. */
const PRINT_WAIT_MS = 1000;

/** A row the CLI files in the main conversation for a command's output. */
function printer($: Engine) {
  let rows = 0;
  return (words: string) => {
    rows += 1;
    return $.session.append({
      message: {
        type: 'user',
        content: [{ type: 'text', text: `<local-command-stdout>${words}</local-command-stdout>` }],
      },
      door: 'command',
      origin: { kind: 'composer' },
      uuid: `row-${rows}`,
    });
  };
}

/** The CLI beneath: `/effort` sets a level it knows and turns down any other, in its own words. */
function cli(on: On, print: (words: string) => Promise<unknown>) {
  const runs: string[] = [];
  on('command.run', async (_, e) => {
    if (e.command !== 'effort') return { text: '' };
    runs.push(e.args);
    if (e.args === 'max') {
      await print('Set effort level to max (this session only): Maximum capability');
    } else if (/^(low|medium|high|xhigh)$/.test(e.args)) {
      await print(`Set effort level to ${e.args} (saved as your default for new sessions): …`);
    } else if (e.args === 'ultracode on') {
      await print('Ultracode on (this session only): dynamic workflows on every task.');
    } else {
      await print(`Unknown option: ${e.args}. Options: low, medium, high, xhigh, max, auto`);
    }
    return { text: '' };
  });
  return runs;
}

test('a switch from the view runs /effort and answers with the level the CLI set', async ($, on) => {
  const runs = cli(on, printer($));
  const view = bridge(on);

  await view.open($);
  await view.command({ type: 'switch_effort', requestId: 'm-1', level: 'max' });

  expect(runs).toEqual(['max']);
  expect(await view.sent('effort')).toEqual([
    // The row the CLI filed, as a typed `/effort` would be told, and then the answer.
    { kind: 'effort', requestId: null, level: 'max', text: '' },
    {
      kind: 'effort',
      requestId: 'm-1',
      level: 'max',
      text: 'Set effort level to max (this session only): Maximum capability',
    },
  ]);
  await view.close();
});

test('a level the CLI turns down is answered with no level and its words', async ($, on) => {
  cli(on, printer($));
  const view = bridge(on);

  await view.open($);
  await view.command({ type: 'switch_effort', requestId: 'm-2', level: 'extreme' });

  expect(await view.sent('effort')).toEqual([
    {
      kind: 'effort',
      requestId: 'm-2',
      level: null,
      text: 'Unknown option: extreme. Options: low, medium, high, xhigh, max, auto',
    },
  ]);
  await view.close();
});

test('a switch whose words never come still answers, with no level', async ($, on) => {
  cli(on, async () => {});
  const view = bridge(on);

  await view.open($);
  await view.command({ type: 'switch_effort', requestId: 'm-3', level: 'low' });
  await view.clock.advance(PRINT_WAIT_MS);

  expect(await view.sent('effort')).toEqual([
    { kind: 'effort', requestId: 'm-3', level: null, text: '' },
  ]);
  await view.close();
});

test('a blank level is refused without running /effort', async ($, on) => {
  const runs = cli(on, printer($));
  const view = bridge(on);

  await view.open($);
  await view.command({ type: 'switch_effort', requestId: 'm-4', level: '' });
  await view.command({ type: 'switch_effort', requestId: 'm-5', level: ' ' });
  await view.clock.advance(PRINT_WAIT_MS);

  expect(runs).toEqual([]);
  expect(await view.sent('effort')).toEqual([]);
  await view.close();
});

test('an /effort typed in the terminal is told to the view', async ($, on) => {
  const view = bridge(on);
  const print = printer($);

  await view.open($);
  await print('Set effort level to medium (saved as your default for new sessions): Balanced');
  await print('Effort level set to auto');

  expect(await view.sent('effort')).toEqual([
    { kind: 'effort', requestId: null, level: 'medium', text: '' },
    { kind: 'effort', requestId: null, level: 'auto', text: '' },
  ]);
  await view.close();
});

test('Ultracode is still switched with /effort, and now carries the CLI’s words', async ($, on) => {
  const runs = cli(on, printer($));
  const view = bridge(on);

  await view.open($);
  await view.command({ type: 'set_ultracode', isOn: true });

  expect(runs).toEqual(['ultracode on']);
  expect(await view.sent('ultracode')).toEqual([
    {
      kind: 'ultracode',
      isOn: true,
      text: 'Ultracode on (this session only): dynamic workflows on every task.',
    },
  ]);
  // Ultracode's words name no level.
  expect(await view.sent('effort')).toEqual([]);
  await view.close();
});

test('only the CLI’s word on a level set reads as one', () => {
  expect(effortIn('Set effort level to xhigh (saved as your default for new sessions): …')).toBe(
    'xhigh',
  );
  expect(effortIn('Effort level set to auto')).toBe('auto');
  expect(
    effortIn('Unknown option: bogus. Options: low, medium, high, xhigh, max, auto'),
  ).toBeNull();
  expect(effortIn('Ultracode on (this session only): dynamic workflows on every task.')).toBeNull();
  expect(effortIn('Set effort level to extreme')).toBeNull();
});
