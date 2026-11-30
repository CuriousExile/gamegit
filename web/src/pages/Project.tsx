import { useState, type FormEvent } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Link, useParams } from 'react-router';
import { api, ApiError, canManage } from '../api';
import { Button } from '../ui/Button';
import { Frame } from '../ui/Frame';
import { TextInput } from '../ui/Input';
import { Notice } from '../ui/Notice';
import { Ribbon } from '../ui/Ribbon';
import { Sprite } from '../ui/Sprite';
import { Textured } from '../ui/Textured';

export function ProjectPage() {
  const { slug = '' } = useParams();
  const project = useQuery({ queryKey: ['project', slug], queryFn: () => api.project(slug) });
  const repos = useQuery({ queryKey: ['repos', slug], queryFn: () => api.repos(slug) });
  const quests = useQuery({ queryKey: ['issues', slug, { state: 'open' }], queryFn: () => api.issues(slug, { state: 'open' }), enabled: !!project.data && project.data.role !== 'guest' });
  const [name, setName] = useState('');
  const qc = useQueryClient();
  const create = useMutation({
    mutationFn: () => api.createRepo(slug, name),
    onSuccess: () => {
      setName('');
      qc.invalidateQueries({ queryKey: ['repos', slug] });
    },
  });
  if (project.error) return <p className="on-stone" role="alert">This project does not exist or you are not a member.</p>;
  const p = project.data;
  return (
    <Frame seedKey={`board:project:${slug}`} className="board">
      <Textured kind="wood" seedKey={`board:project:${slug}:back`} opts={{ dir: 'v', plank: 15, dark: true }} className="backboard">
        <Ribbon banner seedKey={`banner:${slug}`} className="board-banner">{p?.name ?? slug}</Ribbon>
        {p?.description && <p className="on-wood lead">{p.description}</p>}
        <p className="on-wood project-links">
          {p && p.role !== 'guest' && (
            <Link to={`/p/${encodeURIComponent(slug)}/quests`} className="text-btn primary">
              <Sprite name="scroll" scale={2} /> Quests{quests.data ? ` (${quests.data.length >= 50 ? '50+' : quests.data.length} open)` : ''}
            </Link>
          )}
          {p && canManage(p.role) && <Link to={`/p/${encodeURIComponent(slug)}/settings`}>Project settings</Link>}
        </p>
        <h2 className="on-wood section-title">Repositories</h2>
        <div className="notes">
          {repos.data?.map((r) => (
            <Link key={r.name} to={`/p/${slug}/r/${r.name}`} className="note-link">
              <Notice seedKey={`repo:${slug}/${r.name}`}>
                <div className="note-title">
                  <Sprite name="scroll" scale={2} /> {r.name}
                </div>
                <div className="note-meta">
                  <span className="mono">{r.default_branch}</span>
                </div>
              </Notice>
            </Link>
          ))}
          {repos.data?.length === 0 && <p className="on-wood">No repositories yet.</p>}
        </div>
        {p && canManage(p.role) && (
          <Textured kind="wood" seedKey={`shelf:${slug}`} opts={{ plank: 9 }} className="shelf">
            <form
              className="row grow"
              onSubmit={(e: FormEvent) => {
                e.preventDefault();
                create.mutate();
              }}
            >
              <TextInput label="New repository" value={name} onChange={(e) => setName(e.target.value.toLowerCase())} required className="grow on-wood-label" />
              <Button variant="brass" type="submit" disabled={create.isPending}>
                Create
              </Button>
            </form>
            {create.error && <p className="form-error on-wood" role="alert">{(create.error as ApiError).message}</p>}
          </Textured>
        )}
      </Textured>
    </Frame>
  );
}
