// What becomes of a card nobody answers any more. What was asked in passing stands in the
// conversation as its agent said it (`cm-chat`'s `codex/in_passing.rs`): each question, and an
// option a line under it.
import type { ItemBody, Question } from '@/gen/proto';

function asSaid({ text, options }: Question): string {
  return [text, ...options.map(({ label }) => `- ${label}`)].join('\n');
}

export function unanswered(body: Extract<ItemBody, { kind: 'card' }>): ItemBody {
  const { ask } = body;
  if (ask.kind !== 'question' || !ask.isInPassing) {
    return { ...body, state: { state: 'cancelled' } };
  }
  return { kind: 'assistant', text: ask.questions.map(asSaid).join('\n\n'), isStreaming: false };
}
