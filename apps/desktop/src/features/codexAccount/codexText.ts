// An account's Codex in words.
import type { TFunction } from 'i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { currentLanguage } from '@/i18n';
import type { ErrorText } from '@/i18n/errorText';
import type { ApiError, CodexSignIn, InstanceView } from '@/ipc/types';
import type { StatusTone } from '@/ui/StatusDot';
import { besideCodex, codexStage, codexStatusOf, isComingUp } from './codexModel';

/** ChatGPT's plans by what `account/read` calls them, several of which are one to its members. */
const PLANS: Readonly<Record<string, string>> = {
  free: 'Free',
  go: 'Go',
  plus: 'Plus',
  pro: 'Pro',
  prolite: 'Pro',
  promax: 'Pro',
  team: 'Team',
  business: 'Business',
  self_serve_business_prolite: 'Business',
  self_serve_business_usage_based: 'Business',
  enterprise: 'Enterprise',
  ent26: 'Enterprise',
  hc_consumption: 'Enterprise',
  law: 'Enterprise',
  finserv: 'Enterprise',
  enterprise_cbp_automation: 'Enterprise',
  enterprise_cbp_usage_based: 'Enterprise',
  edu: 'Edu',
  edu_plus: 'Edu',
  edu_pro: 'Edu',
};

/** 「ChatGPT Plus」; only 「ChatGPT」 for a plan without a name here. */
export function planName(plan: string): string {
  const name = Object.hasOwn(PLANS, plan) ? PLANS[plan] : undefined;
  return name ? `ChatGPT ${name}` : 'ChatGPT';
}

/** Whose sign-in it is, or was; a key names nobody. Null where there is none. */
export function codexWho(t: TFunction, signIn: CodexSignIn): string | null {
  if (signIn.kind === 'ended') return signIn.email ?? t('codex.account.who.unnamed');
  if (signIn.kind !== 'signedIn') return null;
  if (signIn.isKey) return t('codex.account.who.key');
  return signIn.email ?? t('codex.account.who.unnamed');
}

export interface CodexStanding {
  title: string;
  detail?: string;
  /** Beside who it is, for a sign-in that names somebody. */
  state?: { text: string; tone: StatusTone };
}

/** That the others go on as they are, said by `key`; nothing in an account with Codex alone. */
export function othersText(
  t: TFunction,
  view: InstanceView,
  key: 'codex.account.setup.meanwhile' | 'codex.account.othersFine',
): string | undefined {
  const others = besideCodex(view).join(t('common.listSeparator'));
  return others ? t(key, { others }) : undefined;
}

/** What the card says once OpenAI would not renew the sign-in. */
export function codexEndedText(t: TFunction, view: InstanceView): string {
  const ended = t('codex.account.endedNotice', { name: view.instance.name });
  const others = othersText(t, view, 'codex.account.othersFine');
  return others ? `${ended}${currentLanguage() === 'en' ? ' ' : ''}${others}` : ended;
}

/** How the account's Codex stands: what matters first, then what it runs on. */
export function codexStanding(
  t: TFunction,
  view: InstanceView,
  isSigningIn: boolean,
): CodexStanding {
  const stage = codexStage(view);
  const { version, signIn } = codexStatusOf(view);
  const versionText = version ? t('codex.account.version', { version }) : undefined;
  const plan = signIn.kind === 'signedIn' && signIn.plan ? planName(signIn.plan) : undefined;
  const planAndVersion = [plan, versionText].filter(Boolean).join(' · ') || undefined;
  switch (stage) {
    case 'none':
    case 'failed':
      return { title: t('codex.account.setup.waiting') };
    case 'waiting':
      if (signIn.kind === 'leftBehind' && !isComingUp(view)) {
        return {
          title: t('codex.account.state.leftBehind'),
          detail: t('codex.account.setup.thenSignIn'),
        };
      }
      return isComingUp(view)
        ? {
            title: t('codex.account.setup.preparing'),
            detail: othersText(t, view, 'codex.account.setup.meanwhile'),
          }
        : { title: t('codex.account.setup.waiting'), detail: t('codex.account.setup.nextStart') };
    case 'installing':
      return {
        title: t('codex.account.setup.installing'),
        detail: othersText(t, view, 'codex.account.setup.meanwhile'),
      };
    case 'down':
      return {
        title: codexWho(t, signIn) ?? t('codex.account.setup.installed'),
        detail: planAndVersion,
      };
    case 'signedOut':
    case 'unsure':
      return {
        title: t(`codex.account.state.${isSigningIn ? 'signingIn' : stage}`),
        detail: versionText,
      };
    case 'leftBehind':
      return {
        title: t(`codex.account.state.${isSigningIn ? 'signingIn' : stage}`),
        detail: [t('codex.account.leftBehind'), versionText].filter(Boolean).join(' · '),
      };
    case 'signedIn':
    case 'ended': {
      const said = isSigningIn ? 'signingIn' : stage;
      return {
        title: codexWho(t, signIn) ?? '',
        detail: planAndVersion,
        state: {
          text: t(`codex.account.state.${said}`),
          tone: said === 'signedIn' ? 'ok' : said === 'ended' ? 'warn' : 'off',
        },
      };
    }
  }
}

const inOneLine = ({ title, hint }: ErrorText): string =>
  `${title}${currentLanguage() === 'en' ? '. ' : '。'}${hint}`;

/** What happened and what helps, in one line of text. */
export function codexErrorText(error: ApiError, view: InstanceView): string {
  return inOneLine(describeAccountError(error, view, currentLanguage()));
}

/**
 * What the account's settings add to a title that says Codex was not installed, or did not start.
 * The catalog's words for those two are for a conversation that could not open: its titles say
 * the same again, and one of its hints leads to the button right below.
 */
export function codexSetupErrorText(error: ApiError, view: InstanceView): string | undefined {
  if (error.code === 'codex_not_installed') return undefined;
  if (error.code !== 'codex_server_failed') return codexErrorText(error, view);
  return describeAccountError(error, view, currentLanguage()).hint;
}
