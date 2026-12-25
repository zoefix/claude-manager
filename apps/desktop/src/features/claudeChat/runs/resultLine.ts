// The one line of an output worth showing beside its call: what a test run or a build came to. A
// rule of thumb, as nothing marks that line: the last one that speaks of a result, else the last
// one that says anything.
import { ansiPlainText, parseAnsi } from '../tools/ansi';
import { isNotGiven } from '../tools/hostCommand';

/** The end of an output is where its result is, and all that is read of it. */
const TAIL_CHARS = 4000;
const TAIL_LINES = 14;
const MAX_CHARS = 200;

const TELLS =
  /\b(?:pass(?:ed)?|fail(?:ed|ures?)?|errors?|warnings?|ok|finished|success(?:ful(?:ly)?)?|built|compiled|exited?|total|found)\b|通过|失败|错误|完成|成功/i;
const TELLS_FAILURE =
  /\b(?:fail(?:ed|ures?)?|\w*error|panicked|fatal|denied|not found)\b|失败|错误/i;
/** Rules, brackets alone, and clocks: nothing a person looks for. */
const NOISE = /^(?:[\s\-=─━_*·.•│┃|{}[\](),:;]*|(?:start at|duration|time|real|user|sys)\b.*)$/i;
/** A progress bar drawn in letters; the numbers beside it say the same. */
const BAR = /\[[=#\-_.>█░▓ ]{2,}\]/g;
/** What the computer's own tools put before an output. */
const HEADERS =
  /^(?:(?:exit code -?\d+|timed out after|job \S+:|started job \S+).*|stdout:|stderr:|\(no (?:new )?output\))$/i;

function tailLines(output: string): string[] {
  const tail = output.length > TAIL_CHARS ? output.slice(-TAIL_CHARS) : output;
  return ansiPlainText(parseAnsi(tail))
    .split('\n')
    .map((line) => line.replace(BAR, ' ').replace(/\s+/g, ' ').trim())
    .filter((line) => !NOISE.test(line) && !HEADERS.test(line))
    .slice(-TAIL_LINES);
}

/** The line that says how it went; '' for no output, or for one only programs read. */
export function resultLine(output: string, isFailed = false): string {
  if (output.trimStart().startsWith('{') || output.trimStart().startsWith('[{')) return '';
  if (isNotGiven(output)) return '';
  const lines = tailLines(output);
  const telling =
    (isFailed ? lines.findLast((line) => TELLS_FAILURE.test(line)) : undefined) ??
    lines.findLast((line) => TELLS.test(line)) ??
    lines.at(-1) ??
    '';
  return telling.length > MAX_CHARS ? `${telling.slice(0, MAX_CHARS)}…` : telling;
}

/** The first thing it says: of a command that never ran, which one or why. */
export function firstLine(output: string): string {
  const head = ansiPlainText(parseAnsi(output.trimStart().slice(0, TAIL_CHARS)));
  return head.split('\n')[0]?.trim().slice(0, MAX_CHARS) ?? '';
}

/** The last thing an output says, whatever it is: how far a build has come. */
export function lastLine(output: string): string {
  return tailLines(output).at(-1)?.slice(0, MAX_CHARS) ?? '';
}
