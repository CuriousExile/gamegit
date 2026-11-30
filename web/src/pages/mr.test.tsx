import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter, Route, Routes } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { FileDiff, Mr, Score } from '../api';
import { ScoreBreakdown } from '../ui/ScoreBreakdown';
import { MergeRequestPage } from './MergeRequest';

const R = '/projects/guild/repos/castle';
const alice = { id: 1, username: 'alice', display_name: 'Alice' };
const bob = { id: 2, username: 'bob', display_name: 'Bob' };

function mr(over: Partial<Mr> = {}): Mr {
  return {
    number: 1,
    title: 'Add b',
    description: 'Adds `b`.',
    author: alice,
    source_branch: 'feature',
    target_branch: 'main',
    head_oid: 'a'.repeat(40),
    base_oid: 'b'.repeat(40),
    state: 'open',
    merge_method: null,
    merged_by: null,
    merged_at: null,
    merge_commit_oid: null,
    created_at: '2026-11-29T10:00:00Z',
    updated_at: '2026-11-29T10:00:00Z',
    source_missing: false,
    mergeability: { can_merge: true, blockers: [], conflicts: [] },
    approvals: [],
    can: { edit: true, approve: false, merge: true, comment: true },
    ...over,
  };
}

const diff: FileDiff = {
  path: 'src/lib.rs',
  old_path: null,
  status: 'modified',
  old_oid: 'c'.repeat(40),
  new_oid: 'd'.repeat(40),
  old_mode: '100644',
  new_mode: '100644',
  binary: false,
  too_large: false,
  submodule: false,
  additions: 1,
  deletions: 1,
  hunks: [
    {
      old_start: 1,
      old_lines: 2,
      new_start: 1,
      new_lines: 2,
      lines: [
        { kind: 'context', old: 1, new: 1, text: 'fn a() {' },
        { kind: 'del', old: 2, new: null, text: '    1' },
        { kind: 'add', old: null, new: 2, text: '    2' },
      ],
    },
  ],
};

const readyScore: Score = {
  status: 'ready',
  scorer_version: 1,
  base_oid: 'b'.repeat(40),
  head_oid: 'a'.repeat(40),
  is_final: false,
  total_milli: 12_340,
  points: 12,
  report: {
    scorer_version: 1,
    total_milli: 12_340,
    items: [
      { path: 'src/lib.rs', unit: 'b', kind: 'added', points_milli: 9_000, reasons: [{ line: 5, text: 'new branch', points_milli: 3_000 }] },
      { path: 'src/lib.rs', unit: 'a', kind: 'refactor', points_milli: 1_340, reasons: [] },
      { path: 'README.md', unit: null, kind: 'ignored', points_milli: 0, reasons: [{ line: null, text: 'documentation', points_milli: 0 }] },
      { path: '', unit: null, kind: 'reach', points_milli: 2_000, reasons: [] },
    ],
  },
};

type Handler = (method: string, body: unknown) => unknown;

function server(m: Mr, extra: Record<string, unknown | Handler> = {}) {
  const routes: Record<string, unknown | Handler> = {
    [`${R}/mrs/1/score`]: readyScore,
    [`${R}/mrs/1/comments`]: [],
    [`${R}/mrs/1/diff`]: { files: [diff], truncated: false },
    [`${R}/mrs/1/commits`]: [],
    [`${R}/mrs/1`]: m,
    [`${R}/branches`]: [],
    '/projects/guild/settings': { required_approvals: 1, merge_methods: ['merge', 'squash', 'ff'] },
    '/me': { ...alice, email: 'a@x', is_admin: false },
    ...extra,
  };
  const fetch = vi.fn(async (url: string, init?: RequestInit) => {
    const path = url.replace(/^\/api\/v1/, '').split('?')[0];
    const method = init?.method ?? 'GET';
    const body = init?.body ? JSON.parse(String(init.body)) : undefined;
    const key = Object.keys(routes)
      .filter((k) => path === k)
      .sort((a, b) => b.length - a.length)[0];
    if (!key) return new Response(JSON.stringify({ error: { code: 'not_found', message: path } }), { status: 404 });
    const v = routes[key];
    const data = typeof v === 'function' ? (v as Handler)(method, body) : v;
    return new Response(JSON.stringify(data), { status: method === 'POST' && key.endsWith('/comments') ? 201 : 200 });
  });
  vi.stubGlobal('fetch', fetch);
  return fetch;
}

