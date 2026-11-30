import { useState } from 'react';
import type { Comment, Mr, UserRef } from '../api';
import { renderText } from '../text';
import { when } from './Commits';
import { UserLink } from '../ui/Avatar';

/** Text box for a new comment or reply; optionally prefills a suggestion block. */
export function Composer({
  label,
  submitLabel = 'Add comment',
  suggestLines,
  busy,
  error,
  onSubmit,
  onCancel,
}: {
  label: string;
  submitLabel?: string;
  suggestLines?: string[];
  busy?: boolean;
  error?: string;
  onSubmit: (body: string) => void;
  onCancel?: () => void;
}) {
  const [body, setBody] = useState('');
  return (
    <form
      className="composer"
      onSubmit={(e) => {
        e.preventDefault();
        if (body.trim()) onSubmit(body);
      }}
    >
      <textarea aria-label={label} value={body} onChange={(e) => setBody(e.target.value)} rows={4} placeholder="Write a comment…" />
      <div className="composer-tools">
        {suggestLines && (
          <button type="button" className="text-btn" onClick={() => setBody('```suggestion\n' + suggestLines.join('\n') + '\n```\n')}>
            Suggest change
          </button>
        )}
        <span className="grow" />
        {onCancel && (
          <button type="button" className="text-btn" onClick={onCancel}>
            Cancel
          </button>
        )}
        <button type="submit" className="text-btn primary" disabled={busy || !body.trim()}>
          {submitLabel}
        </button>
      </div>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}

function Author({ u }: { u: UserRef | null }) {
  return (
    <strong className="comment-author">
      <UserLink user={u} size={18} />
    </strong>
  );
}

export interface ThreadActions {
  reply: (root: Comment, body: string) => void;
  resolve: (root: Comment, resolved: boolean) => void;
  apply: (root: Comment) => void;
  remove: (c: Comment) => void;
  busy: boolean;
}

/** A thread: its first comment, replies, and what the viewer may do with it. */
export function Thread({ root, replies, mr, me, actions, showAnchor }: { root: Comment; replies: Comment[]; mr: Mr; me?: UserRef; actions: ThreadActions; showAnchor?: React.ReactNode }) {
  const [replying, setReplying] = useState(false);
  const canResolve = mr.can.edit || root.author?.id === me?.id;
  const canApply = !!root.suggestion && !root.suggestion.applied_oid && !root.outdated && root.side === 'new' && mr.can.merge && mr.state === 'open';
  return (
    <article className={`thread ${root.resolved ? 'resolved' : ''}`} aria-label={`Thread by ${root.author?.display_name ?? 'unknown'}`}>
      {showAnchor}
      {[root, ...replies].map((c) => (
        <div key={c.id} className="comment">
          <div className="comment-head">
            <Author u={c.author} /> <span className="commit-meta">{when(c.created_at)}</span>
            {c.edited_at && <span className="commit-meta"> · edited</span>}
            {c === root && root.outdated && <span className="badge">outdated</span>}
            {c === root && root.resolved && <span className="badge">resolved</span>}
            {c === root && root.suggestion?.applied_oid && <span className="badge">applied</span>}
            {!c.deleted && c.author?.id === me?.id && (
              <button type="button" className="text-btn small" onClick={() => actions.remove(c)}>
                Delete
              </button>
            )}
          </div>
          <div className="comment-body">{c.deleted ? <p className="muted">Comment deleted.</p> : renderText(c.body)}</div>
        </div>
      ))}
      <div className="thread-tools">
        {mr.can.comment && !replying && (
          <button type="button" className="text-btn" onClick={() => setReplying(true)}>
            Reply
          </button>
        )}
        {canResolve && (
          <button type="button" className="text-btn" disabled={actions.busy} onClick={() => actions.resolve(root, !root.resolved)}>
            {root.resolved ? 'Unresolve thread' : 'Resolve thread'}
          </button>
        )}
        {canApply && (
          <button type="button" className="text-btn primary" disabled={actions.busy} onClick={() => actions.apply(root)}>
            Apply suggestion
          </button>
        )}
      </div>
      {replying && (
        <Composer
          label="Reply"
          submitLabel="Reply"
          busy={actions.busy}
          onSubmit={(b) => {
            actions.reply(root, b);
            setReplying(false);
          }}
          onCancel={() => setReplying(false)}
        />
      )}
    </article>
  );
}

/** Thread roots and their replies, in order. */
export function threads(comments: Comment[]): { root: Comment; replies: Comment[] }[] {
  const replies = new Map<number, Comment[]>();
  for (const c of comments) if (c.parent_id !== null) replies.set(c.parent_id, [...(replies.get(c.parent_id) ?? []), c]);
  return comments.filter((c) => c.parent_id === null).map((root) => ({ root, replies: replies.get(root.id) ?? [] }));
}
