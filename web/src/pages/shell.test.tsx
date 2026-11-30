import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter, useLocation } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { legacyPath, ShellRoutes } from '../App';
import { routeContext } from '../paths';
import { mockApi } from '../test/mockApi';
import { SearchBox } from '../ui/SearchBox';
import { Sidebar } from '../ui/Sidebar';

function Where() {
  const l = useLocation();
  return <output aria-label="location">{`${l.pathname}${l.search}`}</output>;
}

function wrap(url: string, el: React.ReactNode) {
  render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <MemoryRouter initialEntries={[url]}>
        {el}
        <Where />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

const repo = (owner: string, name: string, visibility = 'public') => ({ owner, owner_kind: 'user', name, visibility, description: '', default_branch: 'main', clone_url: '', created_at: '' });

afterEach(() => vi.unstubAllGlobals());

describe('owner URLs', () => {
  it('maps old /p/ links', () => {
    expect(legacyPath('/p/guild')).toBe('/guild');
    expect(legacyPath('/p/guild/r/castle')).toBe('/guild/castle');
    expect(legacyPath('/p/guild/r/castle/blob')).toBe('/guild/castle/blob');
    expect(legacyPath('/p/guild/quests/3')).toBe('/guild/-/quests/3');
    expect(legacyPath('/p/guild/settings')).toBe('/guild/-/settings');
  });

  it('redirects old links keeping the query', async () => {
    mockApi({});
    wrap('/p/guild/r/castle/tree?rev=dev', <ShellRoutes />);
    await waitFor(() => expect(screen.getByLabelText('location').textContent).toBe('/guild/castle/tree?rev=dev'));
  });

  it('knows the owner and repository of a path', () => {
    expect(routeContext('/')).toEqual({});
    expect(routeContext('/shop')).toEqual({});
    expect(routeContext('/u/alice')).toEqual({});
    expect(routeContext('/alice')).toEqual({ owner: 'alice' });
    expect(routeContext('/guild/-/quests/2')).toEqual({ owner: 'guild' });
    expect(routeContext('/guild/castle/mrs/4')).toEqual({ owner: 'guild', repo: 'castle' });
  });
});

describe('sidebar', () => {
  it('shows the repository pages and my repositories', async () => {
    mockApi({
      '/repos': [repo('alice', 'notes', 'private'), repo('guild', 'castle')],
      '/owners/guild': { kind: 'team', slug: 'guild', name: 'Guild', description: '', user: null, role: 'maintainer', repos: [] },
    });
    wrap('/guild/castle/tree', <Sidebar isAdmin={false} />);
    const nav = await screen.findByRole('navigation', { name: 'Repository' });
    expect(within(nav).getByRole('link', { name: 'Merge requests' })).toHaveAttribute('href', '/guild/castle/mrs');
    expect(within(nav).getByRole('link', { name: 'Code' })).toHaveAttribute('aria-current', 'page');
    expect(await within(nav).findByRole('link', { name: 'Repository settings' })).toHaveAttribute('href', '/guild/castle/settings');
    const mine = screen.getByRole('navigation', { name: 'Your repositories' });
    expect(await within(mine).findByRole('link', { name: /alice\/notes/ })).toHaveAttribute('href', '/alice/notes');
    expect(within(mine).getByText('private')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Admin' })).toBeNull();
  });
});

describe('search box', () => {
  it('groups results and opens the chosen one', async () => {
    mockApi({
      '/search': (_m: string, _b: unknown, q: URLSearchParams) => ({
        users: [{ id: 1, username: 'drake', display_name: 'Drake' }],
        owners: [],
        repos: q.get('q') === 'dra' ? [repo('alice', 'dragon-lair')] : [],
        quests: [{ project: 'guild', number: 3, title: 'Slay the dragon', state: 'open' }],
        mrs: [],
      }),
      '/avatars': [],
    });
    wrap('/', <SearchBox />);
    const box = screen.getByRole('combobox', { name: 'Search Gamegit' });
    await userEvent.type(box, 'dra');
    const list = await screen.findByRole('listbox', { name: 'Search results' });
    expect(await within(list).findByText('alice/dragon-lair')).toBeInTheDocument();
    expect(within(list).getByText('People')).toBeInTheDocument();
    expect(within(list).getByText('Quests')).toBeInTheDocument();
    await userEvent.keyboard('{ArrowDown}{ArrowDown}{Enter}');
    expect(screen.getByLabelText('location').textContent).toBe('/u/drake');
  });

  it('Enter without a choice opens the results page; "/" focuses it', async () => {
    mockApi({ '/search': { users: [], owners: [], repos: [], quests: [], mrs: [] } });
    wrap('/', <SearchBox />);
    await userEvent.keyboard('/');
    const box = screen.getByRole('combobox', { name: 'Search Gamegit' });
    expect(document.activeElement).toBe(box);
    await userEvent.type(box, 'gold coins{Enter}');
    expect(screen.getByLabelText('location').textContent).toBe('/search?q=gold%20coins');
  });
});
