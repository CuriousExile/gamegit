import { useState, type FormEvent } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Link, useNavigate } from 'react-router';
import { api, ApiError } from '../api';
import { ownerHref } from '../paths';

/** Teams I belong to (shared namespaces with members, quests and gold), and founding one. */
export function TeamsPage() {
  const q = useQuery({ queryKey: ['projects'], queryFn: api.projects });
  const [slug, setSlug] = useState('');
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const qc = useQueryClient();
  const nav = useNavigate();
  const m = useMutation({
    mutationFn: () => api.createProject({ slug, name, description }),
    onSuccess: (p) => {
      qc.invalidateQueries({ queryKey: ['projects'] });
      nav(ownerHref(p.slug));
    },
  });
  return (
    <div className="page">
      <h1 className="page-title">Teams</h1>
      <p className="lead">
        A team owns repositories together: its members get roles, and its quests, labels and bounties are shared. Your own repositories live under your name instead.
      </p>
      {q.isLoading && <p>Loading…</p>}
      {q.error && <p role="alert">Could not load teams.</p>}
      <ul className="repo-cards">
        {q.data?.map((p) => (
          <li key={p.slug} className="repo-card">
            <div className="repo-card-head">
              <Link to={ownerHref(p.slug)} className="repo-card-name">
                {p.name}
              </Link>
              <span className="vis-tag">{p.role}</span>
            </div>
            {p.description && <p className="repo-card-desc">{p.description}</p>}
            <div className="repo-card-meta mono">{p.slug}</div>
          </li>
        ))}
      </ul>
      {q.data?.length === 0 && <p className="muted">You are not in any team yet.</p>}
      <section className="panel form-panel" aria-label="Found a team">
        <h3>Found a team</h3>
        <form
          className="stack"
          onSubmit={(e: FormEvent) => {
            e.preventDefault();
            m.mutate();
          }}
        >
          <label className="field-block">
            Name
            <input value={name} onChange={(e) => setName(e.target.value)} required maxLength={100} />
          </label>
          <label className="field-block">
            URL name
            <input value={slug} pattern="[a-z0-9][a-z0-9._\-]{0,62}" onChange={(e) => setSlug(e.target.value.toLowerCase())} required aria-describedby="team-slug-hint" />
            <span id="team-slug-hint" className="muted">
              Lowercase letters, digits, “.”, “_” or “-”. Shares names with people: /{slug || 'name'}
            </span>
          </label>
          <label className="field-block">
            Description
            <input value={description} onChange={(e) => setDescription(e.target.value)} />
          </label>
          {m.error && (
            <p className="form-error" role="alert">
              {(m.error as ApiError).message}
            </p>
          )}
          <div>
            <button type="submit" className="text-btn primary" disabled={m.isPending}>
              Found team
            </button>
          </div>
        </form>
      </section>
    </div>
  );
}
