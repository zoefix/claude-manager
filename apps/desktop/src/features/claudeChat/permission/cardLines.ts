// What the daemon itself says on a card of Codex's (`cm-chat`'s `codex/approval/line.rs`), or on
// one it puts up on its own (`ownLines.ts`): each line in Chinese, for whoever shows it as it is,
// and by a code with its values, said here in the person's language. They are what a person goes by
// before saying yes, so a code this version has no words for, or one without the values it needs,
// is shown in the daemon's own words.
import type { TFunction } from 'i18next';
import { isRecord } from '../wireValues';
import { folderName } from './folderName';
import { cardWords, isOwnLine } from './ownLines';

export interface CardLine {
  /** None for words that are not the daemon's own: what a tool says of itself. */
  code?: string;
  params: Readonly<Record<string, unknown>>;
  /** The line in Chinese, as it also stands on the card. */
  text: string;
  /** `said`: among what is said of the request. Else where on the card its `text` stands. */
  place: 'said' | 'subject' | 'detail';
}

type Params = CardLine['params'];

/** What a person must know before they say yes: it stands out among what is said. */
const TELLING: ReadonlySet<string> = new Set([
  'codex_card_outside_sandbox',
  'codex_card_more_permissions',
  'codex_card_command_unknown',
  'codex_card_changes_unknown',
  'codex_card_deletes',
  'codex_card_moves',
  'codex_card_opens_folder',
]);
/** What it means to allow it from now on: it belongs with the button that does so. */
const OF_THE_RULE: ReadonlySet<string> = new Set([
  'codex_card_rule_same',
  'codex_card_rule_prefix',
]);

function readLine(value: unknown): CardLine | null {
  if (!isRecord(value) || typeof value.text !== 'string') return null;
  const { code, in: place = 'said' } = value;
  if (place !== 'said' && place !== 'subject' && place !== 'detail') return null;
  return {
    ...(typeof code === 'string' && code !== '' ? { code } : {}),
    params: isRecord(value.params) ? value.params : {},
    text: value.text,
    place,
  };
}

/** The lines of a card; none at all when one cannot be read, so that none goes missing unseen. */
export function readCardLines(value: unknown): readonly CardLine[] | null {
  if (!Array.isArray(value) || value.length === 0) return null;
  const lines = value.map(readLine);
  return lines.every((line) => line !== null) ? lines : null;
}

/** Whether a card is one the daemon itself put up: the agent knows nothing of it. */
export function isDaemonsOwn(lines: readonly CardLine[]): boolean {
  return lines.length > 0 && lines.every(isOwnLine);
}

const wordOf = (value: unknown) => (typeof value === 'string' && value !== '' ? value : null);

/** Who asks, as a sentence begins: the conversation itself, or one of its subagents. */
export function whoAsks(agent: unknown, t: TFunction): string {
  if (typeof agent !== 'string') return t('codex.chat.who.self');
  return agent === '' ? t('codex.chat.who.subagent') : t('codex.chat.who.named', { name: agent });
}

/** Names of files: the first of them, and how many there are where not all are named. */
function filesOf({ files, count }: Params, t: TFunction): string | null {
  if (!Array.isArray(files) || files.length === 0) return null;
  if (!files.every((name) => typeof name === 'string')) return null;
  const named = files.join(t('chat.permission.subjectSeparator'));
  const more = typeof count === 'number' ? count - files.length : 0;
  return more > 0
    ? t('codex.chat.card.andMore', { files: named, count: files.length + more })
    : named;
}

