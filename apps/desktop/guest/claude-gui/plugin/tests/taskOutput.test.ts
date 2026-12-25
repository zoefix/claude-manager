import type { On } from 'claude-code';
import { expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const FILE = '/tmp/claude/tasks/bash_7.output';
const READ = { type: 'read_task_output', task: 'bash_7' };
const BUILD = { tool: 'Bash', command: 'npm run build', run_in_background: true };
/** The answer when nothing is left to read: the app waits for one either way. */
const NOTHING = { kind: 'task_output', task: 'bash_7', text: '', isUnreadable: true };

/**
 * Beneath the plugin, Bash sends its command to the background and `tail` reads what the command
 * wrote; null once its file is gone.
 */
function background(on: On, outputPath: string | undefined = FILE) {
  let written: string | null = '';
  on('tool.call', { tool: 'Bash' }, () => ({
    result: {
      stdout: '',
      stderr: '',
      backgroundTaskId: 'bash_7',
      backgroundOutputPath: outputPath,
    },
    text: 'Command running in background with ID: bash_7.',
  }));
  on('prompt.submit', (_, e) => ({ text: e.text }));
  on('process.run', (_, e) => {
    const isThere = e.argv[0] === 'tail' && e.argv.at(-1) === FILE && written !== null;
    return {
      value: {
        exitCode: isThere ? 0 : 1,
        stdout: isThere ? (written ?? '') : '',
        stderr: '',
        isStdoutTruncated: false,
        isStderrTruncated: false,
      },
    };
  });
  return {
    write: (text: string | null) => {
      written = text;
    },
  };
}

test('a look at a command’s output is answered when its file is gone too', async ($, on) => {
  const view = bridge(on);
  const output = background(on);

  await view.open($);
  await $.tool.call(BUILD);
  await view.command(READ);
  output.write('step 1\n');
  await view.command(READ);
  output.write(null);
  await view.command(READ);

  expect(await view.sent('task_output')).toEqual([
    { kind: 'task_output', task: 'bash_7', text: '' },
    { kind: 'task_output', task: 'bash_7', text: 'step 1\n' },
    NOTHING,
  ]);
  await view.close();
});

test('so is one at a task no call named a file for, or that has ended', async ($, on) => {
  const view = bridge(on);
  const output = background(on);

  await view.open($);
  await view.command(READ);
  await $.tool.call(BUILD);
  output.write('done\n');
  await $.prompt.submit({
    text: '<task-notification><task-id>bash_7</task-id><status>completed</status></task-notification>',
    wait: false,
    isMeta: true,
    origin: { kind: 'task-notification' },
  });
  await view.command(READ);

  expect(await view.sent('task_output', 'task_end')).toEqual([
    NOTHING,
    expect.objectContaining({ kind: 'task_end', task: 'bash_7', result: 'done\n' }),
    NOTHING,
  ]);
  await view.close();
});
