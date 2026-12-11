import { expect, it } from 'vitest';
import { readDigest } from './digest';

const head = '[Crew board] Claude Manager brings you posts from the goal’s board.';
const block =
  '<<<post p1-ab kind=warning from="後端" task=t00003 thread=h1>>>\nAPI changed\n<<<end p1-ab>>>';

it.each([
  '2 more posts for you are on the board: board (op read) gives them.',
  // A member without the `board` tool.
  '2 more posts for you are on the board: they come in the next digest.',
])('counts the posts left for the next one: %s', (line) => {
  const read = readDigest(`${head}\n\n${block}\n\n${line}`);
  expect(read?.more).toBe(2);
  expect(read?.posts).toHaveLength(1);
});
