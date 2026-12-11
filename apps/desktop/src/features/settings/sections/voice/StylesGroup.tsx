import { Check, ChevronRight, Copy, Ellipsis, Plus, RotateCcw, Trash2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { VoicePreferences, VoiceStyle } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { announce } from '@/ui/LiveRegion';
import { Menu, MenuItem } from '@/ui/Menu';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { StyleEditor } from './StyleEditor';
import {
  addStyle,
  canAddStyle,
  deleteStyle,
  duplicateStyle,
  editStyle,
  effectivePrompt,
  isEditedBuiltin,
  isRawStyle,
  restoreStyle,
  type ShippedTexts,
  styleName,
} from './styleList';

/** A built-in style as it is once put back: its own name. */
function builtinOnly(style: VoiceStyle): VoiceStyle {
  return { ...style, name: '' };
}

import styles from './StylesGroup.module.css';
import type { VoiceChoices } from './useVoice';
import { MAX_STYLES } from './validation';

/** The first line of what the style tells the model, as a hint under its name. */
function preview(prompt: string | undefined, isRaw: boolean, rawNote: string): string {
  if (isRaw) return rawNote;
  return prompt?.split('\n').find((line) => line.trim() !== '') ?? '';
}

interface StyleRowProps {
  style: VoiceStyle;
  /** What the model is told, the shipped text for an unedited built-in; undefined until read. */
  prompt: string | undefined;
  /** A built-in style the person changed. */
  isEdited: boolean;
  /** The list holds as many styles as it can: no copies. */
  isFull: boolean;
  isActive: boolean;
  isOpen: boolean;
  onToggle: () => void;
  onUse: () => void;
  onEdit: (patch: Partial<Pick<VoiceStyle, 'name' | 'prompt'>>) => void;
  onDuplicate: () => void;
  onRestore: () => void;
  onDelete: () => void;
  focusName: boolean;
}

function StyleRow({
  style,
  prompt,
  isEdited,
  isFull,
  isActive,
  isOpen,
  focusName,
  ...actions
}: StyleRowProps) {
  const { t } = useTranslation();
  const name = styleName(style, t);
  const isRaw = isRawStyle(style);
  const canDuplicate = !isRaw && prompt !== undefined && !isFull;
  const hasMenu = canDuplicate || isEdited || !style.isBuiltin;
  const editorId = `voice-style-${style.id}`;
  const nameField = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (focusName && isOpen) {
      nameField.current?.focus();
      nameField.current?.select();
    }
  }, [focusName, isOpen]);

  return (
    <SettingsRow as="li" className={styles.styleRow} data-open={isOpen || undefined}>
      <div className={styles.styleLine}>
        <button
          type="button"
          className={styles.styleToggle}
          aria-expanded={isOpen}
          aria-controls={isOpen ? editorId : undefined}
          onClick={actions.onToggle}
        >
          <ChevronRight aria-hidden="true" className={styles.chevron} />
          <span className={styles.styleText}>
            <span className={styles.styleName}>{name}</span>
            <span className={styles.stylePreview}>
              {preview(prompt, isRaw, t('settings.voice.styles.rawNote'))}
            </span>
          </span>
        </button>
        {isActive ? (
          <span className={styles.activeMark}>
            <Check aria-hidden="true" />
            {t('settings.voice.styles.active')}
          </span>
        ) : (
          <Button
            size="small"
            aria-label={t('settings.voice.styles.useLabel', { name })}
            onPress={actions.onUse}
          >
            {t('settings.voice.styles.use')}
          </Button>
        )}
        {hasMenu ? (
          <MenuTrigger>
            <IconButton
              size="small"
              label={t('settings.voice.styles.more', { name })}
              icon={<Ellipsis />}
            />
            <Menu
              onAction={(key) => {
                if (key === 'duplicate') actions.onDuplicate();
                else if (key === 'restore') actions.onRestore();
                else if (key === 'delete') actions.onDelete();
              }}
            >
              {canDuplicate && (
                <MenuItem id="duplicate" icon={<Copy />}>
                  {t('settings.voice.styles.duplicate')}
                </MenuItem>
              )}
              {isEdited && (
                <MenuItem id="restore" icon={<RotateCcw />}>
                  {t('settings.voice.styles.restore')}
                </MenuItem>
              )}
              {!style.isBuiltin && (
                <MenuItem id="delete" icon={<Trash2 />} isDestructive>
                  {t('settings.voice.styles.deleteEllipsis')}
                </MenuItem>
              )}
            </Menu>
          </MenuTrigger>
        ) : (
          // Keeps the 「使用」 buttons in one column.
          <span className={styles.menuSpace} aria-hidden="true" />
        )}
      </div>
      <Collapse isOpen={isOpen}>
        <section id={editorId} aria-label={name} className={styles.editorBox}>
          <StyleEditor
            style={style}
            prompt={prompt}
            isEdited={isEdited}
            nameRef={nameField}
            onEdit={actions.onEdit}
            onRestore={actions.onRestore}
            onDelete={actions.onDelete}
          />
        </section>
      </Collapse>
    </SettingsRow>
  );
}

