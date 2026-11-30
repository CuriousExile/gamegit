import { vi } from 'vitest';

export type Handler = (method: string, body: unknown, query: URLSearchParams) => unknown | Response;

/** Stubs fetch for /api/v1 routes (exact path match; longest key wins). */
export function mockApi(routes: Record<string, unknown | Handler>) {
  const fetch = vi.fn(async (url: string, init?: RequestInit) => {
    const full = String(url).replace(/^\/api\/v1/, '');
    const [path, query = ''] = full.split('?');
    const method = init?.method ?? 'GET';
    const body = init?.body ? JSON.parse(String(init.body)) : undefined;
    const v = routes[path];
    if (v === undefined) return new Response(JSON.stringify({ error: { code: 'not_found', message: path } }), { status: 404 });
    const data = typeof v === 'function' ? (v as Handler)(method, body, new URLSearchParams(query)) : v;
    if (data instanceof Response) return data;
    return new Response(JSON.stringify(data ?? null), { status: method === 'POST' ? 201 : 200 });
  });
  vi.stubGlobal('fetch', fetch);
  return fetch;
}

export function apiError(status: number, code: string, message: string) {
  return new Response(JSON.stringify({ error: { code, message } }), { status });
}

/** Opens a themed Select (ui/Select) and clicks the option with that accessible name. */
export async function pickOption(combobox: HTMLElement, optionName: string) {
  const { default: userEvent } = await import('@testing-library/user-event');
  const { screen } = await import('@testing-library/react');
  await userEvent.click(combobox);
  await userEvent.click(screen.getByRole('option', { name: optionName }));
}
