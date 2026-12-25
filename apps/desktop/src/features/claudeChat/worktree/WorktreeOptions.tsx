import { ChevronDown, CircleAlert } from 'lucide-react';
import { type KeyboardEvent, type RefObject, useId, useRef, useState } from 'react';
import {
  Button,
  Dialog,
  DialogTrigger,
  Group,
  Input,
  Label,
  Menu,
  MenuTrigger,
  TextField,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import { fieldStyles } from '@/ui/FieldParts';
import { showToast } from '@/ui/Toast';
import { afterOverlayCloses } from '../kit/afterOverlayCloses';
import { ChatButton } from '../kit/ChatButton';
import { ChatMenuItem, ChatPopover, menuClass } from '../kit/ChatMenu';
import { ChatTooltip } from '../kit/ChatTooltip';
import { ICON_XS } from '../kit/icons';
import { isComposing } from '../kit/isComposing';
import { focusMessageBox } from '../kit/messageBox';
import row from '../PromptFooter.module.css';
import { makesWorktrees } from '../provider';
import { useTabProvider } from '../tabProvider';
import styles from './WorktreeOptions.module.css';
import { addToIgnore, setWorktreeBase, setWorktreeName, skipIgnore } from './worktreeActions';
import { opensListed, type RepoInfo, type WorktreeBase } from './worktreeModel';
import { type NameProblem, nameProblem } from './worktreeName';
import { useTabWorktrees } from './worktreeStore';

/** Far past what a name may hold, so a long paste is told off rather than cut short unseen. */
const MAX_TYPED_CHARS = 200;

const NAME_PROBLEMS = {
  invalid: 'chat.worktree.start.nameInvalid',
  dots: 'chat.worktree.start.nameDots',
} as const satisfies Record<NameProblem, string>;

/** Where the new worktree branches from: the remote's default branch, or what is checked out. */
function BasePicker({
  tabId,
  base,
  repo,
  labelId,
}: {
  tabId: string;
  base: WorktreeBase;
  repo: RepoInfo | null;
  /** The row's own word for what the picker sets. */
  labelId: string;
}) {
  const { t } = useTranslation();
  const isItsDefault = makesWorktrees(useTabProvider(tabId));
  const fresh = repo?.defaultBranch
    ? t('chat.worktree.start.baseFresh', { branch: repo.defaultBranch })
    : t('chat.worktree.start.baseFreshUnknown');
  const current = repo?.branch ?? repo?.head ?? null;
  return (
    <MenuTrigger>
      <Button className={styles.base} aria-describedby={labelId}>
        {base === 'head' ? t('chat.worktree.start.baseHead') : fresh}
        <ChevronDown {...ICON_XS} className={styles.chevron} />
      </Button>
      <ChatPopover placement="bottom end" offset={4} width={280}>
        <Menu
          aria-label={t('chat.worktree.start.baseLabel')}
          className={menuClass}
          selectionMode="single"
          disallowEmptySelection
          selectedKeys={[base]}
          onAction={(key) => setWorktreeBase(tabId, key === 'head' ? 'head' : 'fresh')}
        >
          <ChatMenuItem
            id="fresh"
            label={fresh}
            description={t(
              !repo?.defaultBranch
                ? 'chat.worktree.start.baseFreshUnknownDetail'
                : isItsDefault
                  ? 'chat.worktree.start.baseFreshDetail'
                  : 'chat.worktree.start.baseFreshPlainDetail',
            )}
          />
          <ChatMenuItem
            id="head"
            label={t('chat.worktree.start.baseHead')}
            description={
              current ? t('chat.worktree.start.baseHeadDetail', { branch: current }) : undefined
            }
          />
        </Menu>
      </ChatPopover>
    </MenuTrigger>
  );
}

/** Asked once for a repository: worktrees not yet ignored show up in the main folder's status. */
function IgnoreReminder({ tabId, onAnswered }: { tabId: string; onAnswered: () => void }) {
  const { t } = useTranslation();
  const [isAdding, setIsAdding] = useState(false);
  const add = async () => {
    setIsAdding(true);
    const isAdded = await addToIgnore(tabId);
    setIsAdding(false);
    showToast(
      isAdded
        ? { title: t('chat.worktree.ignore.added'), tone: 'success' }
        : { title: t('chat.worktree.ignore.failed'), tone: 'error' },
    );
    onAnswered();
  };
  return (
    <div className={styles.reminder}>
      <p className={styles.reminderText}>{t('chat.worktree.ignore.text')}</p>
      <span className={styles.reminderActions}>
        <ChatButton size="small" isDisabled={isAdding} onPress={() => void add()}>
          {t('chat.worktree.ignore.add')}
        </ChatButton>
        <ChatButton
          size="small"
          variant="ghost"
          isDisabled={isAdding}
          onPress={() => {
            skipIgnore(tabId);
            onAnswered();
          }}
        >
          {t('chat.worktree.ignore.skip')}
        </ChatButton>
      </span>
    </div>
  );
}

/**
 * Beside the Worktree checkbox while it is on: what the worktree will be called and what its
 * branch will be, then where it starts from, in a popover over the row.
 */
export function WorktreeOptions({
  tabId,
  isOpen,
  onOpenChange,
  anchor,
  isTouched,
  onTouch,
}: {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** What the popover lines up with: the checkbox and this button together. */
  anchor: RefObject<HTMLElement | null>;
  /** The name was left or a send was tried: what is wrong with it is said from now on. */
  isTouched: boolean;
  onTouch: () => void;
}) {
  const { t } = useTranslation();
  const { repo, rows, name, base, needsIgnore } = useTabWorktrees(tabId);
  const nameInput = useRef<HTMLInputElement>(null);
  const hintId = useId();
  const baseId = useId();
  const label = t('chat.worktree.start.options');

  const trimmed = name.trim();
  const problem = isTouched ? nameProblem(trimmed) : null;
  const isExisting = nameProblem(trimmed) === null && opensListed(rows, trimmed);
  const preview = problem
    ? t(NAME_PROBLEMS[problem])
    : isExisting
      ? t('chat.worktree.start.nameExists')
      : trimmed
        ? t('chat.worktree.start.branchPreview', { name: trimmed })
        : t('chat.worktree.start.branchPreviewAuto');

  // Enter is done with the name: the message comes next.
  const onNameKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== 'Enter' || isComposing(event)) return;
    event.preventDefault();
    afterOverlayCloses(() => focusMessageBox(tabId));
    onOpenChange(false);
  };

  return (
    <DialogTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
      <ChatTooltip content={label} description={preview} isDisabled={isOpen}>
        <Button
          className={classNames(row.control, row.options)}
          aria-label={label}
          data-invalid={problem ? true : undefined}
        >
          {problem ? <CircleAlert {...ICON_XS} /> : <ChevronDown {...ICON_XS} />}
        </Button>
      </ChatTooltip>
      <ChatPopover triggerRef={anchor} placement="top start" offset={6} width={300}>
        <Dialog className={styles.panel} aria-label={label}>
          <TextField
            className={styles.name}
            aria-describedby={hintId}
            value={name}
            maxLength={MAX_TYPED_CHARS}
            isInvalid={problem !== null}
            onChange={(value) => setWorktreeName(tabId, value)}
          >
            <Label className={styles.label}>{t('chat.worktree.start.nameLabel')}</Label>
            <Group className={fieldStyles.box}>
              <Input
                ref={nameInput}
                className={fieldStyles.input}
                placeholder={t('chat.worktree.start.namePlaceholder')}
                autoFocus
                autoCapitalize="off"
                autoComplete="off"
                autoCorrect="off"
                spellCheck={false}
                onBlur={onTouch}
                onKeyDown={onNameKeyDown}
              />
            </Group>
          </TextField>
          <p id={hintId} className={styles.preview} data-tone={problem ? 'danger' : undefined}>
            {problem && <CircleAlert {...ICON_XS} className={styles.previewIcon} />}
            {preview}
          </p>
          <div className={styles.baseRow}>
            <span id={baseId} className={styles.label}>
              {t('chat.worktree.start.baseLabel')}
            </span>
            <BasePicker tabId={tabId} base={base} repo={repo} labelId={baseId} />
          </div>
          {needsIgnore && (
            <IgnoreReminder tabId={tabId} onAnswered={() => nameInput.current?.focus()} />
          )}
        </Dialog>
      </ChatPopover>
    </DialogTrigger>
  );
}
