// A menu at the pointer holds submenus as one under a button does.
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { SubmenuTrigger } from 'react-aria-components';
import { expect, it, vi } from 'vitest';
import { ContextMenu, useContextMenu } from './ContextMenu';
import { Menu, MenuItem } from './Menu';

function Shelf({ onChoose }: { onChoose(id: string): void }) {
  const { triggerProps, state } = useContextMenu();
  return (
    <>
      <button type="button" {...triggerProps}>
        Books
      </button>
      <ContextMenu state={state} aria-label="Books">
        <MenuItem id="open" onAction={() => onChoose('open')}>
          Open
        </MenuItem>
        <SubmenuTrigger>
          <MenuItem id="sort">Sort</MenuItem>
          <Menu placement="end top" aria-label="Sort">
            <MenuItem id="title" onAction={() => onChoose('title')}>
              By title
            </MenuItem>
            <MenuItem id="year" onAction={() => onChoose('year')}>
              By year
            </MenuItem>
          </Menu>
        </SubmenuTrigger>
      </ContextMenu>
    </>
  );
}

function setup() {
  const user = userEvent.setup();
  const onChoose = vi.fn();
  render(<Shelf onChoose={onChoose} />);
  const open = async () => {
    await user.pointer({ keys: '[MouseRight]', target: screen.getByText('Books') });
    return within(await screen.findByRole('menu', { name: 'Books' }));
  };
  const menus = () => screen.queryAllByRole('menu').length;
  return { user, onChoose, open, menus };
}

it('opens what is behind a row, and a choice there closes all of it', async () => {
  const { user, onChoose, open, menus } = setup();
  const menu = await open();
  const row = menu.getByRole('menuitem', { name: 'Sort' });
  expect(row).toHaveAttribute('aria-haspopup', 'menu');
  await user.click(row);
  const behind = within(await screen.findByRole('menu', { name: 'Sort' }));
  expect(row).toHaveAttribute('data-open');
  await user.click(behind.getByRole('menuitem', { name: 'By year' }));
  expect(onChoose.mock.calls).toEqual([['year']]);
  await waitFor(() => expect(menus()).toBe(0));

  // The next time it begins with nothing open behind it, and works again.
  await user.click((await open()).getByRole('menuitem', { name: 'Sort' }));
  await user.click(await screen.findByRole('menuitem', { name: 'By title' }));
  expect(onChoose.mock.calls).toEqual([['year'], ['title']]);
  await waitFor(() => expect(menus()).toBe(0));
});

it('goes in and out of it with the arrow keys, and closes with a row of its own', async () => {
  const { user, onChoose, open, menus } = setup();
  await open();
  await user.keyboard('{ArrowDown}{ArrowRight}');
  await waitFor(() => expect(screen.getByRole('menuitem', { name: 'By title' })).toHaveFocus());
  await user.keyboard('{ArrowLeft}');
  await waitFor(() => expect(menus()).toBe(1));
  expect(screen.getByRole('menuitem', { name: 'Sort' })).toHaveFocus();
  await user.keyboard('{ArrowUp}{Enter}');
  expect(onChoose.mock.calls).toEqual([['open']]);
  await waitFor(() => expect(menus()).toBe(0));
});