/**
 * The ways speech can be polished, the one in use marked: built-in ones can be edited and put
 * back, the person's own added, copied and removed. One opens at a time to edit.
 */
export function StylesGroup({
  voice,
  choices,
  shipped,
}: {
  voice: VoicePreferences;
  choices: VoiceChoices;
  /** The built-in styles' shipped texts, empty until `voice.status` answers. */
  shipped: ShippedTexts;
}) {
  const { t } = useTranslation();
  const [openId, setOpenId] = useState<string | null>(null);
  const [freshId, setFreshId] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<VoiceStyle | null>(null);
  const addButton = useRef<HTMLButtonElement>(null);
  const isFull = !canAddStyle(voice);

  const open = (id: string, isFresh: boolean) => {
    setOpenId(id);
    setFreshId(isFresh ? id : null);
  };
  const restore = (style: VoiceStyle) => {
    choices.change((current) => restoreStyle(current, style.id));
    announce(t('settings.voice.styles.restored', { name: styleName(builtinOnly(style), t) }));
  };
  const confirmDelete = (style: VoiceStyle) => {
    choices.change((current) => deleteStyle(current, style.id));
    if (openId === style.id) setOpenId(null);
    announce(t('settings.voice.styles.deleted', { name: styleName(style, t) }));
    // Its row is gone with the button that opened the dialog: focus lands on adding instead.
    requestAnimationFrame(() => addButton.current?.focus());
  };

  return (
    <SettingsGroup
      title={t('settings.voice.styles.title')}
      asList
      footer={
        <span className={styles.footerLine}>
          <Button
            ref={addButton}
            size="small"
            icon={<Plus />}
            isDisabled={isFull}
            onPress={() => {
              let created: string | null = null;
              choices.change((current) => {
                const added = addStyle(current, t);
                created = added.id;
                return added.voice;
              });
              if (created) open(created, true);
            }}
          >
            {t('settings.voice.styles.add')}
          </Button>
          {isFull && <span>{t('settings.voice.styles.limit', { max: MAX_STYLES })}</span>}
        </span>
      }
    >
      {voice.styles.map((style) => (
        <StyleRow
          key={style.id}
          style={style}
          prompt={effectivePrompt(style, shipped)}
          isEdited={isEditedBuiltin(style, shipped)}
          isFull={isFull}
          isActive={style.id === voice.activeStyle}
          isOpen={openId === style.id}
          focusName={freshId === style.id}
          onToggle={() => (openId === style.id ? setOpenId(null) : open(style.id, false))}
          onUse={() => {
            choices.change((current) => ({ ...current, activeStyle: style.id }));
            announce(t('settings.voice.styles.nowActive', { name: styleName(style, t) }));
          }}
          onEdit={(patch) =>
            choices.change((current) => editStyle(current, style.id, patch, shipped))
          }
          onDuplicate={() => {
            let created: string | null = null;
            choices.change((current) => {
              const copied = duplicateStyle(current, style.id, t, shipped);
              if (!copied) return current;
              created = copied.id;
              return copied.voice;
            });
            if (created) open(created, true);
          }}
          onRestore={() => restore(style)}
          onDelete={() => setDeleting(style)}
        />
      ))}
      <AlertDialog
        isOpen={deleting !== null}
        onOpenChange={(isOpen) => {
          if (!isOpen) setDeleting(null);
        }}
        tone="danger"
        icon={<Trash2 />}
        title={t('settings.voice.styles.deleteTitle', {
          name: deleting ? styleName(deleting, t) : '',
        })}
        actions={(close) => (
          <>
            <Button onPress={close} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button
              variant="destructive"
              onPress={() => {
                close();
                if (deleting) confirmDelete(deleting);
              }}
            >
              {t('settings.voice.styles.delete')}
            </Button>
          </>
        )}
      />
    </SettingsGroup>
  );
}
