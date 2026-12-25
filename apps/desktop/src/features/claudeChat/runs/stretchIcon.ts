import {
  FilePenLine,
  FileText,
  GitCommitHorizontal,
  Globe,
  Laptop,
  type LucideIcon,
  ScanSearch,
  Search,
  Trash2,
  Upload,
} from 'lucide-react';
import { toolIcon } from '../tools/toolIcon';
import type { LookKind } from './callKinds';
import { kindsOf } from './phrases';
import type { Stretch } from './stretches';
import { unique } from './unique';

const LOOK_ICONS: Readonly<Partial<Record<LookKind, LucideIcon>>> = {
  read: FileText,
  search: Search,
  web: Globe,
  page: Globe,
};

/** One picture for looks of one sort, else a look around. */
function lookIcon(stretch: Stretch): LucideIcon {
  const looks = unique(
    kindsOf(stretch.kinds, 'look').map(({ look }) => (look === 'page' ? 'web' : look)),
  );
  const [look] = looks as LookKind[];
  return (looks.length === 1 && look && LOOK_ICONS[look]) || ScanSearch;
}

/** The small picture at the head of a line of calls. */
export function stretchIcon(stretch: Stretch): LucideIcon {
  const [kind] = stretch.kinds;
  const [tool] = stretch.tools;
  switch (kind?.family) {
    case 'alone':
      if (kind.reason === 'delete') return Trash2;
      if (kind.reason === 'publish' && kind.command) {
        return kind.command.startsWith('git ') ? GitCommitHorizontal : Upload;
      }
      break;
    case 'follow':
      if (kind.onHost) return Laptop;
      break;
  }
  // Where it was done says more than what was: the computer itself is not the account's Linux.
  if (/^mcp__host__(?:run|job_)/.test(tool?.tool ?? '')) return Laptop;
  if (stretch.tools.length > 1) {
    if (kind?.family === 'edit') return FilePenLine;
    if (kind?.family === 'look') return lookIcon(stretch);
    if (kind?.family === 'turnedDown' && kind.would === 'edit') return FilePenLine;
  }
  return toolIcon(tool?.tool ?? '');
}
