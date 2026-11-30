import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, mockApi } from '../test/mockApi';
import { MainNav } from '../ui/MainNav';
import { AdminUsersPage } from './AdminUsers';
import { GuildsPage } from './Guilds';

const m = (id: number, username: string, manager_id: number | null) => ({ id, username, display_name: username[0].toUpperCase() + username.slice(1), manager_id });

function wrap(el: React.ReactNode) {
  render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <MemoryRouter>{el}</MemoryRouter>
    </QueryClientProvider>,
  );
}

describe('guilds and admin', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('guilds_nest_managers_and_wanderers', async () => {
    mockApi({ '/guilds': [m(1, 'alice', null), m(3, 'carol', 1), m(4, 'dave', 3), m(5, 'eve', null), m(6, 'fay', 1)] });
    wrap(<GuildsPage />);
    const top = await screen.findByRole('list', { name: 'Guild of Alice' });
    const names = within(top)
      .getAllByRole('listitem')
      .filter((li) => li.parentElement === top)
      .map((li) => li.querySelector('a')?.textContent);
    expect(names).toEqual(['Carol', 'Fay']);
    const nested = within(top).getByRole('list', { name: 'Guild of Carol' });
    expect(within(nested).getByRole('link', { name: 'Dave' })).toHaveAttribute('href', '/u/dave');
    const wanderers = screen.getByRole('list', { name: 'Wanderers' });
    expect(within(wanderers).getByRole('link', { name: 'Eve' })).toBeInTheDocument();
    expect(within(wanderers).queryByRole('link', { name: 'Alice' })).not.toBeInTheDocument();
  });

  it('admin_sets_manager_and_shows_cycle_error', async () => {
    const puts: unknown[] = [];
    mockApi({
      '/me': { id: 9, username: 'root', display_name: 'Root', email: 'r@x', is_admin: true },
      '/admin/users': [
        { id: 1, username: 'alice', display_name: 'Alice', email: 'a@x', is_admin: false, manager: null },
        { id: 3, username: 'carol', display_name: 'Carol', email: 'c@x', is_admin: false, manager: { id: 1, username: 'alice', display_name: 'Alice' } },
      ],
      '/admin/users/3/manager': (_m: string, body: unknown) => (puts.push(body), { ok: true }),
      '/admin/users/1/manager': () => apiError(400, 'cycle', 'that would make someone their own manager'),
    });
    wrap(<AdminUsersPage />);
    const carol = await screen.findByRole('combobox', { name: 'Manager of Carol' });
    await userEvent.selectOptions(carol, '');
    await waitFor(() => expect(puts).toEqual([{ manager: null }]));
    await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Manager of Alice' }), 'carol');
    expect(await screen.findByRole('alert')).toHaveTextContent('That would make Alice their own manager.');
  });

  it('admin_links_hidden_for_non_admins', () => {
    wrap(<MainNav isAdmin={false} />);
    expect(screen.getByRole('link', { name: 'Guilds' })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Admin' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Users' })).not.toBeInTheDocument();
  });
});
