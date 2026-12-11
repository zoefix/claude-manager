import { screen } from '@testing-library/react';
import { expect, it } from 'vitest';
import type { CrewProject } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { PathChips } from './PathChips';

const project = { id: 'p1', folders: [], members: [] } as unknown as CrewProject;

it('tells paths that end alike apart by the folders before them, the whole path in a tooltip', async () => {
  renderWithProviders(
    <PathChips
      project={project}
      goal={undefined}
      task={undefined}
      paths={['src/auth/limits.rs', 'tests/limits.rs', 'src/api/login.ts:42', 'src/api/']}
    />,
  );
  expect(await screen.findByText('auth/limits.rs')).toHaveAttribute('title', 'src/auth/limits.rs');
  expect(screen.getByText('tests/limits.rs')).toHaveAttribute('title', 'tests/limits.rs');
  expect(screen.getByText('login.ts:42')).toHaveAttribute('title', 'src/api/login.ts:42');
  expect(screen.getByText('api/')).toBeInTheDocument();
});

it('keeps as many folders as it takes', async () => {
  renderWithProviders(
    <PathChips
      project={project}
      goal={undefined}
      task={undefined}
      paths={['src/auth/limits.rs', 'tests/auth/limits.rs']}
    />,
  );
  expect(await screen.findByText('src/auth/limits.rs')).toBeInTheDocument();
  expect(screen.getByText('tests/auth/limits.rs')).toBeInTheDocument();
});
