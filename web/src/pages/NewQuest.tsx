import { useState, type FormEvent } from 'react';
import { useMutation } from '@tanstack/react-query';
import { useNavigate, useParams } from 'react-router';
import { api, type ApiError } from '../api';
import { questHref } from './Quests';

export function NewQuestPage() {
  const { slug = '' } = useParams();
  const nav = useNavigate();
  const [title, setTitle] = useState('');
  const [description, setDescription] = useState('');
  const create = useMutation({
    mutationFn: () => api.createIssue(slug, { title, description }),
    onSuccess: (i) => nav(questHref(slug, i.number)),
  });
  return (
    <div className="repo-page">
      <h1 className="mr-title">New quest</h1>
      <form
        className="panel stack"
        onSubmit={(e: FormEvent) => {
          e.preventDefault();
          create.mutate();
        }}
      >
        <label className="field-block">
          Title
          <input value={title} onChange={(e) => setTitle(e.target.value)} required maxLength={200} />
        </label>
        <label className="field-block">
          Description
          <textarea rows={10} value={description} onChange={(e) => setDescription(e.target.value)} />
        </label>
        <div>
          <button className="text-btn primary" type="submit" disabled={create.isPending || !title.trim()}>
            Post quest
          </button>
        </div>
        {create.error && (
          <p className="form-error" role="alert">
            {(create.error as ApiError).message}
          </p>
        )}
      </form>
    </div>
  );
}
