import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Link } from 'react-router';
import { api, ApiError } from '../api';
import { userHref } from '../paths';
import { Avatar } from '../ui/Avatar';

/** My profile: display name, bio and picture. */
export function SettingsPage() {
  const me = useQuery({ queryKey: ['me'], queryFn: api.me });
  const [name, setName] = useState('');
  const [bio, setBio] = useState('');
  useEffect(() => {
    if (me.data) {
      setName(me.data.display_name);
      setBio(me.data.bio ?? '');
    }
  }, [me.data]);
  const qc = useQueryClient();
  const refresh = () => {
    qc.invalidateQueries({ queryKey: ['me'] });
    qc.invalidateQueries({ queryKey: ['avatars'] });
    qc.invalidateQueries({ queryKey: ['profile'] });
  };
  const save = useMutation({ mutationFn: () => api.updateMe({ display_name: name, bio }), onSuccess: refresh });
  const file = useRef<HTMLInputElement>(null);
  const upload = useMutation({ mutationFn: (f: File) => api.putAvatar(f), onSuccess: refresh });
  const remove = useMutation({ mutationFn: api.deleteAvatar, onSuccess: refresh });
  if (!me.data) return null;
  return (
    <div className="page narrow">
      <h1 className="page-title">Settings</h1>
      <div className="settings-grid">
        <form
          className="panel stack"
          aria-label="Profile"
          onSubmit={(e: FormEvent) => {
            e.preventDefault();
            save.mutate();
          }}
        >
          <h3>Profile</h3>
          <label className="field-block">
            Display name
            <input value={name} onChange={(e) => setName(e.target.value)} required maxLength={100} />
          </label>
          <label className="field-block">
            Bio
            <textarea value={bio} onChange={(e) => setBio(e.target.value)} maxLength={500} rows={4} />
            <span className="muted">{500 - bio.length} characters left</span>
          </label>
          {save.error && <p className="form-error" role="alert">{(save.error as ApiError).message}</p>}
          {save.isSuccess && <p role="status">Saved.</p>}
          <div className="row">
            <button type="submit" className="text-btn primary" disabled={save.isPending}>
              Save profile
            </button>
            <Link to={userHref(me.data.username)}>View your profile</Link>
          </div>
        </form>
        <section className="panel stack" aria-label="Profile picture">
          <h3>Profile picture</h3>
          <Avatar username={me.data.username} size={128} />
          <input
            ref={file}
            type="file"
            accept="image/png,image/jpeg,image/gif,image/webp"
            className="sr-only"
            id="avatar-file"
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) upload.mutate(f);
              e.target.value = '';
            }}
          />
          <div className="row">
            <button type="button" className="text-btn primary" onClick={() => file.current?.click()} disabled={upload.isPending}>
              Upload a picture
            </button>
            <button type="button" className="text-btn" onClick={() => remove.mutate()} disabled={remove.isPending}>
              Use the pixel pattern
            </button>
          </div>
          <p className="muted">PNG, JPEG, GIF or WebP, at most 512 KiB. Square pictures look best.</p>
          {(upload.error || remove.error) && (
            <p className="form-error" role="alert">
              {((upload.error || remove.error) as ApiError).message}
            </p>
          )}
        </section>
        <section className="panel" aria-label="Access">
          <h3>Git access</h3>
          <p>
            Use an <Link to="/tokens">access token</Link> as your password for git over HTTP.
          </p>
        </section>
      </div>
    </div>
  );
}
