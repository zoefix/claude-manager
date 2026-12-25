import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { getUiPreferences, rememberNewAccountProviders } from '@/app/uiPreferences';
import { PROVIDERS, providersOf, saidProviders } from '@/features/claudeChat/provider';
import { useCodexSupport } from '@/features/codexAccount/useCodexSupport';
import { saidInTest } from '@/features/proxies/testedFor';
import { toApiError } from '@/ipc/errors';
import { useInstanceMutation } from '@/ipc/mutations';
import { adoptReport, isFailing } from '@/ipc/proxyChecks';
import { useInstances, usePreferences, useProxies, useProxyReports } from '@/ipc/queries';
import {
  type ApiError,
  COLORS,
  type Color,
  type InstanceView,
  type Provider,
  type ProxyId,
} from '@/ipc/types';
import { claudeVersionProblem } from '@/lib/claudeVersion';
import { useFormat } from '@/lib/useFormat';
import { instanceNameProblem } from '@/lib/validation';
import type { ClaudeVersionChoice } from './claudeVersion/ClaudeVersionRows';
import {
  claudeVersionProblemText,
  claudeVersionServerProblem,
} from './claudeVersion/claudeVersionText';
import { environmentForNewAccount } from './proxyRegion';
import { DEFAULT_LOCALE, timezoneLabel } from './regionDefaults';
import { useExitTest } from './useExitTest';

export interface AccountDraft {
  name: string;
  color: Color | null;
  proxyId: ProxyId | null;
  followRegion: boolean;
  /** Null until the person picks one: where the proxy comes out decides, never this computer. */
  timezone: string | null;
  locale: string | null;
  cpus: number | null;
  memoryMib: number | null;
  diskGib: number | null;
  claudeVersionChoice: ClaudeVersionChoice;
  /** The version to hold Claude Code to, as typed; used only with `claudeVersionChoice: 'pinned'`. */
  claudeVersion: string;
  /** The agents it gets; an account has at least one. */
  providers: readonly Provider[];
}

/** Field errors the form shows in place; anything else is a general problem. */
export interface DraftErrors {
  name?: string;
  proxy?: string;
  timezone?: string;
  locale?: string;
  resources?: string;
  claudeVersion?: string;
  general?: ApiError;
}

/** What one gets that says nothing. */
const UNSAID = providersOf({});

/** Those picked for the last account that was made; for the first one, what it always got. */
function lastPicked(): readonly Provider[] {
  const last = getUiPreferences().newAccountProviders;
  const known = PROVIDERS.filter((provider) => last.includes(provider));
  return known.length > 0 ? known : UNSAID;
}

/**
 * State, validation, and submission for a new account. One that follows its proxy is created
 * only once the proxy's exit was looked for, so its time zone and language are known from the
 * start where they can be. `onCreated` also hears what is still missing for them, if anything.
 */
