// Several calls next to each other that were turned down alike, in one line: 「沒有執行 git push」,
// 「沒有修改 3 個檔案」.
import type { TFunction } from 'i18next';
import { baseName } from '@/lib/paths';
import { notRun, notUsed, turnedDownTitle } from '../tools/turnedDown';
import { kindsOf } from './phrases';
import type { Stretch } from './stretches';
import { unique } from './unique';

/** The files that stayed as they were, by name. */
export function turnedDownFiles({ kinds }: Pick<Stretch, 'kinds'>): string[] {
  const files = kindsOf(kinds, 'turnedDown').flatMap((kind) =>
    kind.would === 'edit' ? [kind.file] : [],
  );
  return unique(files).map(baseName);
}

export function turnedDownLine(stretch: Pick<Stretch, 'kinds' | 'tools'>, t: TFunction): string {
  const [kind] = kindsOf(stretch.kinds, 'turnedDown');
  const [tool, another] = stretch.tools;
  if (!tool || !kind) return '';
  if (!another) return turnedDownTitle(tool, t);
  switch (kind.would) {
    case 'run':
      return notRun(kind.name, t);
    case 'edit': {
      const count = turnedDownFiles(stretch).length;
      return count > 1 ? t('codex.chat.turnedDown.files', { count }) : turnedDownTitle(tool, t);
    }
    case 'use':
      return notUsed(kind.name, t);
  }
}
