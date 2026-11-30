import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect, useState, type FormEvent } from 'react';
import { useParams } from 'react-router';
import { api, ApiError, type Visibility } from '../api';
import { RepoHeader } from './RepoHeader';

/** Description and visibility of one repository (maintainers). */
export function RepoSettingsPage() {
  const { slug = '', name = '' } = useParams();
  const repo = useQuery({ queryKey: ['repo', slug, name], queryFn: () => api.repo(slug, name) });
  const [description, setDescription] = useState('');
  const [visibility, setVisibility] = useState<Visibility>('private');
  useEffect(() => {
    if (repo.data) {
      setDescription(repo.data.description);
      setVisibility(repo.data.visibility);
    }
  }, [repo.data]);
  const qc = useQueryClient();
  const save = useMutation({
    mutationFn: () => api.updateRepo(slug, name, { description, visibility }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['repo', slug, name] });
      qc.invalidateQueries({ queryKey: ['repos'] });
      qc.invalidateQueries({ queryKey: ['owner', slug] });
    },
  });
  return (
    <div className="repo-page">
      <RepoHeader slug={slug} name={name} tab="settings" />
      <form
        className="panel stack narrow-panel"
        onSubmit={(e: FormEvent) => {
          e.preventDefault();
          save.mutate();
        }}
      >
        <h3>Repository settings</h3>
        <label className="field-block">
          Description
          <input value={description} onChange={(e) => setDescription(e.target.value)} maxLength={300} />
        </label>
        <fieldset className="vis-choice">
          <legend>Visibility</legend>
          <label>
            <input type="radio" name="vis" checked={visibility === 'public'} onChange={() => setVisibility('public')} /> Public
          </label>
          <label>
            <input type="radio" name="vis" checked={visibility === 'private'} onChange={() => setVisibility('private')} /> Private
          </label>
        </fieldset>
        {save.error && <p className="form-error" role="alert">{(save.error as ApiError).message}</p>}
        {save.isSuccess && <p role="status">Saved.</p>}
        <div>
          <button type="submit" className="text-btn primary" disabled={save.isPending}>
            Save
          </button>
        </div>
      </form>
    </div>
  );
}
