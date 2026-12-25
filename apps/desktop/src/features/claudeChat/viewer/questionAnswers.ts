// A question card's answer as the daemon's engine takes it (`CardAnswer.question`): in the
// questions' order, the options picked by their labels and the person's own words apart. The card
// words each answer as the CLI takes it, labels joined by ", " with the person's own words last;
// this reads that back against the options the card offered.
import type { QuestionAnswer } from '@/gen/proto';
import { isRecord } from '../wireValues';

interface Asked {
  question: string;
  multiSelect: boolean;
  isSecret: boolean;
  labels: readonly string[];
}

const SEPARATOR = ', ';

function askedOf(input: unknown): Asked[] {
  const questions = isRecord(input) && Array.isArray(input.questions) ? input.questions : [];
  return questions.flatMap((entry): Asked[] => {
    if (!isRecord(entry) || typeof entry.question !== 'string') return [];
    const options = Array.isArray(entry.options) ? entry.options : [];
    const labels = options.flatMap((option) =>
      isRecord(option) && typeof option.label === 'string' ? [option.label] : [],
    );
    const { question, multiSelect, isSecret } = entry;
    return [{ question, multiSelect: multiSelect === true, isSecret: isSecret === true, labels }];
  });
}

/** The labels a multiple choice joined, longest first where one label holds the separator. */
function splitPicked(text: string, labels: readonly string[]): QuestionAnswer {
  const parts = text.split(SEPARATOR);
  const picked: string[] = [];
  let at = 0;
  while (at < parts.length) {
    let found = 0;
    for (let end = parts.length; end > at; end -= 1) {
      if (labels.includes(parts.slice(at, end).join(SEPARATOR))) {
        found = end - at;
        break;
      }
    }
    if (found === 0) break;
    picked.push(parts.slice(at, at + found).join(SEPARATOR));
    at += found;
  }
  const other = parts.slice(at).join(SEPARATOR).trim();
  return { labels: picked, ...(other ? { other } : {}) };
}

/**
 * The answers as the card's record reads until the daemon tells of them; `secret` stands for one
 * that is none of the record's.
 */
export function answersShown(
  input: unknown,
  answers: Readonly<Record<string, string>>,
  secret: string,
): string {
  const asked = askedOf(input);
  const isSecret = (text: string) => asked.some((one) => one.isSecret && one.question === text);
  return Object.entries(answers)
    .map(([question, answer]) => (isSecret(question) ? secret : answer))
    .join('、');
}

/** Each question's answer, in order, from what the card sent by question text. */
export function questionAnswersOf(
  input: unknown,
  answers: Readonly<Record<string, string>>,
): QuestionAnswer[] {
  return askedOf(input).map(({ question, multiSelect, labels }) => {
    const text = answers[question] ?? '';
    if (multiSelect) return splitPicked(text, labels);
    if (labels.includes(text)) return { labels: [text] };
    return text.trim() === '' ? { labels: [] } : { labels: [], other: text.trim() };
  });
}
