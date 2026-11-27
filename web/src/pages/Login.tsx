import { useState, type FormEvent } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from 'react-router';
import { api, ApiError } from '../api';
import { Button } from '../ui/Button';
import { TextInput } from '../ui/Input';
import { Notice } from '../ui/Notice';
import { Sprite } from '../ui/Sprite';

export function LoginPage() {
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const qc = useQueryClient();
  const nav = useNavigate();

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const me = await api.login(username, password);
      qc.setQueryData(['me'], me);
      nav('/');
    } catch (err) {
      setError(err instanceof ApiError && err.status === 401 ? 'The gatekeeper does not recognise you. Check name and password.' : 'Something went wrong. Try again.');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="login-wrap">
      <Notice seedKey="login" className="login-card">
        <h1 className="login-title">
          <Sprite name="sword" scale={3} /> Gamegit
        </h1>
        <p className="ink-muted">Sign the guild ledger to enter.</p>
        <form onSubmit={submit} className="stack">
          <TextInput label="Username" autoComplete="username" value={username} onChange={(e) => setUsername(e.target.value)} required />
          <TextInput label="Password" type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required />
          {error && (
            <p className="form-error" role="alert">
              {error}
            </p>
          )}
          <Button variant="brass" type="submit" disabled={busy} seedKey="login:submit">
            Enter the Hall
          </Button>
        </form>
      </Notice>
    </div>
  );
}
