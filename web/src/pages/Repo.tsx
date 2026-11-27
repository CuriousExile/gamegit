import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { Link, useParams } from 'react-router';
import { api } from '../api';
import { Button } from '../ui/Button';
import { Frame } from '../ui/Frame';
import { Ribbon } from '../ui/Ribbon';
import { Tooltip } from '../ui/Tooltip';

export function RepoPage() {
  const { slug = '', name = '' } = useParams();
  const q = useQuery({ queryKey: ['repo', slug, name], queryFn: () => api.repo(slug, name) });
  const [copied, setCopied] = useState(false);
  if (q.error) return <p className="on-stone" role="alert">Repository not found.</p>;
  const r = q.data;
  const copy = async () => {
    if (!r) return;
    await navigator.clipboard?.writeText(r.clone_url);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };
  return (
    <div className="repo-page">
      <div className="crumbs on-stone">
        <Link to={`/p/${slug}`}>{slug}</Link> / <strong>{name}</strong>
      </div>
      <Ribbon seedKey={`repo-ribbon:${slug}/${name}`} color="blue" className="repo-ribbon">{name}</Ribbon>
      <Frame kind="iron" seedKey={`code:${slug}/${name}`} className="code-frame">
        <div className="code-head">
          <span>Clone</span>
          <Tooltip text={copied ? 'Copied!' : 'Copy clone URL'}>
            <Button variant="wood" onClick={copy} seedKey="copy-clone">
              {copied ? 'Copied' : 'Copy'}
            </Button>
          </Tooltip>
        </div>
        <pre className="code">git clone {r?.clone_url ?? '…'}</pre>
      </Frame>
      <Frame kind="iron" seedKey={`refs:${slug}/${name}`} className="code-frame">
        <div className="code-head">
          <span>Branches &amp; tags</span>
        </div>
        <div className="code refs">
          {r?.refs.length === 0 && (
            <div className="muted">
              Empty repository. Push your first commit:
              <br />
              git remote add origin {r.clone_url}
              <br />
              git push -u origin {r.default_branch}
            </div>
          )}
          {r?.refs.map((ref) => (
            <div key={ref.name} className="ref-row">
              <span className="ref-name">{ref.name.replace(/^refs\/(heads|tags)\//, '')}</span>
              <span className="ref-kind">{ref.name.startsWith('refs/tags/') ? 'tag' : 'branch'}</span>
              <span className="ref-oid">{ref.oid.slice(0, 12)}</span>
            </div>
          ))}
        </div>
      </Frame>
    </div>
  );
}