function show(tab = 'overview') {
  render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <MemoryRouter initialEntries={[`/guild/castle/mrs/1?tab=${tab}`]}>
        <Routes>
          <Route path="/:slug/:name/mrs/:number" element={<MergeRequestPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe('merge request page', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('mr_overview_shows_blockers_in_words', async () => {
    server(
      mr({
        mergeability: {
          can_merge: false,
          blockers: [{ kind: 'approvals', have: 0, need: 2 }, { kind: 'conflicts' }, { kind: 'source_missing' }],
          conflicts: ['src/lib.rs', 'docs/x.md'],
        },
      }),
    );
    show();
    expect(await screen.findByText('Needs 2 approvals (has 0).')).toBeInTheDocument();
    expect(screen.getByText('The source branch was deleted.')).toBeInTheDocument();
    const list = screen.getByRole('list', { name: 'Conflicting files' });
    expect(within(list).getAllByRole('listitem').map((li) => li.textContent)).toEqual(['src/lib.rs', 'docs/x.md']);
    expect(screen.getByRole('button', { name: 'Merge' })).toBeDisabled();
    expect(await screen.findByText('⚔ 12 pts')).toBeInTheDocument();
  });

  it('approve_button_hidden_for_author', async () => {
    server(mr({ can: { edit: true, approve: false, merge: true, comment: true } }));
    show();
    await screen.findByText('Add b');
    expect(screen.queryByRole('button', { name: 'Approve' })).not.toBeInTheDocument();
    vi.unstubAllGlobals();
  });

  it('approver_sees_approve_and_stale_approvals_greyed', async () => {
    const fetch = server(
      mr({
        author: bob,
        can: { edit: false, approve: true, merge: true, comment: true },
        approvals: [{ user: bob, head_oid: 'e'.repeat(40), stale: true, created_at: '2026-11-29T10:00:00Z' }],
      }),
      { [`${R}/mrs/1/approve`]: mr({ author: bob }) },
    );
    show();
    expect(await screen.findByText(/approved an older version/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Approve' }));
    await waitFor(() => expect(fetch.mock.calls.some(([u, i]) => String(u).endsWith('/approve') && i?.method === 'POST')).toBe(true));
  });

  it('merge_widget_offers_only_allowed_methods', async () => {
    const fetch = server(mr(), {
      '/projects/guild/settings': { required_approvals: 0, merge_methods: ['squash', 'ff'] },
      [`${R}/mrs/1/merge`]: { ...mr({ state: 'merged', merge_method: 'squash' }), final_points: 12 },
    });
    show();
    const select = await screen.findByRole('combobox', { name: 'Merge method' });
    await waitFor(() => expect(select).toHaveTextContent('Squash'));
    await userEvent.click(select);
    expect(screen.getAllByRole('option').map((o) => o.getAttribute('aria-label'))).toEqual(['Squash', 'Fast-forward']);
    await userEvent.keyboard('{Escape}');
    expect(screen.getByRole('textbox', { name: 'Squash commit message' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Merge' }));
    await waitFor(() => {
      const call = fetch.mock.calls.find(([u]) => String(u).endsWith('/merge'));
      expect(JSON.parse(String(call![1]!.body))).toMatchObject({ method: 'squash' });
    });
  });

  it('inline_comment_form_submits_anchor', async () => {
    const posted: unknown[] = [];
    server(mr(), {
      [`${R}/mrs/1/comments`]: (method: string, body: unknown) => {
        if (method === 'POST') {
          posted.push(body);
          return { id: 9, body: 'x', path: 'src/lib.rs', side: 'new', line: 2, parent_id: null };
        }
        return [];
      },
    });
    show('changes');
    await userEvent.click(await screen.findByRole('button', { name: 'Comment on new line 2' }));
    await userEvent.type(screen.getByRole('textbox', { name: 'Comment on src/lib.rs line 2' }), 'Why 2?');
    await userEvent.click(screen.getByRole('button', { name: 'Add comment' }));
    await waitFor(() => expect(posted).toEqual([{ body: 'Why 2?', path: 'src/lib.rs', side: 'new', line: 2 }]));
  });

  it('suggest_change_prefills_current_line', async () => {
    server(mr());
    show('changes');
    await userEvent.click(await screen.findByRole('button', { name: 'Comment on new line 2' }));
    await userEvent.click(screen.getByRole('button', { name: 'Suggest change' }));
    expect(screen.getByRole('textbox', { name: 'Comment on src/lib.rs line 2' })).toHaveValue('```suggestion\n    2\n```\n');
  });

  it('inline_threads_render_under_their_line_with_apply', async () => {
    const thread = {
      id: 5,
      author: bob,
      body: '```suggestion\n    3\n```',
      parent_id: null,
      path: 'src/lib.rs',
      side: 'new',
      line: 2,
      line_start: null,
      commit_oid: 'a'.repeat(40),
      context: '    2',
      outdated: false,
      resolved: false,
      suggestion: { lines: ['    3'], applied_oid: null },
      created_at: '2026-11-29T10:00:00Z',
      edited_at: null,
      deleted: false,
    };
    server(mr(), { [`${R}/mrs/1/comments`]: [thread] });
    show('changes');
    expect(await screen.findByRole('button', { name: 'Apply suggestion' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Resolve thread' })).toBeInTheDocument();
  });

  it('guests_see_no_merge_panel', async () => {
    const fetch = server(mr({ can: { edit: false, approve: false, merge: false, comment: false } }));
    show();
    expect(await screen.findByRole('heading', { name: /Add b/ })).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Merge' })).toBeNull();
    expect(fetch.mock.calls.some(([u]) => String(u).endsWith('/settings'))).toBe(false);
  });

  it('merged_by_push_shows_no_xp_notice', async () => {
    server(mr({ state: 'merged', merge_method: 'push', can: { edit: true, approve: false, merge: false, comment: true } }), {
      [`${R}/mrs/1/score`]: { status: 'none', scorer_version: 1, base_oid: null, head_oid: null, is_final: true },
    });
    show('score');
    expect(await screen.findByText('Merged outside Gamegit — no XP.')).toBeInTheDocument();
  });
});

describe('score breakdown', () => {
  it('score_breakdown_groups_by_file_and_labels_preview', () => {
    render(
      <MemoryRouter>
        <ScoreBreakdown score={readyScore} changesHref={(p, l) => `/changes#${p}-L${l}`} />
      </MemoryRouter>,
    );
    expect(screen.getByText(/Preview — the final score is computed when the merge request merges/)).toBeInTheDocument();
    expect(screen.getByText('12.340')).toBeInTheDocument();
    const lib = screen.getByRole('region', { name: 'src/lib.rs' });
    expect(within(lib).getByText('added')).toBeInTheDocument();
    expect(within(lib).getByText('refactor')).toBeInTheDocument();
    expect(within(lib).getByText('9.000')).toBeInTheDocument();
    expect(within(lib).getByRole('link', { name: 'L5' })).toHaveAttribute('href', '/changes#src/lib.rs-L5');
    expect(screen.getByRole('region', { name: 'README.md' })).toHaveTextContent('ignored');
    expect(screen.getByRole('region', { name: 'Whole change' })).toHaveTextContent('reach');
    render(
      <MemoryRouter>
        <ScoreBreakdown score={{ ...readyScore, is_final: true }} changesHref={() => '#'} />
      </MemoryRouter>,
    );
    expect(screen.getByText('Final (scorer v1)')).toBeInTheDocument();
  });

  it('mr_page_shows_ineligible_reason', async () => {
    server(
      mr({
        quests: [
          { number: 1, title: 'Slay the dragon', state: 'open', bounty: 1000, assignee: bob, eligible: false, reason: 'claimed_by_other' },
          { number: 2, title: 'Feed the cat', state: 'open', bounty: 50, assignee: null, eligible: true, reason: null },
        ],
      }),
    );
    show();
    expect(await screen.findByText('Claimed by Bob: this merge request will not resolve it.')).toBeInTheDocument();
    expect(screen.getByText('Merging pays 50 gold.')).toBeInTheDocument();
  });

  it('mr_page_shows_rewards_after_merge', async () => {
    server(
      mr({
        state: 'merged',
        merge_method: 'merge',
        rewards: {
          xp: [{ user: alice, xp_milli: 12_000 }, { user: bob, xp_milli: 1_200 }],
          payouts: [{ issue_number: 1, legs: [{ user: alice, gold: 900 }, { user: bob, gold: 100 }] }],
          reverted: { by_mr: 2, commit: null },
        },
      }),
    );
    show();
    const panel = await screen.findByRole('region', { name: 'Rewards' });
    const items = within(panel).getAllByRole('listitem').map((li) => li.textContent);
    expect(items).toEqual(expect.arrayContaining(['Alice: +12 XP', 'Bob: +1.2 XP', 'Alice: 900 gold']));
    expect(within(panel).getAllByRole('link', { name: 'Alice (@alice)' })[0]).toHaveAttribute('href', '/u/alice');
    expect(screen.getByText(/Reverted by !2: its XP and gold were taken back./)).toBeInTheDocument();
  });

  it('merged_mr_says_it_resolved_its_quest', async () => {
    server(
      mr({
        state: 'merged',
        merge_method: 'merge',
        quests: [{ number: 1, title: 'Slay the dragon', state: 'closed', bounty: 0, assignee: null, eligible: false, reason: 'closed', resolved_here: true }],
        rewards: { xp: [], payouts: [], reverted: null },
      }),
    );
    show();
    expect(await screen.findByText('Resolved by this merge.')).toBeInTheDocument();
  });

  it('mr_page_explains_self_funded_quest', async () => {
    server(mr({ quests: [{ number: 3, title: 'Own quest', state: 'open', bounty: 500, assignee: null, eligible: false, reason: 'funded_by_author' }] }));
    show();
    expect(await screen.findByText('The author put gold on this quest, so this merge request will not resolve it.')).toBeInTheDocument();
  });
});
