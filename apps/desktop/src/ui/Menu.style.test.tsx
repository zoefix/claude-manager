import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Trash } from 'lucide-react';
import { Button, MenuTrigger, SubmenuTrigger } from 'react-aria-components';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import keyHint from './KeyHint.module.css?raw';
import { Menu, MenuItem } from './Menu';
import menu from './Menu.module.css?raw';

const TOKENS = [...new Set(`${keyHint}\n${menu}`.match(/--color-[\w-]+/g))];
const PARTS = ['label', 'icon', 'detail', 'trailing', 'shortcut'];

/** The color a token stands for here: jsdom reads no variables, so each gets one of its own. */
const colorOf = (token: string) => `rgb(${100 + TOKENS.indexOf(token)}, 0, 0)`;

const DIM = colorOf('--color-text-disabled');
const TERTIARY = colorOf('--color-text-tertiary');

describe('how a menu item looks', () => {
  let sheet: HTMLStyleElement;

  beforeEach(() => {
    sheet = document.createElement('style');
    sheet.textContent = `${keyHint}\n${menu}`
      .replace(/var\((--color-[\w-]+)\)/g, (_use, token: string) => colorOf(token))
      .replaceAll(':global(.lucide)', '.lucide');
    document.head.append(sheet);
  });

  afterEach(() => sheet.remove());

  /** Opens a menu on an item that has every part there is, below an ordinary one. */
  async function openItem(look: { isDisabled?: boolean; isDestructive?: boolean } = {}) {
    const user = userEvent.setup();
    render(
      <MenuTrigger>
        <Button>Actions</Button>
        <Menu aria-label="Actions">
          <MenuItem id="open">Open</MenuItem>
          <MenuItem id="remove" icon="×" detail="Running" trailing="3" shortcut="⌘⌫" {...look}>
            Remove
          </MenuItem>
        </Menu>
      </MenuTrigger>,
    );
    await user.click(screen.getByRole('button', { name: 'Actions' }));
    const item = await screen.findByRole('menuitem', { name: /Remove/ });
    const colors = () =>
      Object.fromEntries(
        PARTS.map((part) => {
          const shown = item.querySelector(`.${part}`);
          return [part, shown && getComputedStyle(shown).color];
        }),
      );
    return { user, item, colors };
  }

  it('dims every part of one that can’t be chosen but the words that say why', async () => {
    const { user, item, colors } = await openItem({ isDisabled: true });
    const dimmed = { label: DIM, icon: DIM, trailing: DIM, shortcut: DIM, detail: TERTIARY };
    expect(colors()).toEqual(dimmed);
    // Neither the pointer nor the arrow keys light it up again.
    await user.hover(item);
    expect(colors()).toEqual(dimmed);
    await user.keyboard('{ArrowDown}{ArrowDown}');
    expect(colors()).toEqual(dimmed);
  });

  it('leaves nothing red on a destructive one that can’t be chosen', async () => {
    const { colors } = await openItem({ isDisabled: true, isDestructive: true });
    expect(colors()).toMatchObject({ label: DIM, icon: DIM });
  });

  it('keeps the parts of one that can be chosen quieter than its name', async () => {
    const { colors } = await openItem();
    expect(colors()).toEqual({
      label: colorOf('--color-text'),
      icon: colorOf('--color-text-secondary'),
      detail: TERTIARY,
      trailing: TERTIARY,
      shortcut: TERTIARY,
    });
  });

  it('shows the icon of a destructive one as red as its name', async () => {
    const { colors } = await openItem({ isDestructive: true });
    const red = colorOf('--color-danger');
    expect(colors()).toMatchObject({ label: red, icon: red });
  });

  /** Two with an icon in a color of its own, the second not to be chosen, and one with more behind it. */
  async function openTinted() {
    const user = userEvent.setup();
    sheet.append('.tint { color: rgb(1, 2, 3); }');
    render(
      <MenuTrigger>
        <Button>Actions</Button>
        <Menu aria-label="Actions">
          <MenuItem id="one" icon={<Trash className="tint" />}>
            One
          </MenuItem>
          <MenuItem id="two" icon={<Trash className="tint" />} isDisabled>
            Two
          </MenuItem>
          <SubmenuTrigger>
            <MenuItem id="more" trailing="3">
              More
            </MenuItem>
            <Menu aria-label="More">
              <MenuItem id="inside">Inside</MenuItem>
            </Menu>
          </SubmenuTrigger>
        </Menu>
      </MenuTrigger>,
    );
    await user.click(screen.getByRole('button', { name: 'Actions' }));
    const item = (name: string) => screen.findByRole('menuitem', { name: new RegExp(`^${name}`) });
    const tint = async (name: string) =>
      getComputedStyle((await item(name)).querySelector('svg') as SVGElement).color;
    return { user, item, tint };
  }

  it('leaves an icon its own color, but where the row is marked or can’t be chosen', async () => {
    const { user, item, tint } = await openTinted();
    expect(await tint('One')).toBe('rgb(1, 2, 3)');
    expect(await tint('Two')).toBe(DIM);
    await user.hover(await item('One'));
    expect(await tint('One')).toBe(colorOf('--color-accent-text'));
  });

  it('keeps a row marked while what is behind it is open', async () => {
    const { user, item } = await openTinted();
    const more = await item('More');
    await user.click(more);
    await user.hover(await item('Inside'));
    const accent = colorOf('--color-accent-text');
    expect(getComputedStyle(more).color).toBe(accent);
    expect(getComputedStyle(more.querySelector('.trailing') as HTMLElement).color).toBe(accent);
  });
});