export function useAccountDraft(
  isOpen: boolean,
  onCreated?: (view: InstanceView, note: string | null) => void,
) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const { data: proxies } = useProxies();
  const reports = useProxyReports();
  // The suggested proxy stays put while the form is open, whatever the test of it finds.
  const [reportsBefore] = useState(reports);
  const { data: preferences } = usePreferences();
  const format = useFormat();
  const queries = useQueryClient();
  // Nothing is asked of a background service that has Claude alone to offer.
  const isChoiceOffered = useCodexSupport();
  const [draft, setDraft] = useState<AccountDraft>(() => ({
    name: '',
    color: null,
    proxyId: null,
    followRegion: true,
    timezone: null,
    locale: null,
    cpus: null,
    memoryMib: null,
    diskGib: null,
    claudeVersionChoice: 'latest',
    claudeVersion: '',
    providers: lastPicked(),
  }));
  const [touched, setTouched] = useState(false);
  const [timezoneTouched, setTimezoneTouched] = useState(false);
  const [versionTouched, setVersionTouched] = useState(false);
  const [serverError, setServerError] = useState<ApiError | null>(null);
  const [isWaiting, setWaiting] = useState(false);

  const usedColors = new Set(instances?.map((view) => view.instance.color));
  const suggestedColor =
    COLORS.find((color) => !usedColors.has(color)) ??
    COLORS[(instances?.length ?? 0) % COLORS.length] ??
    'blue';
  // A working proxy no other account uses is the likely choice, then any working one.
  const usedProxies = new Set(instances?.map((view) => view.instance.proxyId));
  const working = [...(proxies ?? [])]
    .filter((proxy) => !isFailing(reportsBefore[proxy.id]?.state))
    .sort((a, b) => b.createdAt.localeCompare(a.createdAt));
  const suggestedProxy =
    working.find((proxy) => !usedProxies.has(proxy.id))?.id ?? working[0]?.id ?? null;

  const color = draft.color ?? suggestedColor;
  const proxyId = draft.proxyId ?? suggestedProxy;
  // While nobody is picked, what was found for those before stays.
  const [testedFor, setTestedFor] = useState(draft.providers);
  if (draft.providers.length > 0 && draft.providers !== testedFor) setTestedFor(draft.providers);
  const { isTesting: isTestingExit, report } = useExitTest(proxyId, testedFor, draft.followRegion);
  const exit = environmentForNewAccount(report);
  const timezone = (draft.followRegion ? null : draft.timezone) ?? exit.timezone;
  const locale = draft.followRegion ? exit.locale : (draft.locale ?? exit.locale ?? DEFAULT_LOCALE);
  const country = exit.country && format.country(exit.country);
  const gap = exit.gap && isFailing(report?.state) ? 'proxy' : exit.gap;
  const gapNote =
    proxyId && draft.followRegion && !isTestingExit && gap
      ? t(`accountForm.exit.missing.${gap}`, {
          country: country ?? '',
          timezone: timezoneLabel(timezone ?? ''),
        })
      : null;
  let exitNote: string | null = null;
  if (proxyId && draft.followRegion) {
    if (isTestingExit) exitNote = t(`accountForm.exit.${isWaiting ? 'waiting' : 'testing'}`);
    else if (gapNote) exitNote = gapNote;
    else if (country && timezone) {
      exitNote = t('accountForm.exit.found', { country, timezone: timezoneLabel(timezone) });
    }
  }
  const resources = {
    cpus: draft.cpus ?? preferences?.defaultResources.cpus ?? 4,
    memoryMib: draft.memoryMib ?? preferences?.defaultResources.memoryMib ?? 4096,
    diskGib: draft.diskGib ?? preferences?.defaultResources.diskGib ?? 32,
  };

  // Chosen by hand and not chosen yet: nothing else stands in for it.
  const needsTimezone = !draft.followRegion && timezone === null;
  const asked = saidProviders(isChoiceOffered ? draft.providers : UNSAID);
  const takesVersion = asked.hasClaude !== false;
  const isPinned = takesVersion && draft.claudeVersionChoice === 'pinned';

  const errors = useMemo<DraftErrors>(() => {
    const result: DraftErrors = {};
    const problem = instanceNameProblem(draft.name);
    const trimmed = draft.name.trim();
    if (touched && problem) result.name = t(`accountForm.nameErrors.${problem}`);
    else if (
      trimmed &&
      instances?.some((view) => view.instance.name.toLowerCase() === trimmed.toLowerCase())
    ) {
      result.name = t('accountForm.nameErrors.taken', { name: trimmed });
    }
    if (serverError) {
      const params = serverError.params ?? {};
      switch (serverError.code) {
        case 'invalid_name':
          result.name ??= t(`accountForm.nameErrors.${(params.problem ?? 'empty') as 'empty'}`);
          break;
        case 'name_taken':
          result.name ??= t('accountForm.nameErrors.taken', { name: params.name ?? trimmed });
          break;
        default: {
          const versionProblem = claudeVersionServerProblem(serverError);
          if (versionProblem) result.claudeVersion = claudeVersionProblemText(t, versionProblem);
          else result.general = serverError;
        }
      }
    }
    if (needsTimezone && timezoneTouched) result.timezone = t('accountForm.timezoneMissing');
    if (isPinned && versionTouched && !result.claudeVersion) {
      const problem = claudeVersionProblem(draft.claudeVersion);
      if (problem) result.claudeVersion = claudeVersionProblemText(t, problem);
    }
    return result;
  }, [
    draft.name,
    draft.claudeVersion,
    isPinned,
    touched,
    needsTimezone,
    timezoneTouched,
    versionTouched,
    instances,
    serverError,
    t,
  ]);

  const create = useInstanceMutation('instance.create', {
    onSuccess(view) {
      if (isChoiceOffered) rememberNewAccountProviders(draft.providers);
      // The first one behind its proxy: what was found for it is what the proxy is known by now.
      const there = [...(instances ?? []), view];
      const through = view.instance.proxyId;
      if (through && !saidInTest(testedFor, through, there)) {
        adoptReport(queries, through, testedFor);
      }
      onCreated?.(view, gapNote);
    },
    onError(error) {
      setServerError(toApiError(error));
    },
  });

  const update = (patch: Partial<AccountDraft>) => {
    setDraft((current) => ({ ...current, ...patch }));
    setServerError(null);
    // Nothing is created from a form someone is still changing: they ask again.
    setWaiting(false);
  };

  const submit = () => {
    setTouched(true);
    setTimezoneTouched(true);
    if (isPinned) setVersionTouched(true);
    if (instanceNameProblem(draft.name) || errors.name || needsTimezone) return;
    if (draft.providers.length === 0) return;
    if (isPinned && (claudeVersionProblem(draft.claudeVersion) || errors.claudeVersion)) return;
    if (isTestingExit) {
      setWaiting(true);
      return;
    }
    // Chosen from here on: once the account is there, others would be suggested.
    setDraft((current) => ({ ...current, color, proxyId }));
    create.mutate({
      name: draft.name.trim(),
      color,
      proxyId,
      timezone,
      locale,
      followProxyRegion: draft.followRegion,
      resources,
      // Left out, the account follows the latest release.
      ...(isPinned ? { claudeVersion: draft.claudeVersion.trim() } : {}),
      ...asked,
    });
  };

  // Asked for while the proxy's exit was still being looked for. A form closed since then stays
  // mounted, and creates nothing.
  useEffect(() => {
    if (!isWaiting || isTestingExit) return;
    setWaiting(false);
    if (isOpen) submit();
  });

  return {
    draft: { ...draft, color, proxyId, timezone, locale, ...resources },
    /** Claude Code is among what it gets, held to a release or not. */
    takesVersion,
    /** What is known of where the proxy comes out, for an account that follows it. */
    exitNote,
    /** Whom a proxy is tested for here. */
    testedFor,
    isTestingExit,
    update,
    errors,
    submit,
    isSubmitting: create.isPending || isWaiting,
    // A version left empty is asked for on submit, where 「進階」 may be closed over it.
    canSubmit:
      draft.name.trim().length > 0 &&
      draft.providers.length > 0 &&
      !errors.name &&
      !errors.claudeVersion &&
      !create.isPending &&
      !isWaiting,
    markTouched: () => setTouched(true),
    /** Shows the version's problems once the field was left with something in it. */
    markVersionTouched: () => setVersionTouched(true),
  };
}

export type AccountDraftState = ReturnType<typeof useAccountDraft>;
