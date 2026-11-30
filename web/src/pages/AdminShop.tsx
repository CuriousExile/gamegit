import { AdminTabs } from '../ui/MainNav';
import { useState, type FormEvent } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api, ApiError, type ShopItem, type ShopItemInput } from '../api';
import { fmtGold } from '../ui/Gold';
import { IconEditor } from '../ui/IconEditor';
import { PixelIcon } from '../ui/PixelIcon';
import { when } from './Commits';
import { UserLink } from '../ui/Avatar';

const POTION = ['............', '....0000....', '.....11.....', '.....11.....', '....0110....', '...055550...', '..05555550..', '..05555550..', '..05555150..', '...055550...', '....0000....', '............'];

const empty = (): ShopItemInput => ({ name: '', description: '', icon: POTION, price: 100, stock: null, per_user_limit: null, active: true });

function ItemForm({ initial, onDone }: { initial: ShopItem | null; onDone: () => void }) {
  const [it, setIt] = useState<ShopItemInput>(initial ?? empty());
  const save = useMutation({
    mutationFn: () => (initial ? api.updateItem(initial.id, it) : api.createItem(it)),
    onSuccess: onDone,
  });
  const num = (v: string) => (v.trim() === '' ? null : Number(v));
  return (
    <form
      className="panel stack"
      aria-label={initial ? `Edit ${initial.name}` : 'New item'}
      onSubmit={(e: FormEvent) => {
        e.preventDefault();
        save.mutate();
      }}
    >
      <h3>{initial ? `Edit ${initial.name}` : 'New item'}</h3>
      <div className="item-form">
        <div className="stack">
          <label className="field-block">
            Name
            <input value={it.name} onChange={(e) => setIt({ ...it, name: e.target.value })} required maxLength={100} />
          </label>
          <label className="field-block">
            Description
            <textarea rows={3} value={it.description} onChange={(e) => setIt({ ...it, description: e.target.value })} />
          </label>
          <label className="field-block">
            Price (gold)
            <input type="number" min={1} value={it.price} onChange={(e) => setIt({ ...it, price: Number(e.target.value) })} />
          </label>
          <label className="field-block">
            Stock (empty = unlimited)
            <input type="number" min={0} value={it.stock ?? ''} onChange={(e) => setIt({ ...it, stock: num(e.target.value) })} />
          </label>
          <label className="field-block">
            Per-person limit (empty = none)
            <input type="number" min={1} value={it.per_user_limit ?? ''} onChange={(e) => setIt({ ...it, per_user_limit: num(e.target.value) })} />
          </label>
          <label className="field-inline">
            <input type="checkbox" checked={it.active} onChange={(e) => setIt({ ...it, active: e.target.checked })} /> For sale
          </label>
        </div>
        <div className="stack">
          <span className="field-block">Icon</span>
          <PixelIcon rows={it.icon} scale={6} label="Icon preview" />
          <IconEditor value={it.icon} onChange={(icon) => setIt({ ...it, icon })} />
        </div>
      </div>
      <div className="composer-tools">
        <button className="text-btn primary" type="submit" disabled={save.isPending || !it.name.trim()}>
          Save item
        </button>
        <button className="text-btn" type="button" onClick={onDone}>
          Cancel
        </button>
      </div>
      {save.error && <p className="form-error" role="alert">{(save.error as ApiError).message}</p>}
    </form>
  );
}

export function AdminShopPage() {
  const qc = useQueryClient();
  const items = useQuery({ queryKey: ['shop'], queryFn: api.shopItems });
  const pending = useQuery({ queryKey: ['purchases', 'pending'], queryFn: () => api.purchases(true, 'pending') });
  const [editing, setEditing] = useState<ShopItem | 'new' | null>(null);
  const refresh = () => {
    setEditing(null);
    qc.invalidateQueries({ queryKey: ['shop'] });
    qc.invalidateQueries({ queryKey: ['purchases'] });
  };
  const decide = useMutation({
    mutationFn: ({ id, fulfil }: { id: number; fulfil: boolean }) => (fulfil ? api.fulfil(id) : api.refund(id)),
    onSuccess: refresh,
  });
  return (
    <div className="repo-page game-page">
      <div className="mr-head">
        <h1 className="mr-title">Shop admin</h1>
      <AdminTabs current="shop" />
        <button className="text-btn primary" onClick={() => setEditing('new')}>
          New item
        </button>
      </div>
      {editing && <ItemForm key={editing === 'new' ? 'new' : editing.id} initial={editing === 'new' ? null : editing} onDone={refresh} />}
      <section className="panel" aria-label="Pending purchases">
        <h3>Pending purchases</h3>
        <ul className="plain-list">
          {pending.data?.map((p) => (
            <li key={p.id} className="field-inline">
              <span className="grow">
                <UserLink user={p.user} size={16} /> bought {p.item?.name} for {fmtGold(p.price)} <span className="commit-meta">{when(p.created_at)}</span>
              </span>
              <button className="text-btn primary" onClick={() => decide.mutate({ id: p.id, fulfil: true })}>
                Mark handed over
              </button>
              <button className="text-btn" onClick={() => decide.mutate({ id: p.id, fulfil: false })}>
                Refund
              </button>
            </li>
          ))}
        </ul>
        {pending.data?.length === 0 && <p className="commit-meta">Nothing waiting.</p>}
        {decide.error && <p className="form-error" role="alert">{(decide.error as ApiError).message}</p>}
      </section>
      <section className="panel" aria-label="Items">
        <h3>Items</h3>
        <ul className="plain-list">
          {items.data?.map((i) => (
            <li key={i.id} className="field-inline">
              <PixelIcon rows={i.icon} scale={2} />
              <span className="grow">
                {i.name} · {fmtGold(i.price)} · {i.stock === null ? 'unlimited' : `${i.stock} left`} {!i.active && '· not for sale'}
              </span>
              <button className="text-btn" onClick={() => setEditing(i)}>
                Edit
              </button>
            </li>
          ))}
        </ul>
      </section>
    </div>
  );
}
