import { useEffect, useState, type FormEvent } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Link, useParams } from 'react-router';
import { api, ApiError, canManage, type MergeMethod } from '../api';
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
  useEffect(() => {
    if (settings.data) {
      setApprovals(settings.data.required_approvals);
      setMethods(settings.data.merge_methods);
    }
  }, [settings.data]);
  const save = useMutation({
    mutationFn: () => api.putSettings(slug, { required_approvals: approvals, merge_methods: methods }),
    onSuccess: (s) => qc.setQueryData(['settings', slug], s),
  });
  if (settings.error) return <p className="on-stone" role="alert">This project does not exist or you are not a member.</p>;
  const editable = !!project.data && canManage(project.data.role);
  return (
    <Frame seedKey={`board:settings:${slug}`} className="board narrow">
      <Textured kind="wood" seedKey={`board:settings:${slug}:back`} opts={{ dir: 'v', plank: 15, dark: true }} className="backboard">
        <Ribbon banner seedKey={`banner:settings:${slug}`} className="board-banner">
          Review rules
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
      </Textured>
    </Frame>
  );
}
