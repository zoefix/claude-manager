import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import {
  onVoiceAccess,
  openPermissionSettings,
  type PermissionKind,
  requestVoicePermission,
  type VoiceAccess,
  voicePermissions,
} from './shell';

const ACCESS_KEY = ['voiceSettings', 'access'] as const;

/**
 * The microphone, Accessibility and hotkey as the shell sees them. Read when shown, whenever
 * the person comes back to the window (from System Settings, most likely), and whenever the
 * shell says the hotkey changed.
 */
export function useVoiceAccess() {
  const queries = useQueryClient();
  const showError = useErrorToast();
  const query = useQuery({
    queryKey: ACCESS_KEY,
    queryFn: voicePermissions,
    staleTime: 0,
    refetchOnMount: 'always',
    retry: false,
  });
  const { refetch } = query;

  useEffect(
    () => onVoiceAccess((access) => queries.setQueryData<VoiceAccess>(ACCESS_KEY, access)),
    [queries],
  );

  useEffect(() => {
    const look = () => {
      if (document.visibilityState !== 'hidden') void refetch({ cancelRefetch: false });
    };
    window.addEventListener('focus', look);
    document.addEventListener('visibilitychange', look);
    return () => {
      window.removeEventListener('focus', look);
      document.removeEventListener('visibilitychange', look);
    };
  }, [refetch]);

  const request = useMutation({
    mutationFn: requestVoicePermission,
    onSuccess: (access) => queries.setQueryData<VoiceAccess>(ACCESS_KEY, access),
    onError: (error) => showError(error),
  });

  const openSettings = (kind: PermissionKind) => {
    openPermissionSettings(kind).catch((error: unknown) => showError(error));
  };

  return { query, access: query.data, request, openSettings };
}
