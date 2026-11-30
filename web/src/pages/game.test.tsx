import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter, Route, Routes } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Purse } from '../api';
import { apiError, mockApi } from '../test/mockApi';
import { HeaderStats } from '../ui/HeaderStats';
import { IconEditor } from '../ui/IconEditor';
import { LeaderboardPage } from './Leaderboard';
import { ProfilePage } from './Profile';
import { PursePage } from './Purse';
import { ShopPage } from './Shop';

const alice = { id: 1, username: 'alice', display_name: 'Alice' };
const blank = Array.from({ length: 12 }, () => '.'.repeat(12));
const level = (l: number, floor: number, next: number | null, rank = 'Apprentice') => ({ level: l, rank, floor, next });

const purse: Purse = {
  wallet: 250,
  budget: 4000,
  is_manager: true,
  direct_reports: 2,
  monthly_income: 2000,
  cap: 6000,
  last_grant: { period: '2026-11', amount: 2000 },
  entries: [
    { txn_id: 7, account: 'wallet', kind: 'payout', amount: 250, balance_after: 250, memo: 'bounty for #1', created_at: '2026-11-30T10:00:00Z', project: 'guild', issue_number: 1, repo: 'castle', mr_number: 3 },
    { txn_id: 5, account: 'budget', kind: 'allowance', amount: 2000, balance_after: 4000, memo: 'allowance 2026-11: 2 reports', created_at: '2026-11-01T00:00:00Z', project: null, issue_number: null, repo: null, mr_number: null },
  ],
};

