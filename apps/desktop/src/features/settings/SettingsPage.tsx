import { useParams } from '@tanstack/react-router';
import {
  Archive,
  Info,
  KeyRound,
  Link2,
  MessagesSquare,
  Mic,
  Package,
  Palette,
  SlidersHorizontal,
  Smartphone,
  SquareTerminal,
} from 'lucide-react';
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { UserAvatar } from '@/features/membership/UserAvatar';
import { PhoneRemoteSettings } from '@/features/phoneRemote/PhoneRemoteSettings';
import { useAuthStatus } from '@/ipc/queries';
import { canAnimate, motionDuration } from '@/lib/motion/tokens';
import { PageHeader } from '@/ui/PageHeader';
import { PageLayout } from '@/ui/PageLayout';
import styles from './SettingsPage.module.css';
import { isSettingsSection, SETTINGS_SECTIONS, type SettingsSection } from './sections';
import { AboutSettings } from './sections/AboutSettings';
import { AppearanceSettings } from './sections/AppearanceSettings';
import { AccountSettings } from './sections/account/AccountSettings';
import { BackupSettings } from './sections/BackupSettings';
import { CommandsSettings } from './sections/CommandsSettings';
import { ComponentsSettings } from './sections/ComponentsSettings';
import { ConversationsSettings } from './sections/ConversationsSettings';
import { GeneralSettings } from './sections/GeneralSettings';
import { SharePagesSettings } from './sections/SharePagesSettings';
import { SshSettings } from './sections/SshSettings';
import { VoiceSettings } from './sections/voice/VoiceSettings';

type Hue = 'blue' | 'purple' | 'pink' | 'green' | 'orange' | 'teal' | 'graphite';

const ICONS: Record<Exclude<SettingsSection, 'account'>, { icon: ReactNode; hue: Hue }> = {
  general: { icon: <SlidersHorizontal />, hue: 'graphite' },
  appearance: { icon: <Palette />, hue: 'blue' },
  voice: { icon: <Mic />, hue: 'orange' },
  commands: { icon: <SquareTerminal />, hue: 'purple' },
  ssh: { icon: <KeyRound />, hue: 'teal' },
  phone: { icon: <Smartphone />, hue: 'blue' },
  conversations: { icon: <MessagesSquare />, hue: 'green' },
  sharePages: { icon: <Link2 />, hue: 'pink' },
  components: { icon: <Package />, hue: 'orange' },
  backup: { icon: <Archive />, hue: 'teal' },
  about: { icon: <Info />, hue: 'graphite' },
};

const CONTENT: Record<SettingsSection, () => ReactNode> = {
  account: AccountSettings,
  general: GeneralSettings,
  appearance: AppearanceSettings,
  voice: VoiceSettings,
  commands: CommandsSettings,
  ssh: SshSettings,
  phone: PhoneRemoteSettings,
  conversations: ConversationsSettings,
  sharePages: SharePagesSettings,
  components: ComponentsSettings,
  backup: BackupSettings,
  about: AboutSettings,
};

/** A small colored tile per section; the account's is the person's own picture. */
function SectionTile({ id }: { id: SettingsSection }) {
  const { data: status } = useAuthStatus();
  if (id === 'account') {
    return <UserAvatar user={status?.user} size={22} className={styles.avatarTile} />;
  }
  return (
    <span className={styles.tile} data-hue={ICONS[id].hue} aria-hidden="true">
      {ICONS[id].icon}
    </span>
  );
}

export function SettingsPage() {
  const { t } = useTranslation();
  const params = useParams({ strict: false });
  const section: SettingsSection = isSettingsSection(params.section) ? params.section : 'general';
  const Content = CONTENT[section];
  const frame = useRef<HTMLDivElement>(null);
  const nav = useRef<HTMLElement>(null);
  const selection = useRef<HTMLSpanElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const shown = useRef(section);
  // The section just left fades out over the one arriving, then goes.
  const [current, setCurrent] = useState(section);
  const [leaving, setLeaving] = useState<SettingsSection | null>(null);
  if (current !== section) {
    setCurrent(section);
    setLeaving(canAnimate(frame.current) && motionDuration('micro') > 0 ? current : null);
  }
  const Leaving = leaving && leaving !== section ? CONTENT[leaving] : null;

  useEffect(() => {
    if (!leaving) return;
    const timer = setTimeout(() => setLeaving(null), motionDuration('micro') + 40);
    return () => clearTimeout(timer);
  }, [leaving]);

  // Arriving here focuses the page title, as every page does; this page manages it itself.
  useEffect(() => {
    const frameId = requestAnimationFrame(() =>
      frame.current
        ?.closest('#main')
        ?.querySelector<HTMLElement>('h1[data-page-title]')
        ?.focus({ preventScroll: true }),
    );
    return () => cancelAnimationFrame(frameId);
  }, []);

  // Another section is announced: focus moves to its title. Each section's address keeps its own
  // scroll position (PageLayout).
  useLayoutEffect(() => {
    if (shown.current === section) return;
    shown.current = section;
    heading.current?.focus({ preventScroll: true });
  }, [section]);

  // The selection glides to the current section; it is simply there the first time.
  useLayoutEffect(() => {
    const marker = selection.current;
    const link = nav.current?.querySelector<HTMLElement>(`[data-section="${section}"]`);
    if (!marker || !link || !nav.current) return;
    const top = link.getBoundingClientRect().top - nav.current.getBoundingClientRect().top;
    marker.style.setProperty('--selection-y', `${top}px`);
    if (!marker.hasAttribute('data-ready')) {
      marker.getBoundingClientRect();
      marker.setAttribute('data-ready', '');
    }
  }, [section]);

  return (
    <PageLayout header={<PageHeader title={t('settings.title')} />} className={styles.page}>
      <div ref={frame} className={styles.frame}>
        <nav ref={nav} className={styles.nav} aria-label={t('settings.nav')}>
          <span ref={selection} className={styles.selection} aria-hidden="true" />
          <ul className={styles.links}>
            {SETTINGS_SECTIONS.map((id) => (
              <li key={id}>
                <Link
                  href={`/settings/${id}`}
                  className={styles.link}
                  data-section={id}
                  aria-current={id === section ? 'page' : undefined}
                >
                  <SectionTile id={id} />
                  <span className={styles.label}>{t(`settings.sections.${id}`)}</span>
                </Link>
              </li>
            ))}
          </ul>
        </nav>
        <section
          className={styles.content}
          aria-labelledby="settings-section-title"
          data-focus-managed
        >
          <h2
            key={section}
            ref={heading}
            id="settings-section-title"
            className={styles.sectionTitle}
            tabIndex={-1}
          >
            {t(`settings.sections.${section}`)}
          </h2>
          <div className={styles.panes}>
            {Leaving && leaving && (
              <div key={leaving} className={styles.pane} data-leaving inert>
                <Leaving />
              </div>
            )}
            <div key={section} className={styles.pane}>
              <Content />
            </div>
          </div>
        </section>
      </div>
    </PageLayout>
  );
}
