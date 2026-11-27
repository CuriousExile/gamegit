import { useState, type FormEvent } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Link, useNavigate } from 'react-router';
import { api, ApiError } from '../api';
import { Button } from '../ui/Button';
import { ContextMenu } from '../ui/ContextMenu';
import { Frame } from '../ui/Frame';
import { TextInput } from '../ui/Input';
import { Notice } from '../ui/Notice';
import { Ribbon } from '../ui/Ribbon';
import { Textured } from '../ui/Textured';

function NewProjectForm({ onDone }: { onDone: () => void }) {
  const [slug, setSlug] = useState('');
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const qc = useQueryClient();
  const nav = useNavigate();
  const m = useMutation({
    mutationFn: () => api.createProject({ slug, name, description }),
    onSuccess: (p) => {
      qc.invalidateQueries({ queryKey: ['projects'] });
      onDone();
      nav(`/p/${p.slug}`);
    },
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    m.mutate();
  };
  return (
    <Notice seedKey="new-project" pinned={false} className="form-notice">
      <h3>Found a new project</h3>
      <form onSubmit={submit} className="stack">
        <TextInput label="Name" value={name} onChange={(e) => setName(e.target.value)} required />
        <TextInput label="Slug (used in URLs)" value={slug} pattern="[a-z0-9][a-z0-9._\-]{0,62}" onChange={(e) => setSlug(e.target.value.toLowerCase())} required />
        <TextInput label="Description" value={description} onChange={(e) => setDescription(e.target.value)} />
        {m.error && <p className="form-error" role="alert">{(m.error as ApiError).message}</p>}
        <div className="row">
          <Button variant="brass" type="submit" disabled={m.isPending}>Found it</Button>
          <Button variant="wood" onClick={onDone}>Cancel</Button>
        </div>
      </form>
    </Notice>
  );
}

export function ProjectsPage() {
  const q = useQuery({ queryKey: ['projects'], queryFn: api.projects });
  const [creating, setCreating] = useState(false);
  const nav = useNavigate();
  return (
    <Frame seedKey="board:projects" className="board">
      <Textured kind="wood" seedKey="board:projects:back" opts={{ dir: 'v', plank: 15, dark: true }} className="backboard">
        <Ribbon banner seedKey="banner:projects" className="board-banner">PROJECTS</Ribbon>
        {q.isLoading && <p className="on-wood">Unrolling the scrolls…</p>}
        {q.error && <p className="on-wood" role="alert">Could not load projects.</p>}
        <div className="notes">
          {q.data?.map((p) => (
            <ContextMenu
              key={p.slug}
              items={[
                { label: 'Open', icon: 'door', onSelect: () => nav(`/p/${p.slug}`) },
                { label: 'Copy link', icon: 'scroll', onSelect: () => navigator.clipboard?.writeText(`${location.origin}/p/${p.slug}`) },
              ]}
            >
              <Link to={`/p/${p.slug}`} className="note-link">
                <Notice seedKey={`project:${p.slug}`}>
                  <div className="note-title">{p.name}</div>
                  <div className="note-body">{p.description || <span className="ink-muted">No description yet.</span>}</div>
                  <div className="note-meta">
                    <span className="mono">{p.slug}</span>
                    <span className="role-tag">{p.role}</span>
                  </div>
                </Notice>
              </Link>
            </ContextMenu>
          ))}
          {q.data?.length === 0 && !creating && <p className="on-wood">The board is empty. Found the first project!</p>}
        </div>
        <Textured kind="wood" seedKey="shelf:projects" opts={{ plank: 9 }} className="shelf">
          {!creating && (
            <Button variant="brass" onClick={() => setCreating(true)}>
              Found a project
            </Button>
          )}
        </Textured>
        {creating && <NewProjectForm onDone={() => setCreating(false)} />}
      </Textured>
    </Frame>
  );
}
