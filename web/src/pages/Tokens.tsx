import { useState, type FormEvent } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../api';
import { Button } from '../ui/Button';
import { Frame } from '../ui/Frame';
import { TextInput } from '../ui/Input';
import { Notice } from '../ui/Notice';
import { Sprite } from '../ui/Sprite';
import { Textured } from '../ui/Textured';

export function TokensPage() {
  const q = useQuery({ queryKey: ['tokens'], queryFn: api.tokens });
  const qc = useQueryClient();
  const [name, setName] = useState('');
  const [fresh, setFresh] = useState<string | null>(null);
  const create = useMutation({
    mutationFn: () => api.createToken(name),
    onSuccess: (t) => {
      setFresh(t.token);
      setName('');
      qc.invalidateQueries({ queryKey: ['tokens'] });
    },
  });
  const del = useMutation({ mutationFn: api.deleteToken, onSuccess: () => qc.invalidateQueries({ queryKey: ['tokens'] }) });
  return (
    <Frame seedKey="board:tokens" className="board narrow">
      <Textured kind="leather" seedKey="tokens:leather" className="leather-panel">
        <h2 className="on-wood section-title">
          <Sprite name="scroll" scale={2} /> Access tokens
        </h2>
        <p className="on-wood">Use a token as your password for git over HTTP, or as a Bearer token for the API.</p>
        <form
          className="row grow"
          onSubmit={(e: FormEvent) => {
            e.preventDefault();
            create.mutate();
          }}
        >
          <TextInput label="Token name" value={name} onChange={(e) => setName(e.target.value)} required className="grow on-wood-label" />
          <Button variant="brass" type="submit" disabled={create.isPending}>
            Forge token
          </Button>
        </form>
        {fresh && (
          <Notice seedKey="fresh-token" pinned={false}>
            <strong>Copy it now. It will not be shown again:</strong>
            <pre className="code inline-code">{fresh}</pre>
          </Notice>
        )}
        <ul className="token-list">
          {q.data?.map((t) => (
            <li key={t.id}>
              <span className="token-name">{t.name}</span>
              <span className="muted">{t.last_used_at ? `last used ${new Date(t.last_used_at).toLocaleString()}` : 'never used'}</span>
              <Button variant="wax" aria-label={`Revoke ${t.name}`} title="Revoke" onClick={() => del.mutate(t.id)} seedKey={`revoke:${t.id}`}>
                <Sprite name="skull" scale={2} />
              </Button>
            </li>
          ))}
        </ul>
      </Textured>
    </Frame>
  );
}
