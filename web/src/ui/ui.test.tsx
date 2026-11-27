import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { describe, expect, it, vi } from 'vitest';
import { Button } from './Button';
import { ContextMenu } from './ContextMenu';
import { LoginPage } from '../pages/Login';

describe('ui kit', () => {
  it('button_is_keyboard_activatable', async () => {
    const onClick = vi.fn();
    render(<Button variant="brass" onClick={onClick}>Accept Quest</Button>);
    const btn = screen.getByRole('button', { name: 'Accept Quest' });
    btn.focus();
    await userEvent.keyboard('{Enter}');
    await userEvent.keyboard(' ');
    expect(onClick).toHaveBeenCalledTimes(2);
  });

  it('context_menu_opens_on_right_click_and_closes_on_escape', async () => {
    const onSelect = vi.fn();
    render(
      <ContextMenu items={[{ label: 'Copy link', onSelect }, { label: 'Watch', onSelect: () => {} }]}>
        <div>notice</div>
      </ContextMenu>,
    );
    fireEvent.contextMenu(screen.getByText('notice'), { clientX: 10, clientY: 10 });
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await userEvent.keyboard('{ArrowDown}');
    expect(screen.getByRole('menuitem', { name: 'Watch' })).toHaveFocus();
    await userEvent.keyboard('{Escape}');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    fireEvent.contextMenu(screen.getByText('notice'), { clientX: 10, clientY: 10 });
    await userEvent.click(screen.getByRole('menuitem', { name: 'Copy link' }));
    expect(onSelect).toHaveBeenCalledOnce();
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('shift_right_click_does_not_open_custom_menu', () => {
    render(
      <ContextMenu items={[{ label: 'Copy link', onSelect: () => {} }]}>
        <div>notice</div>
      </ContextMenu>,
    );
    const ev = fireEvent.contextMenu(screen.getByText('notice'), { shiftKey: true });
    expect(ev).toBe(true); // default not prevented => native menu shows
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('login_form_posts_credentials', async () => {
    const fetchMock = vi.fn().mockResolvedValue(new Response(JSON.stringify({ id: 1, username: 'alice', display_name: 'alice', email: 'a@x', is_admin: false }), { status: 200, headers: { 'content-type': 'application/json' } }));
    vi.stubGlobal('fetch', fetchMock);
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter>
          <LoginPage />
        </MemoryRouter>
      </QueryClientProvider>,
    );
    await userEvent.type(screen.getByLabelText('Username'), 'alice');
    await userEvent.type(screen.getByLabelText('Password'), 'pw-alice-123');
    await userEvent.click(screen.getByRole('button', { name: 'Enter the Hall' }));
    await waitFor(() => expect(fetchMock).toHaveBeenCalled());
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe('/api/v1/session');
    expect(init.method).toBe('POST');
    expect(new Headers(init.headers).get('X-Gamegit-Csrf')).toBe('1');
    expect(JSON.parse(init.body)).toEqual({ username: 'alice', password: 'pw-alice-123' });
    vi.unstubAllGlobals();
  });
});
