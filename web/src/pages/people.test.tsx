import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { mockApi } from '../test/mockApi';
import { Avatar } from '../ui/Avatar';
import { ContributionCalendar, levels } from '../ui/ContributionCalendar';
import { SettingsPage } from './Settings';

function wrap(el: React.ReactNode) {
  return render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <MemoryRouter>{el}</MemoryRouter>
    </QueryClientProvider>,
  );
}

afterEach(() => vi.unstubAllGlobals());

describe('contribution calendar', () => {
  const data = {
    from: '2025-11-30',
    to: '2026-11-30',
    total: 7,
    days: [
      { day: '2026-11-02', count: 3 },
      { day: '2026-11-05', count: 1 },
      { day: '2026-11-30', count: 3 },
    ],
    repos: [],
  };

  it('draws one cell per day in week columns with labels', () => {
    const { container } = render(<ContributionCalendar data={data} />);
    expect(container.querySelectorAll('rect.cal-cell[role="img"]')).toHaveLength(366);
    expect(screen.getAllByRole('img', { name: '3 commits on 2026-11-02' })).toHaveLength(1);
    expect(screen.getByRole('img', { name: '1 commit on 2026-11-05' })).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'No commits on 2026-11-03' })).toBeInTheDocument();
    // 2025-11-30 is a Sunday: top row of the first column.
    const first = screen.getByRole('img', { name: 'No commits on 2025-11-30' });
    expect(first.getAttribute('y')).toBe('18');
    const last = screen.getByRole('img', { name: '3 commits on 2026-11-30' });
    expect(Number(last.getAttribute('x'))).toBe(30 + 52 * 14);
    expect(screen.getByText(/commits in the last year/).textContent).toBe('7 commits in the last year');
    // Nov 2025 has a single column before December: no label, so labels never overlap.
    expect(screen.getAllByText('Nov')).toHaveLength(1);
    expect(screen.getAllByText('Dec')).toHaveLength(1);
  });

  it('shades by quartile of busy days', () => {
    const l = levels([0, 1, 2, 3, 4, 10, 0]);
    // Busy days 1,2,3,4,10: quartile bounds 2, 3, 4.
    expect([0, 1, 2, 3, 4, 10].map(l)).toEqual([0, 1, 1, 2, 3, 4]);
    expect(levels([])(5)).toBe(0);
    expect(levels([5])(5)).toBe(1);
  });
});

describe('avatars', () => {
  it('shows the upload when there is one, else the pixel pattern', async () => {
    mockApi({ '/avatars': [{ username: 'alice', version: 42 }] });
    const { container } = wrap(
      <>
        <Avatar username="Alice" />
        <Avatar username="bob" />
      </>,
    );
    await waitFor(() => expect(container.querySelector('img.avatar')).not.toBeNull());
    expect(container.querySelector('img.avatar')!.getAttribute('src')).toBe('/api/v1/users/Alice/avatar?v=42');
    expect(container.querySelectorAll('svg.avatar')).toHaveLength(1);
  });
});

describe('settings', () => {
  it('saves display name and bio', async () => {
    const patches: unknown[] = [];
    mockApi({
      '/me': (m: string, body: unknown) => {
        if (m === 'PATCH') patches.push(body);
        return { id: 1, username: 'alice', display_name: 'Alice', email: 'a@x', is_admin: false, bio: '' };
      },
      '/avatars': [],
    });
    wrap(<SettingsPage />);
    const name = await screen.findByRole('textbox', { name: 'Display name' });
    await userEvent.clear(name);
    await userEvent.type(name, 'Alice Ironhand');
    await userEvent.type(screen.getByRole('textbox', { name: /Bio/ }), 'Smith.');
    await userEvent.click(screen.getByRole('button', { name: 'Save profile' }));
    await waitFor(() => expect(patches).toEqual([{ display_name: 'Alice Ironhand', bio: 'Smith.' }]));
    expect(await screen.findByRole('status')).toHaveTextContent('Saved.');
  });
});

describe('calendar end date', () => {
  it('is the viewer’s local day', async () => {
    const { localDay } = await import('../ui/ContributionCalendar');
    // Built from local fields, so this is 00:30 on 1 December wherever the test runs.
    expect(localDay(new Date(2026, 11, 1, 0, 30))).toBe('2026-12-01');
    expect(localDay(new Date(2026, 0, 9, 23, 59))).toBe('2026-01-09');
  });

  it('the profile asks for the year ending today, locally', async () => {
    const { localDay } = await import('../ui/ContributionCalendar');
    const { ProfilePage } = await import('./Profile');
    const { Route, Routes } = await import('react-router');
    const fetch = mockApi({
      '/users/alice': { user: { id: 1, username: 'alice', display_name: 'Alice' }, level: { level: 1, rank: 'Apprentice', floor: 0, next: 100 }, xp_milli: 0, recent: [], manager: null, reports: [], bio: '', avatar_version: null, repos: [] },
      '/users/alice/contributions': { from: '2025-11-30', to: '2026-11-30', total: 0, days: [], repos: [] },
      '/me': { id: 1, username: 'alice', display_name: 'Alice', email: 'a@x', is_admin: false },
      '/avatars': [],
    });
    render(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MemoryRouter initialEntries={['/u/alice']}>
          <Routes>
            <Route path="/u/:username" element={<ProfilePage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    );
    await waitFor(() => expect(fetch.mock.calls.map(([u]) => String(u))).toContain(`/api/v1/users/alice/contributions?to=${localDay(new Date())}`));
  });
});
