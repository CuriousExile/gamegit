import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter, Route, Routes } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RepoPage } from './Repo';

const detail = { name: 'castle', default_branch: 'main', clone_url: 'http://h/guild/castle.git', created_at: '', refs: [] };

describe('repo page', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('copy_without_clipboard_api_does_not_claim_success', async () => {
    vi.stubGlobal('fetch', vi.fn(async (url: string) => new Response(JSON.stringify(url.endsWith('/branches') ? [] : detail), { status: 200 })));
    vi.stubGlobal('navigator', { ...navigator, clipboard: undefined });
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/p/guild/r/castle']}>
          <Routes>
            <Route path="/p/:slug/r/:name" element={<RepoPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    );
    await screen.findByText(/git clone http:\/\/h\/guild\/castle.git/);
    await userEvent.click(screen.getByRole('button', { name: 'Copy' }));
    await waitFor(() => expect(screen.getByRole('button', { name: /select/i })).toBeInTheDocument());
    expect(screen.queryByRole('button', { name: 'Copied' })).not.toBeInTheDocument();
  });
});
