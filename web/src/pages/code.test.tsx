import { render, screen } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter, Route, Routes } from 'react-router';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RepoCodePage } from './RepoCode';

function respond(routes: Record<string, unknown>) {
  return vi.fn(async (url: string) => {
    const path = decodeURIComponent(url.replace(/^\/api\/v1/, ''));
    const key = Object.keys(routes).find((k) => path.startsWith(k));
    if (!key) return new Response(JSON.stringify({ error: { code: 'not_found', message: path } }), { status: 404 });
    return new Response(JSON.stringify(routes[key]), { status: 200 });
  });
}

describe('code pages', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('tree_page_links_dirs_and_files_with_encoded_query', async () => {
    const fetch = respond({
      '/projects/guild/repos/castle/branches': [
        { name: 'feature/x', oid: 'b'.repeat(40), is_default: false },
        { name: 'main', oid: 'a'.repeat(40), is_default: true },
      ],
      '/projects/guild/repos/castle/tree': {
        rev_oid: 'b'.repeat(40),
        path: 'dir with space',
        entries: [
          { name: 'inner', kind: 'tree', mode: '040000', oid: 'c'.repeat(40) },
          { name: 'ünï.rs', kind: 'blob', mode: '100644', oid: 'd'.repeat(40) },
        ],
      },
    });
    vi.stubGlobal('fetch', fetch);
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/p/guild/r/castle/tree?rev=feature%2Fx&path=dir%20with%20space']}>
          <Routes>
            <Route path="/p/:slug/r/:name/tree" element={<RepoCodePage mode="tree" />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    );
    const dir = await screen.findByRole('link', { name: 'inner' });
    expect(dir).toHaveAttribute('href', '/p/guild/r/castle/tree?rev=feature%2Fx&path=dir%20with%20space%2Finner');
    const f = screen.getByRole('link', { name: 'ünï.rs' });
    expect(f).toHaveAttribute('href', '/p/guild/r/castle/blob?rev=feature%2Fx&path=dir%20with%20space%2F%C3%BCn%C3%AF.rs');
    expect(fetch.mock.calls.map((c) => c[0])).toContain('/api/v1/projects/guild/repos/castle/tree?rev=feature%2Fx&path=dir%20with%20space');
    expect(await screen.findByRole('combobox', { name: 'Branch' })).toHaveTextContent('feature/x');
    for (const l of screen.getAllByRole('link', { name: 'castle' })) {
      expect(l).toHaveAttribute('href', '/p/guild/r/castle/tree?rev=feature%2Fx');
    }
  });
});
