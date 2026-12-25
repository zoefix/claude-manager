import { useState } from 'react';
import { ProxyEditorSheet } from '@/features/proxies/ProxyEditorSheet';
import type { Provider, ProxyId } from '@/ipc/types';

/**
 * 「新增代理伺服器…」 from inside a sheet: the proxy editor opens on top of it instead of
 * replacing it, so what the person entered stays put, and the proxy saved there is handed
 * back to be selected, whatever others were added on the way. It is tested for `providers`, the
 * agents of the account it is meant for.
 */
export function useAddProxy(providers: readonly Provider[], onCreated: (proxyId: ProxyId) => void) {
  const [isOpen, setOpen] = useState(false);
  return {
    open: () => setOpen(true),
    editor: isOpen ? (
      <ProxyEditorSheet
        isOpen
        onOpenChange={setOpen}
        providers={providers}
        onSaved={(proxy) => onCreated(proxy.id)}
      />
    ) : null,
  };
}
