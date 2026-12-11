import { beforeAll, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { mergeNote } from './mergeNote';
import notes from './mergeNotes.json';

const t = i18n.t.bind(i18n);

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

const secrets = (more: string) => `看起來像機密的檔案沒有提交，留在原處：${more}`;

it('names the files that look like secrets in the person’s language', () => {
  const [one, two, many] = notes.secrets.map((note) => mergeNote(note.reason, t));
  expect(one).toBe(secrets('.env'));
  expect(two).toBe(secrets('.env.local、certs/dev.pem'));
  expect(many).toBe(secrets(`${notes.secrets[2]?.leftOut.slice(0, 10).join('、')}，還有 2 個`));
});

it.each([
  [notes.committed.reason, '沒提交的修改已提交到分支 cm/a-t00001，分支留著'],
  [notes.unmerged.reason, '分支 cm/a-t00001 還有沒合併的提交，留著'],
  [notes.goesOn, '途中來了新訊息，任務接著做'],
  [notes.keptAsked, '關閉時要求保留'],
  [notes.locked, '工作資料夾被 git worktree lock 鎖住，所以留著'],
  [notes.paused, '所有工作都已暫停，恢復前不會合併'],
  [notes.verifying, '驗證員還沒給出結論：等它，或收掉驗證的審查任務再合併'],
  [notes.closing, 'Claude Manager 正在結束，現在不會合併'],
  [notes.handedAlready, '已經交給專案佇列了，等佇列處理，或撤回交件'],
  [notes.asksFirst, '這個專案交件前要先問你，等你來交件'],
])('says in the person’s language what came with a merge', (reason, words) => {
  expect(mergeNote(reason, t)).toBe(words);
});

it.each([...notes.others.map((note) => note.reason), 'git said something new'])(
  'shows what it has no words for as it came',
  (reason) => {
    expect(mergeNote(reason, t)).toBe(reason);
  },
);
