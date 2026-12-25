// A stand-in for Codex's own program in the mock's terminal: its box, a prompt, a short answer.
// Output text is program output, not interface copy.
import { tildePath } from '@/lib/paths';
import { BOLD, DIM, displayWidth, RESET } from './ansi';
import type { ProgramContext, ScriptProgram } from './program';

const NEWLINE = '\r\n';
const PROMPT = `${BOLD}›${RESET} `;
const ANSWER_MS = 700;

function boxed(rows: readonly string[]): string {
  const width = Math.max(...rows.map(displayWidth));
  const edge = '─'.repeat(width + 2);
  const lines = rows.map((row) => `│ ${row}${' '.repeat(width - displayWidth(row))} │`);
  return [`╭${edge}╮`, ...lines, `╰${edge}╯`].map((line) => DIM + line + RESET).join(NEWLINE);
}

/** `args` is what follows `codex`: `resume` and a session goes on with that conversation. */
export function createCodexProgram(
  context: ProgramContext,
  args: readonly string[],
): ScriptProgram {
  let line = '';
  let isLeaving = false;
  let disposed = false;
  const [command, session] = args;
  const write = (text: string) => {
    if (!disposed) context.write(text);
  };
  const prompt = () => write(NEWLINE + PROMPT);

  function say(): void {
    const words = line.trim();
    line = '';
    write(NEWLINE);
    if (words) context.schedule(ANSWER_MS, () => write(`• Done.${NEWLINE}${PROMPT}`));
    else write(PROMPT);
  }

  function key(input: string): void {
    if (input === '\x03') {
      if (isLeaving) {
        context.exit(0);
        return;
      }
      isLeaving = true;
      write(`${NEWLINE}${DIM}  ctrl + c again to quit${RESET}`);
      line = '';
      prompt();
      return;
    }
    isLeaving = false;
    if (input === '\r') say();
    else if (input === '\x7f' || input === '\b') {
      const removed = [...line].pop();
      if (removed === undefined) return;
      line = line.slice(0, -removed.length);
      write('\b \b'.repeat(displayWidth(removed)));
    } else if (input >= ' ') {
      line += input;
      write(input);
    }
  }

  return {
    start() {
      write(boxed(['>_ OpenAI Codex', '', `directory: ${tildePath(context.cwd)}`]));
      if (command === 'resume' && session) {
        write(`${NEWLINE}${NEWLINE}${DIM}  Resumed ${session}${RESET}`);
      }
      write(NEWLINE);
      prompt();
    },
    input(text) {
      if (disposed) return;
      if (text.startsWith('\x1b')) return;
      for (const character of text) key(character);
    },
    resize() {},
    dispose() {
      disposed = true;
    },
  };
}
