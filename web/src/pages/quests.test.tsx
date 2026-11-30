import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Issue, IssueSummary } from '../api';
import { apiError, mockApi } from '../test/mockApi';
import { pickOption } from '../test/mockApi';
import { QuestPage } from './Quest';
import { QuestsPage } from './Quests';

const alice = { id: 1, username: 'alice', display_name: 'Alice' };
const carol = { id: 3, username: 'carol', display_name: 'Carol' };
const P = '/projects/guild';

function summary(over: Partial<IssueSummary> = {}): IssueSummary {
  return {
    number: 1,
    title: 'Slay the dragon',
    state: 'open',
    author: alice,
    assignee: null,
    labels: [{ id: 1, name: 'bug', color: 'ember' }],
    milestone: null,
    bounty: 500,
    column: 'open',
    created_at: '2026-11-30T10:00:00Z',
    updated_at: '2026-11-30T10:00:00Z',
    ...over,
  };
}

function issue(over: Partial<Issue> = {}): Issue {
  return {
    ...summary(),
    description: 'It lives in the **cave**.',
    reviewer_share_permille: 100,
    closed_by_mr: null,
    funders: [{ user: alice, amount: 500 }],
    linked_mrs: [],
    events: [{ kind: 'opened', actor: alice, data: {}, at: '2026-11-30T10:00:00Z' }],
    can: { claim: false, unclaim: false, assign: false, fund: false, close: false, reopen: false, edit: false, comment: true },
    ...over,
  };
}

const base = {
  [P]: { slug: 'guild', name: 'Guild', description: '', role: 'developer', created_at: '' },
  [`${P}/labels`]: [{ id: 1, name: 'bug', color: 'ember' }, { id: 2, name: 'feature', color: 'moss' }],
  [`${P}/milestones`]: [],
  [`${P}/members`]: [],
  [`${P}/issues/1/comments`]: [],
  '/me': { ...alice, email: 'a@x', is_admin: false },
  '/me/purse': { wallet: 0, budget: null, is_manager: false, direct_reports: 0, monthly_income: 0, cap: 0, last_grant: null, entries: [] },
};

function Where() {
  const l = useLocation();
  return <output aria-label="location">{l.pathname + l.search}</output>;
}

function show(url: string) {
  render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <MemoryRouter initialEntries={[url]}>
        <Routes>
          <Route path="/:slug/-/quests" element={<QuestsPage />} />
          <Route path="/:slug/-/quests/:number" element={<QuestPage />} />
        </Routes>
        <Where />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe('quests', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('quest_list_filters_round_trip_in_query', async () => {
    const fetch = mockApi({ ...base, [`${P}/issues`]: [summary()] });
    show('/guild/-/quests?label=bug&q=dragon');
    expect(await screen.findByRole('link', { name: 'Slay the dragon' })).toBeInTheDocument();
    const call = fetch.mock.calls.find(([u]) => String(u).startsWith(`/api/v1${P}/issues?`));
    expect(String(call![0])).toContain('label=bug');
    expect(String(call![0])).toContain('q=dragon');
    expect(screen.getByText('500 gold')).toBeInTheDocument();
    expect(screen.getAllByText('bug').some((e) => e.classList.contains('label-chip'))).toBe(true);
    const label = screen.getByRole('combobox', { name: 'Label' });
    await waitFor(() => expect(label).toHaveTextContent('bug'));
    await pickOption(label, 'feature');
    await waitFor(() => expect(screen.getByLabelText('location').textContent).toContain('label=feature'));
    expect(screen.getByLabelText('location').textContent).toContain('q=dragon');
  });

  it('board_groups_by_column', async () => {
    mockApi({
      ...base,
      [`${P}/issues`]: [
        summary({ number: 1, title: 'Open one', column: 'open' }),
        summary({ number: 2, title: 'Claimed one', column: 'claimed', assignee: carol }),
        summary({ number: 3, title: 'Reviewed one', column: 'in_review' }),
        summary({ number: 4, title: 'Done one', column: 'done', state: 'closed' }),
      ],
    });
    show('/guild/-/quests?view=board');
    const claimed = await screen.findByRole('region', { name: 'Claimed' });
    expect(await within(claimed).findByRole('link', { name: /Claimed one/ })).toBeInTheDocument();
    expect(within(screen.getByRole('region', { name: 'In review' })).getByText(/Reviewed one/)).toBeInTheDocument();
    expect(within(screen.getByRole('region', { name: 'Done' })).getByText(/Done one/)).toBeInTheDocument();
    expect(within(screen.getByRole('region', { name: 'Open' })).queryByText(/Claimed one/)).not.toBeInTheDocument();
  });

  it('claim_button_only_when_allowed', async () => {
    const fetch = mockApi({
      ...base,
      [`${P}/issues/1`]: issue({ can: { ...issue().can, claim: true } }),
      [`${P}/issues/1/claim`]: () => issue({ assignee: carol, column: 'claimed' }),
    });
    show('/guild/-/quests/1');
    await userEvent.click(await screen.findByRole('button', { name: 'Claim this quest' }));
    await waitFor(() => expect(fetch.mock.calls.some(([u, i]) => String(u).endsWith('/issues/1/claim') && i?.method === 'POST')).toBe(true));
    cleanup();
    vi.unstubAllGlobals();
    mockApi({ ...base, [`${P}/issues/1`]: issue() });
    show('/guild/-/quests/1');
    await screen.findByRole('heading', { name: /Slay the dragon/ });
    expect(screen.queryByRole('button', { name: 'Claim this quest' })).not.toBeInTheDocument();
  });

  it('fund_form_shows_budget_and_handles_insufficient_gold', async () => {
    mockApi({
      ...base,
      '/me/purse': { ...base['/me/purse'], budget: 300, is_manager: true },
      [`${P}/issues/1`]: issue({ can: { ...issue().can, fund: true } }),
      [`${P}/issues/1/bounty`]: () => apiError(409, 'insufficient_gold', 'not enough gold'),
    });
    show('/guild/-/quests/1');
    expect(await screen.findByText(/Your budget: 300 gold/)).toBeInTheDocument();
    const amount = screen.getByRole('spinbutton', { name: 'Add gold' });
    await userEvent.type(amount, '400');
    await userEvent.click(screen.getByRole('button', { name: 'Add to bounty' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Your budget does not cover that.');
  });
});
