// What was said before in a conversation with Codex the preview takes up again. Its pictures are
// in Codex's own record, which gives them back one by one, and has lost one of them.
import type { ChatImage, ChatItem } from '@/gen/proto';
import { pastAgentItems } from './codexAgents';
import { answered, recorded, said } from './pastItems';

/** One pixel, where nothing can be drawn. */
const TINY =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

interface Shot {
  width: number;
  height: number;
  isDark: boolean;
}

const SHOTS: Readonly<Record<string, Shot>> = {
  'i-mock-before-0': { width: 1280, height: 800, isDark: false },
  'i-mock-after-0': { width: 1280, height: 800, isDark: false },
  'i-mock-after-1': { width: 1280, height: 800, isDark: true },
};
const LOST = 'i-mock-after-2';

const picture = (id: string): ChatImage => ({ id, mediaType: 'image/png', bytes: 0 });

export function olderCodexItems(): ChatItem[] {
  return [
    recorded(
      1,
      'u',
      said('登入逾時的時候只寫「出錯了」，要說清楚原因', [picture('i-mock-before-0')]),
    ),
    recorded(
      2,
      'a',
      answered('看到了：**逾時和密碼錯誤用的是同一句話**。我會分成兩句，各自說清楚該怎麼辦。'),
    ),
  ];
}

export function newestCodexItems(): ChatItem[] {
  const after = [...Object.keys(SHOTS).filter((id) => id.startsWith('i-mock-after')), LOST];
  return [
    recorded(3, 'u', said('改好以後長這樣，和設計稿比一下', after.map(picture))),
    recorded(4, 'a', answered('和設計稿一致。深色模式的對比也夠，按鈕的字可以再大一點。')),
    ...pastAgentItems(),
    recorded(5, 'u', said('好，按鈕的字改成 14 px')),
    recorded(6, 'a', answered('改好了，只動了 `src/login.css` 的一行。')),
  ];
}

/** A window with a message in the middle, as somebody would take a picture of it. */
function drawn({ width, height, isDark }: Shot): string {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const pen = canvas.getContext('2d');
  if (!pen) return TINY;
  const block = (color: string, x: number, y: number, w: number, h: number, round = 0) => {
    pen.fillStyle = color;
    pen.beginPath();
    pen.roundRect(x, y, w, h, round);
    pen.fill();
  };
  const [page, side, card, words, quiet] = isDark
    ? ['#1c1c1f', '#26262b', '#323238', '#f1f1f3', '#8d8d96']
    : ['#f4f4f6', '#e6e6ea', '#ffffff', '#2b2b30', '#a2a2ab'];
  block(page, 0, 0, width, height);
  block(side, 0, 0, width * 0.22, height);
  for (let line = 0; line < 6; line += 1) {
    block(quiet, width * 0.03, 90 + line * 46, width * (0.1 + (line % 3) * 0.025), 14, 7);
  }
  const [left, top, wide] = [width * 0.38, height * 0.3, width * 0.46];
  block(card, left, top, wide, height * 0.36, 22);
  block(words, left + 40, top + 44, wide * 0.5, 22, 11);
  block(quiet, left + 40, top + 92, wide * 0.78, 14, 7);
  block(quiet, left + 40, top + 122, wide * 0.6, 14, 7);
  block('#4f7cff', left + wide - 180, top + height * 0.36 - 76, 140, 44, 12);
  return canvas.toDataURL('image/png').replace(/^data:[^,]*,/, '');
}

/** The picture `id` out of the record, in base64; null for one that is not in it. */
export function pastPicture(id: string): string | null {
  const shot = SHOTS[id];
  return shot ? drawn(shot) : null;
}
