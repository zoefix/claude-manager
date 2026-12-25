import {
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  useEffect,
  useRef,
  useState,
} from 'react';
import {
  Menu as AriaMenu,
  type MenuProps as AriaMenuProps,
  type Key,
  type RootMenuTriggerState,
  RootMenuTriggerStateContext,
} from 'react-aria-components';
import { createPortal } from 'react-dom';
import styles from './Menu.module.css';
import { PopoverSurface } from './Popover';

interface Point {
  x: number;
  y: number;
}

export interface ContextMenuState {
  position: Point | null;
  close(): void;
}

/**
 * Opens a menu at the pointer on right-click, or next to the element with the context
 * menu key or Shift+F10, so the menu is reachable without a mouse.
 */
export function useContextMenu() {
  const [position, setPosition] = useState<Point | null>(null);
  const triggerProps = {
    onContextMenu(event: MouseEvent<HTMLElement>) {
      event.preventDefault();
      setPosition({ x: event.clientX, y: event.clientY });
    },
    onKeyDown(event: KeyboardEvent<HTMLElement> & { continuePropagation?: () => void }) {
      // React Aria stops every key it passes to a handler; the app's shortcuts still need them.
      event.continuePropagation?.();
      if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
        event.preventDefault();
        const rect = event.currentTarget.getBoundingClientRect();
        setPosition({ x: rect.left + 24, y: rect.top + Math.min(rect.height, 40) });
      }
    },
  };
  const state: ContextMenuState = { position, close: () => setPosition(null) };
  return { triggerProps, state };
}

/**
 * What a submenu asks of the menu it hangs from, which the trigger of any other menu keeps: the
 * ones open now, one for each level, and closing all there is.
 */
function useSubmenuRoot({ position, close }: ContextMenuState): RootMenuTriggerState {
  const [expandedKeysStack, setStack] = useState<Key[]>([]);
  const isOpen = position !== null;
  useEffect(() => {
    if (!isOpen) setStack([]);
  }, [isOpen]);
  const closeAll = () => {
    setStack([]);
    close();
  };
  return {
    expandedKeysStack,
    openSubmenu: (key, level) =>
      setStack((stack) => (level > stack.length ? stack : [...stack.slice(0, level), key])),
    closeSubmenu: (key, level) =>
      setStack((stack) => (stack[level] === key ? stack.slice(0, level) : stack)),
    isOpen,
    close: closeAll,
    toggle: closeAll,
    setOpen: (opens) => {
      if (!opens) closeAll();
    },
    // Only the pointer or a key on what it is about opens it, and says where.
    open: () => {},
    point: null,
    setPoint: () => {},
    focusStrategy: null,
  };
}

export interface ContextMenuProps<T> extends Omit<AriaMenuProps<T>, 'className' | 'children'> {
  state: ContextMenuState;
  children: ReactNode;
}

export function ContextMenu<T extends object>({ state, children, ...props }: ContextMenuProps<T>) {
  const anchorRef = useRef<HTMLSpanElement>(null);
  const root = useSubmenuRoot(state);
  const { position } = state;
  return (
    <>
      {position &&
        createPortal(
          <span
            ref={anchorRef}
            aria-hidden="true"
            style={{ position: 'fixed', left: position.x, top: position.y, width: 1, height: 1 }}
          />,
          document.body,
        )}
      <PopoverSurface
        triggerRef={anchorRef}
        isOpen={position !== null}
        onOpenChange={(open) => {
          if (!open) state.close();
        }}
        placement="bottom start"
        offset={2}
        className={styles.popover}
      >
        <RootMenuTriggerStateContext.Provider value={root}>
          <AriaMenu {...props} autoFocus="first" onClose={state.close} className={styles.menu}>
            {children}
          </AriaMenu>
        </RootMenuTriggerStateContext.Provider>
      </PopoverSurface>
    </>
  );
}
