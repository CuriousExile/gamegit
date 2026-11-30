import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { mockApi } from '../test/mockApi';
import { UserLink } from '../ui/Avatar';
import { Sidebar } from '../ui/Sidebar';
import { NewRepoPage } from './NewRepo';

function wrap(url: string, el: React.ReactNode) {
  render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <MemoryRouter initialEntries={[url]}>{el}</MemoryRouter>
    </QueryClientProvider>,
  );
}

afterEach(() => vi.unstubAllGlobals());

describe('M6 review fixes', () => {
  it('creates repositories in my real namespace', async () => {
    const posted: string[] = [];
    mockApi({
      '/me': { id: 5, username: 'guild', display_name: 'Guild Person', email: 'g@x', is_admin: false, namespace: 'guild-5' },
      '/projects': [],
      '/projects/guild-5/repos': (m: string) => {
        posted.push(m);
        return { owner: 'guild-5', owner_kind: 'user', name: 'notes', visibility: 'public', description: '', default_branch: 'main', clone_url: '', created_at: '' };
      },
    });
    wrap('/new', <NewRepoPage />);
    const owner = await screen.findByRole('combobox', { name: 'Owner' });
    await waitFor(() => expect(owner).toHaveTextContent('guild-5 (you)'));
    await userEvent.type(screen.getByRole('textbox', { name: 'Repository name' }), 'notes');
    await userEvent.click(screen.getByRole('button', { name: 'Create repository' }));
    await waitFor(() => expect(posted).toEqual(['POST']));
  });

  it('offers settings for my own namespace', async () => {
    mockApi({
      '/repos': [],
      '/owners/alice': { kind: 'user', slug: 'alice', name: 'Alice', description: '', user: { id: 1, username: 'alice', display_name: 'Alice' }, role: 'owner', repos: [] },
    });
    wrap('/alice', <Sidebar isAdmin={false} />);
    const nav = await screen.findByRole('navigation', { name: 'Owner' });
    expect(within(nav).getByRole('link', { name: 'Settings' })).toHaveAttribute('href', '/alice/-/settings');
  });

  it('shows the username with every display name', () => {
    mockApi({ '/avatars': [] });
    wrap('/', <UserLink user={{ username: 'mallory', display_name: 'Admin' }} />);
    const link = screen.getByRole('link', { name: /Admin/ });
    expect(link).toHaveAttribute('title', '@mallory');
    expect(link).toHaveAccessibleName('Admin (@mallory)');
  });
});