function show(url: string, path: string, el: React.ReactNode) {
  render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <MemoryRouter initialEntries={[url]}>
        <Routes>
          <Route path={path} element={el} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe('game pages', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('purse_shows_wallet_budget_and_ledger', async () => {
    mockApi({ '/me/purse': purse });
    show('/purse', '/purse', <PursePage />);
    const wallet = await screen.findByRole('region', { name: 'Wallet' });
    expect(within(wallet).getByText('250 gold')).toBeInTheDocument();
    const budget = screen.getByRole('region', { name: 'Budget' });
    expect(within(budget).getByText('4 000 gold')).toBeInTheDocument();
    expect(within(budget).getByText('2 direct reports · 2 000 gold a month · capped at 6 000 gold')).toBeInTheDocument();
    const table = screen.getByRole('table', { name: 'Ledger' });
    const rows = within(table).getAllByRole('row');
    expect(rows).toHaveLength(3);
    expect(within(rows[1]).getByText('+250')).toBeInTheDocument();
    expect(within(rows[1]).getByRole('link', { name: 'quest #1' })).toHaveAttribute('href', '/guild/-/quests/1');
    expect(within(rows[2]).getByText('Budget')).toBeInTheDocument();
  });

  it('shop_buy_confirms_and_shows_insufficient_gold', async () => {
    const fetch = mockApi({
      '/me/purse': { ...purse, wallet: 50 },
      '/shop/items': [
        { id: 1, name: 'Mug', description: 'A mug.', icon: blank, price: 40, stock: 3, per_user_limit: null, active: true },
        { id: 2, name: 'Throne', description: 'Big.', icon: blank, price: 900, stock: null, per_user_limit: null, active: true },
      ],
      '/shop/purchases': [],
      '/shop/items/1/buy': () => apiError(409, 'insufficient_gold', 'not enough gold'),
    });
    show('/shop', '/shop', <ShopPage />);
    const throne = await screen.findByRole('article', { name: 'Throne' });
    expect(within(throne).getByRole('button', { name: 'Buy Throne' })).toBeDisabled();
    expect(within(throne).getByText('You need 850 more gold.')).toBeInTheDocument();
    await userEvent.click(within(screen.getByRole('article', { name: 'Mug' })).getByRole('button', { name: 'Buy Mug' }));
    const dialog = screen.getByRole('dialog', { name: 'Buy Mug?' });
    expect(within(dialog).getByText('Mug costs 40 gold. You have 50 gold.')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Buy' })).toHaveFocus();
    await userEvent.click(within(dialog).getByRole('button', { name: 'Buy' }));
    expect(await screen.findByRole('alert')).toHaveTextContent("You don't have enough gold for that.");
    expect(fetch.mock.calls.some(([u, i]) => String(u).endsWith('/shop/items/1/buy') && i?.method === 'POST')).toBe(true);
  });

  it('icon_editor_keyboard_paints_and_emits_rows', async () => {
    const onChange = vi.fn();
    render(<IconEditor value={blank} onChange={onChange} />);
    await userEvent.click(screen.getByRole('button', { name: 'Colour 5: red' }));
    const first = screen.getByRole('button', { name: 'Pixel 1, 1: empty' });
    first.focus();
    fireEvent.keyDown(first, { key: 'ArrowRight' });
    const second = screen.getByRole('button', { name: 'Pixel 2, 1: empty' });
    expect(second).toHaveFocus();
    fireEvent.keyDown(second, { key: 'ArrowDown' });
    const below = screen.getByRole('button', { name: 'Pixel 2, 2: empty' });
    expect(below).toHaveFocus();
    fireEvent.keyDown(below, { key: ' ' });
    const rows: string[] = onChange.mock.calls.at(-1)![0];
    expect(rows).toHaveLength(12);
    expect(rows.every((r) => r.length === 12)).toBe(true);
    expect(rows[1][1]).toBe('5');
    expect(rows[0]).toBe('.'.repeat(12));
  });

  it('leaderboard_window_toggle', async () => {
    const fetch = mockApi({
      '/projects/guild/repos/castle/branches': [],
      '/projects/guild/repos/castle/leaderboard': (_m: string, _b: unknown, q: URLSearchParams) =>
        q.get('window') === '30d'
          ? [{ rank: 1, user: alice, xp_milli: 5000, level: level(1, 0, 100) }]
          : [{ rank: 1, user: alice, xp_milli: 120_000, level: level(2, 100, 300) }],
    });
    show('/guild/castle/leaderboard', '/:slug/:name/leaderboard', <LeaderboardPage />);
    const table = await screen.findByRole('table', { name: 'Leaderboard' });
    expect(await within(table).findByText('120')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('link', { name: 'Last 30 days' }));
    expect(await within(screen.getByRole('table', { name: 'Leaderboard' })).findByText('5')).toBeInTheDocument();
    expect(fetch.mock.calls.some(([u]) => String(u).includes('window=30d'))).toBe(true);
  });

  it('profile_progress_label', async () => {
    mockApi({
      '/users/alice': { user: alice, level: level(3, 300, 600), xp_milli: 340_000, recent: [], manager: null, reports: [], bio: '', avatar_version: null, repos: [] },
    });
    show('/u/alice', '/u/:username', <ProfilePage />);
    expect(await screen.findByText('Lv 3 · Apprentice')).toBeInTheDocument();
    const meter = screen.getByRole('progressbar', { name: 'Progress to level 4' });
    expect(meter).toHaveAttribute('aria-valuenow', '13');
    expect(screen.getByText('340 / 600 XP')).toBeInTheDocument();
  });

  it('header_shows_level_and_gold', async () => {
    mockApi({
      '/me/purse': { ...purse, wallet: -80 },
      '/users/alice': { user: alice, level: level(5, 1000, 1500, 'Journeyman'), xp_milli: 1_200_000, recent: [], manager: null, reports: [] },
    });
    render(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <MemoryRouter>
          <HeaderStats username="alice" />
        </MemoryRouter>
      </QueryClientProvider>,
    );
    expect(await screen.findByRole('link', { name: 'Lv 5 · Journeyman' })).toHaveAttribute('href', '/u/alice');
    await waitFor(() => expect(screen.getByRole('link', { name: /−80 gold/ })).toHaveAttribute('href', '/purse'));
  });
});
