import { MenuSection } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ChatMenuItem, ChatMenuSeparator } from '../kit/ChatMenu';
import { useIsSwitchingSubSessions } from './subSessionSwitch';
import { type RunsOn, targetOf } from './subSessionWords';

export const SUB_SESSIONS_ROW = ':sub-sessions';

/**
 * 「子對話也用這個」: the open sub-sessions that run with something else go on with this. A turn of
 * the conversation's own holds up none of them, so the row can be pressed during one.
 */
export function SubSessionsRow({
  tabId,
  count,
  runsOn,
  isSwitchingItself,
}: {
  tabId: string;
  count: number;
  runsOn: RunsOn;
  /** The conversation's own model or effort is on its way, and may yet be refused. */
  isSwitchingItself: boolean;
}) {
  const { t } = useTranslation();
  const isUnderWay = useIsSwitchingSubSessions(tabId);
  const label = t('chat.model.subSessions.label');
  const hint = isSwitchingItself
    ? t('chat.model.subSessions.ownSwitch')
    : isUnderWay
      ? t('chat.model.subSessions.underWay')
      : undefined;
  return (
    <>
      <ChatMenuSeparator />
      <MenuSection aria-label={label} selectionMode="none">
        <ChatMenuItem
          id={SUB_SESSIONS_ROW}
          label={label}
          description={t('chat.model.subSessions.detail', { count, target: targetOf(runsOn) })}
          isDisabled={hint !== undefined}
          hint={hint}
        />
      </MenuSection>
    </>
  );
}
