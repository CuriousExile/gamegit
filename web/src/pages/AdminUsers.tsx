import { AdminTabs } from '../ui/MainNav';
import { useState, type FormEvent } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api, ApiError, type AdminUser } from '../api';

function CreateUser() {
  const qc = useQueryClient();
  const [f, setF] = useState({ username: '', display_name: '', email: '', password: '', is_admin: false });
  const create = useMutation({
    mutationFn: () => api.createUser(f),
    onSuccess: () => {
      setF({ username: '', display_name: '', email: '', password: '', is_admin: false });
      qc.invalidateQueries({ queryKey: ['admin-users'] });
    },
  });
  return (
    <form
      className="panel stack"
      aria-label="New user"
      onSubmit={(e: FormEvent) => {
        e.preventDefault();
        create.mutate();
      }}
    >
      <h3>New user</h3>
      <div className="row">
        {(
          [
            ['username', 'Username', 'text'],
            ['display_name', 'Display name', 'text'],
            ['email', 'Email', 'email'],
            ['password', 'Password (8+ characters)', 'password'],
          ] as const
        ).map(([k, label, type]) => (
          <label key={k} className="field-block">
            {label}
            <input type={type} value={f[k]} onChange={(e) => setF({ ...f, [k]: e.target.value })} required />
          </label>
        ))}
        <label className="field-inline">
          <input type="checkbox" checked={f.is_admin} onChange={(e) => setF({ ...f, is_admin: e.target.checked })} /> Site admin
        </label>
        <button className="text-btn primary" type="submit" disabled={create.isPending}>
          Create user
        </button>
      </div>
      {create.isSuccess && <p role="status">User created.</p>}
      {create.error && <p className="form-error" role="alert">{(create.error as ApiError).message}</p>}
    </form>
  );
}

export function AdminUsersPage() {
  const qc = useQueryClient();
  const users = useQuery({ queryKey: ['admin-users'], queryFn: api.adminUsers });
  const [error, setError] = useState<string | null>(null);
  const set = useMutation({
    mutationFn: ({ u, manager }: { u: AdminUser; manager: string | null }) => api.setManager(u.id, manager),
    onMutate: () => setError(null),
    onError: (e, { u }) =>
      setError(e instanceof ApiError && e.code === 'cycle' ? `That would make ${u.display_name} their own manager.` : e instanceof ApiError ? e.message : String(e)),
    onSettled: () => {
      qc.invalidateQueries({ queryKey: ['admin-users'] });
      qc.invalidateQueries({ queryKey: ['guilds'] });
    },
  });
  if (users.error) return <p className="on-stone" role="alert">{users.error instanceof ApiError && users.error.status === 403 ? 'Administrators only.' : (users.error as Error).message}</p>;
  const list = users.data ?? [];
  return (
    <div className="repo-page game-page">
      <h1 className="mr-title">Users</h1>
      <AdminTabs current="users" />
      <p className="on-stone lead">Managers set here are kept when the directory is synchronised later.</p>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <section className="panel">
        <table className="ledger-table" aria-label="Users">
          <thead>
            <tr>
              <th>User</th>
              <th>Email</th>
              <th>Manager</th>
              <th>Admin</th>
            </tr>
          </thead>
          <tbody>
            {list.map((u) => (
              <tr key={u.id}>
                <td>
                  {u.display_name} <span className="commit-meta">@{u.username}</span>
                </td>
                <td>{u.email}</td>
                <td>
                  <select
                    className="branch-select"
                    aria-label={`Manager of ${u.display_name}`}
                    value={u.manager?.username ?? ''}
                    onChange={(e) => set.mutate({ u, manager: e.target.value || null })}
                  >
                    <option value="">No manager</option>
                    {list
                      .filter((o) => o.id !== u.id)
                      .map((o) => (
                        <option key={o.id} value={o.username}>
                          {o.display_name}
                        </option>
                      ))}
                  </select>
                </td>
                <td>{u.is_admin ? 'yes' : ''}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
      <CreateUser />
    </div>
  );
}
