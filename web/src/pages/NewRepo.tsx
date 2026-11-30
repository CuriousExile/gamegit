import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useState, type FormEvent } from 'react';
import { useNavigate, useSearchParams } from 'react-router';
import { api, ApiError, canManage, type Visibility } from '../api';
import { repoHref } from '../paths';
import { Select } from '../ui/Select';

/** Create a repository under my name or a team I maintain. */
export function NewRepoPage() {
  const [sp] = useSearchParams();
  const me = useQuery({ queryKey: ['me'], queryFn: api.me });
  const teams = useQuery({ queryKey: ['projects'], queryFn: api.projects });
  const mine = me.data?.namespace ?? me.data?.username.toLowerCase();
  const owners = [
    ...(mine ? [{ value: mine, label: `${mine} (you)` }] : []),
    ...(teams.data ?? []).filter((p) => canManage(p.role)).map((p) => ({ value: p.slug, label: p.name })),
  ];
  const [owner, setOwner] = useState(sp.get('owner') ?? '');
  const chosen = owner || mine || '';
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [visibility, setVisibility] = useState<Visibility>('public');
  const qc = useQueryClient();
  const nav = useNavigate();
  const m = useMutation({
    mutationFn: () => api.createRepo(chosen, name, { visibility, description }),
    onSuccess: (r) => {
      qc.invalidateQueries({ queryKey: ['repos'] });
      qc.invalidateQueries({ queryKey: ['owner', chosen] });
      nav(repoHref(r.owner, r.name));
    },
  });
  return (
    <div className="page narrow">
      <h1 className="page-title">New repository</h1>
      <form
        className="stack"
        onSubmit={(e: FormEvent) => {
          e.preventDefault();
          m.mutate();
        }}
      >
        <div className="row">
          <div className="field-block">
            Owner
            <Select label="Owner" value={chosen} onChange={setOwner} options={owners.some((o) => o.value === chosen) ? owners : [...owners, { value: chosen, label: chosen }]} />
          </div>
          <span className="slash">/</span>
          <label className="field-block grow">
            Repository name
            <input value={name} onChange={(e) => setName(e.target.value.toLowerCase())} pattern="[a-z0-9][a-z0-9._\-]{0,62}" required autoFocus />
          </label>
        </div>
        <label className="field-block">
          Description (optional)
          <input value={description} onChange={(e) => setDescription(e.target.value)} maxLength={300} />
        </label>
        <fieldset className="vis-choice">
          <legend>Visibility</legend>
          <label>
            <input type="radio" name="vis" checked={visibility === 'public'} onChange={() => setVisibility('public')} /> <strong>Public</strong>
            <span className="muted"> — everyone signed in to this Gamegit can see and clone it. Only members push.</span>
          </label>
          <label>
            <input type="radio" name="vis" checked={visibility === 'private'} onChange={() => setVisibility('private')} /> <strong>Private</strong>
            <span className="muted"> — only you{chosen !== mine ? ' and the team’s members' : ''} can see it.</span>
          </label>
        </fieldset>
        {m.error && (
          <p className="form-error" role="alert">
            {(m.error as ApiError).message}
          </p>
        )}
        <div>
          <button type="submit" className="text-btn primary" disabled={m.isPending || !chosen}>
            Create repository
          </button>
        </div>
      </form>
    </div>
  );
}
