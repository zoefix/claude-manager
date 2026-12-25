// A turn in the preview in which Codex may not do all it tries: what a rule of the account's turns
// down waits on no card, and never runs (`cm-chat`'s `codex/rows/call.rs`).
import { askedTest, type CodexCall, edited, ran } from './codexCards';
import type { Step } from './codexSteps';

const PUSH = ran('git push origin main', '');

const NOTE: CodexCall = {
  name: 'mcp__notes__add_note',
  category: 'other',
  target: 'add_note',
  input: { title: '登入改好了', text: 'token 到期前 60 秒先更新。' },
  output: '',
};

/** One change of two files: the daemon tells of each by itself. */
function releases(folder: string): CodexCall[] {
  return [
    {
      name: 'Edit',
      category: 'edit',
      target: 'release.yml',
      input: {
        file_path: `${folder}/.github/workflows/release.yml`,
        old_string: 'on: workflow_dispatch',
        new_string: 'on: push',
      },
      output: '',
    },
    {
      name: 'Write',
      category: 'create',
      target: 'RELEASING.md',
      input: { file_path: `${folder}/RELEASING.md`, content: '每次推送都會發布新版本。\n' },
      output: '',
    },
  ];
}

export function turnedDownSteps(folder: string): Step[] {
  return [
    { kind: 'run', call: edited(folder) },
    { kind: 'turnDown', calls: releases(folder) },
    { kind: 'run', call: askedTest },
    { kind: 'turnDown', calls: [PUSH] },
    { kind: 'turnDown', calls: [NOTE] },
    {
      kind: 'say',
      text: '登入改好了，測試也都過了。發布設定、推送和筆記沒有獲准，我都沒有動。',
    },
  ];
}