/** The line in the words this version has for its code; null where it has none that fit. */
function worded({ code, params }: CardLine, t: TFunction): string | null {
  const who = whoAsks(params.agent, t);
  const always = t('chat.permission.remember');
  const command = wordOf(params.command);
  const path = wordOf(params.path);
  switch (code) {
    case 'codex_card_runs':
      return t('codex.chat.card.runs', { who });
    case 'codex_card_types':
      return command
        ? t('codex.chat.card.typesInto', { who, command })
        : t('codex.chat.card.types', { who });
    case 'codex_card_connects': {
      const host = wordOf(params.host);
      const protocol = wordOf(params.protocol);
      if (!host) return null;
      return protocol
        ? t('codex.chat.card.connectsOver', { who, host, protocol })
        : t('codex.chat.card.connects', { who, host });
    }
    case 'codex_card_outside_sandbox':
      return t('codex.chat.card.withoutLimits');
    case 'codex_card_more_permissions':
      return t('codex.chat.card.morePermissions');
    case 'codex_card_command_unknown':
      return t('codex.chat.card.commandUnknown');
    case 'codex_card_reason': {
      const reason = wordOf(params.reason);
      return reason && t('codex.chat.card.reason', { reason });
    }
    case 'codex_card_rule_same':
      return t('codex.chat.card.ruleSame', { always });
    case 'codex_card_rule_prefix':
      return command && t('codex.chat.card.rulePrefix', { always, command });
    case 'codex_card_edits':
      return t('codex.chat.card.edits', { who });
    case 'codex_card_changes_unknown':
      return t('codex.chat.card.changesUnknown');
    case 'codex_card_deletes': {
      const files = filesOf(params, t);
      return files && t('codex.chat.card.deletes', { files });
    }
    case 'codex_card_moves': {
      const files = filesOf(params, t);
      return files && t('codex.chat.card.moves', { files });
    }
    case 'codex_card_opens_folder': {
      const folder = wordOf(params.folder);
      return folder && t('codex.chat.card.opensFolder', { folder: folderName(folder) });
    }
    case 'codex_card_uses_tool':
      return t('codex.chat.card.usesTool', { who });
    case 'codex_card_files':
      return filesOf(params, t);
    case 'codex_card_file_added':
      return path && `${path}\n${t('codex.chat.card.fileAdded')}`;
    case 'codex_card_file_deleted':
      return path && `${path}\n${t('codex.chat.card.fileDeleted')}`;
    case 'codex_card_file_moved': {
      const to = wordOf(params.to);
      return path && to && `${path}\n${t('codex.chat.card.fileMoved', { to })}`;
    }
    default:
      return null;
  }
}

export const lineText = (line: CardLine, t: TFunction): string => worded(line, t) ?? line.text;

export interface SaidLine {
  text: string;
  isTelling: boolean;
}

/** What is said of the request, a sentence a line; what an "always" would mean is `ruleWords`. */
export function saidLines(lines: readonly CardLine[], t: TFunction): readonly SaidLine[] {
  return lines
    .filter((line) => line.place === 'said' && !OF_THE_RULE.has(line.code ?? ''))
    .map((line) => ({ text: lineText(line, t), isTelling: TELLING.has(line.code ?? '') }))
    .filter(({ text }) => text !== '');
}

/** What allowing it from now on would mean; null where the card has no such button. */
export function ruleWords(lines: readonly CardLine[], t: TFunction): string | null {
  const line = lines.find(({ code }) => OF_THE_RULE.has(code ?? ''));
  return line ? lineText(line, t) : null;
}

/** What the card is about, where the daemon put that in words. */
export function subjectWords(lines: readonly CardLine[], t: TFunction): string | null {
  const line = lines.find(({ place }) => place === 'subject');
  return line ? lineText(line, t) : null;
}

/** Where `line` stands in `text` from `from` on, at the start of a line; the subject on the first. */
function standsAt(text: string, { text: words, place }: CardLine, from: number): number {
  if (words === '') return -1;
  if (from === 0 && text.startsWith(words)) return 0;
  if (place === 'subject') return -1;
  const at = text.indexOf(`\n${words}`, from);
  return at < 0 ? -1 : at + 1;
}

/** All a card shows of the request, with what the daemon wrote in it said in their language. */
export function withLines(text: string, lines: readonly CardLine[], t: TFunction): string {
  let shown = '';
  let from = 0;
  // They stand in the order they are listed: none is looked for in what came before it.
  for (const line of lines) {
    const at = line.place === 'said' ? -1 : standsAt(text, line, from);
    if (at < 0) continue;
    shown += text.slice(from, at) + lineText(line, t);
    from = at + line.text.length;
  }
  return shown + text.slice(from);
}

const ASKED_BY = /^子代理(?:「(.+?)」)?问：/;

/**
 * Who asks a question, read back from its own words: the daemon gives the line by its code only
 * while the card waits, and what was asked and answered stays in the conversation.
 */
export function askerLine(question: string): CardLine | null {
  const [text, agent = ''] = ASKED_BY.exec(question) ?? [];
  return text ? { code: 'codex_card_asks', params: { agent }, text, place: 'said' } : null;
}

/** A card's first question, which begins with who asks it where that is a subagent. */
export function askedWords(question: string, lines: readonly CardLine[], t: TFunction): string {
  const line = lines.find(({ code }) => code === 'codex_card_asks');
  if (!line || !question.startsWith(line.text)) return cardWords(question, lines, t);
  const own = question.slice(line.text.length);
  return t('codex.chat.card.asks', { who: whoAsks(line.params.agent, t), question: own });
}
