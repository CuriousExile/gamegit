import { useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { useParams } from 'react-router';
import { api } from '../api';
import { copyText, selectContents } from '../clipboard';
import { Button } from '../ui/Button';
import { Frame } from '../ui/Frame';
import { Tooltip } from '../ui/Tooltip';
import { RepoHeader, useRevSwitch } from './RepoHeader';
import { TreeListing } from './RepoCode';

export function RepoPage() {
  const { slug = '', name = '' } = useParams();
  const q = useQuery({ queryKey: ['repo', slug, name], queryFn: () => api.repo(slug, name) });
  const [copyState, setCopyState] = useState<'idle' | 'copied' | 'manual'>('idle');
  const cloneRef = useRef<HTMLPreElement>(null);
  const switchRev = useRevSwitch(slug, name, 'tree', {});
  if (q.error) return <p className="on-stone" role="alert">Repository not found.</p>;
  const r = q.data;
  const copy = async () => {
    if (!r) return;
    if (await copyText(`git clone ${r.clone_url}`)) {
      setCopyState('copied');
      setTimeout(() => setCopyState('idle'), 1500);
    } else {
      selectContents(cloneRef.current);
      setCopyState('manual');
    }
  };
  return (
    <div className="repo-page">
      <RepoHeader slug={slug} name={name} tab="code" onRev={switchRev} />
      <Frame kind="iron" seedKey={`code:${slug}/${name}`} className="code-frame">
        <div className="code-head">
          <span>Clone</span>
          <Tooltip text={copyState === 'manual' ? 'No clipboard access here: the command is selected, press Ctrl/Cmd+C' : copyState === 'copied' ? 'Copied!' : 'Copy clone command'}>
            <Button variant="wood" onClick={copy} seedKey="copy-clone">
              {copyState === 'copied' ? 'Copied' : copyState === 'manual' ? 'Selected, press Ctrl+C' : 'Copy'}
            </Button>
          </Tooltip>
        </div>
        <pre className="code" ref={cloneRef}>git clone {r?.clone_url ?? '…'}</pre>
      </Frame>
      {r && r.refs.length === 0 && (
        <Frame kind="iron" seedKey={`refs:${slug}/${name}`} className="code-frame">
          <div className="code refs">
            <div className="muted">
              Empty repository. Push your first commit:
              <br />
              git remote add origin {r.clone_url}
              <br />
              git push -u origin {r.default_branch}
            </div>
          </div>
        </Frame>
      )}
      {r && r.refs.length > 0 && <TreeListing slug={slug} name={name} path="" />}
    </div>
  );
}
