import { useEffect, useState, type FormEvent } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Link, useParams } from 'react-router';
import { api, ApiError, canManage, LABEL_COLORS, type LabelColor, type MergeMethod } from '../api';
import { LabelChip } from '../ui/LabelChip';
import { Button } from '../ui/Button';
import { Frame } from '../ui/Frame';
import { Ribbon } from '../ui/Ribbon';
import { Textured } from '../ui/Textured';

const METHODS: [MergeMethod, string][] = [
  ['merge', 'Merge commit'],
  ['squash', 'Squash'],
  ['ff', 'Fast-forward'],
];

export function ProjectSettingsPage() {
  const { slug = '' } = useParams();
  const qc = useQueryClient();
  const project = useQuery({ queryKey: ['project', slug], queryFn: () => api.project(slug) });
  const settings = useQuery({ queryKey: ['settings', slug], queryFn: () => api.settings(slug) });
  const [approvals, setApprovals] = useState(1);
  const [methods, setMethods] = useState<MergeMethod[]>([]);
  const [share, setShare] = useState(100);
  useEffect(() => {
    if (settings.data) {
      setApprovals(settings.data.required_approvals);
      setMethods(settings.data.merge_methods);
      setShare(settings.data.reviewer_share_permille ?? 100);
    }
  }, [settings.data]);
  const save = useMutation({
    mutationFn: () => api.putSettings(slug, { required_approvals: approvals, merge_methods: methods, reviewer_share_permille: share }),
    onSuccess: (s) => qc.setQueryData(['settings', slug], s),
  });
  if (settings.error) return <p className="on-stone" role="alert">This project does not exist or you are not a member.</p>;
  const editable = !!project.data && canManage(project.data.role);
  return (
    <Frame seedKey={`board:settings:${slug}`} className="board narrow">
      <Textured kind="wood" seedKey={`board:settings:${slug}:back`} opts={{ dir: 'v', plank: 15, dark: true }} className="backboard">
        <Ribbon banner seedKey={`banner:settings:${slug}`} className="board-banner">
          Project settings
        </Ribbon>
        <p className="on-wood">
          <Link to={`/p/${encodeURIComponent(slug)}`}>{project.data?.name ?? slug}</Link>
        </p>
        <form
          className="stack on-wood settings-form"
          onSubmit={(e: FormEvent) => {
            e.preventDefault();
            save.mutate();
          }}
        >
          <label className="field-block">
            Required approvals (0-10)
            <input type="number" min={0} max={10} value={approvals} disabled={!editable} onChange={(e) => setApprovals(Number(e.target.value))} />
          </label>
          <fieldset disabled={!editable}>
            <legend>Allowed merge methods</legend>
            {METHODS.map(([m, label]) => (
              <label key={m} className="plain-toggle">
                <input
                  type="checkbox"
                  checked={methods.includes(m)}
                  onChange={(e) => setMethods(e.target.checked ? [...methods, m] : methods.filter((x) => x !== m))}
                />{' '}
                {label}
              </label>
            ))}
          </fieldset>
          <label className="field-block">
            Reviewers' share of quest bounties (permille, 0-1000; copied onto each new quest)
            <input type="number" min={0} max={1000} value={share} disabled={!editable} onChange={(e) => setShare(Number(e.target.value))} />
          </label>
          {editable && (
            <div>
              <Button variant="brass" type="submit" disabled={save.isPending || methods.length === 0}>
                Save
              </Button>
            </div>
          )}
          {save.isSuccess && <p role="status">Saved.</p>}
          {save.error && <p className="form-error" role="alert">{(save.error as ApiError).message}</p>}
          {!editable && <p>Only maintainers can change these rules.</p>}
        </form>
        {editable && <LabelsEditor slug={slug} />}
        {editable && <MilestonesEditor slug={slug} />}
      </Textured>
    </Frame>
  );
}

function LabelsEditor({ slug }: { slug: string }) {
  const qc = useQueryClient();
  const labels = useQuery({ queryKey: ['labels', slug], queryFn: () => api.labels(slug) });
  const [name, setName] = useState('');
  const [color, setColor] = useState<LabelColor>('ember');
  const refresh = () => qc.invalidateQueries({ queryKey: ['labels', slug] });
  const add = useMutation({ mutationFn: () => api.createLabel(slug, name.trim(), color), onSuccess: () => (setName(''), refresh()) });
  const del = useMutation({ mutationFn: (id: number) => api.deleteLabel(slug, id), onSuccess: refresh });
  return (
    <section className="panel settings-section" aria-label="Quest labels">
      <h3>Quest labels</h3>
      <ul className="plain-list">
        {labels.data?.map((l) => (
          <li key={l.id} className="field-inline">
            <LabelChip label={l} />
            <button className="text-btn small" onClick={() => del.mutate(l.id)} aria-label={`Delete label ${l.name}`}>
              Delete
            </button>
          </li>
        ))}
      </ul>
      <form
        className="row"
        onSubmit={(e: FormEvent) => {
          e.preventDefault();
          add.mutate();
        }}
      >
        <label className="field-block">
          Name
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={50} required />
        </label>
        <label className="field-block">
          Colour
          <select className="branch-select" value={color} onChange={(e) => setColor(e.target.value as LabelColor)}>
            {LABEL_COLORS.map((c) => (
              <option key={c} value={c}>
                {c}
              </option>
            ))}
          </select>
        </label>
        <LabelChip label={{ name: name || 'preview', color }} />
        <button className="text-btn primary" type="submit" disabled={!name.trim()}>
          Add label
        </button>
      </form>
      {add.error && <p className="form-error" role="alert">{(add.error as ApiError).message}</p>}
    </section>
  );
}

function MilestonesEditor({ slug }: { slug: string }) {
  const qc = useQueryClient();
  const milestones = useQuery({ queryKey: ['milestones', slug], queryFn: () => api.milestones(slug) });
  const [title, setTitle] = useState('');
  const [due, setDue] = useState('');
  const refresh = () => qc.invalidateQueries({ queryKey: ['milestones', slug] });
  const add = useMutation({ mutationFn: () => api.createMilestone(slug, title.trim(), due || null), onSuccess: () => (setTitle(''), setDue(''), refresh()) });
  const toggle = useMutation({
    mutationFn: (m: Parameters<typeof api.updateMilestone>[1]) => api.updateMilestone(slug, { ...m, state: m.state === 'open' ? 'closed' : 'open' }),
    onSuccess: refresh,
  });
  return (
    <section className="panel settings-section" aria-label="Milestones">
      <h3>Milestones</h3>
      <ul className="plain-list">
        {milestones.data?.map((m) => (
          <li key={m.id} className="field-inline">
            {m.title} {m.due_on && <span className="commit-meta">due {m.due_on}</span>} <span className="commit-meta">({m.state})</span>
            <button className="text-btn small" onClick={() => toggle.mutate(m)}>
              {m.state === 'open' ? 'Close' : 'Reopen'}
            </button>
          </li>
        ))}
      </ul>
      <form
        className="row"
        onSubmit={(e: FormEvent) => {
          e.preventDefault();
          add.mutate();
        }}
      >
        <label className="field-block">
          Title
          <input value={title} onChange={(e) => setTitle(e.target.value)} maxLength={100} required />
        </label>
        <label className="field-block">
          Due (optional)
          <input type="date" value={due} onChange={(e) => setDue(e.target.value)} />
        </label>
        <button className="text-btn primary" type="submit" disabled={!title.trim()}>
          Add milestone
        </button>
      </form>
      {add.error && <p className="form-error" role="alert">{(add.error as ApiError).message}</p>}
    </section>
  );
}
