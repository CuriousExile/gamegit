import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { ApiError, api, type ShopItem } from '../api';
import { fmtGold, fmtNum, Gold } from '../ui/Gold';
import { PixelIcon } from '../ui/PixelIcon';
import { when } from './Commits';

function buyError(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.code === 'insufficient_gold') return "You don't have enough gold for that.";
    if (e.code === 'sold_out') return 'Sold out, sorry.';
    if (e.code === 'limit') return 'You already have as many of these as allowed.';
    return e.message;
  }
  return String(e);
}

/** A small modal that keeps focus inside until it closes. */
function Confirm({ item, wallet, onBuy, onClose }: { item: ShopItem; wallet: number; onBuy: () => void; onClose: () => void }) {
  const buy = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => buy.current?.focus(), []);
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') onClose();
    if (e.key === 'Tab') {
      e.preventDefault();
      (document.activeElement === buy.current ? cancel : buy).current?.focus();
    }
  };
  return (
    <div className="modal-backdrop">
      <div className="panel modal" role="dialog" aria-modal="true" aria-labelledby="buy-title" onKeyDown={onKey}>
        <h3 id="buy-title">Buy {item.name}?</h3>
        <p>{`${item.name} costs ${fmtGold(item.price)}. You have ${fmtGold(wallet)}.`}</p>
        <p className="commit-meta">An admin hands it over and marks it fulfilled. Until then it can be refunded.</p>
        <div className="composer-tools">
          <button ref={buy} className="text-btn primary" onClick={onBuy}>
            Buy
          </button>
          <button ref={cancel} className="text-btn" onClick={onClose}>
            Cancel
          </button>
        </div>
      </div>
    </div>
  );
}

export function ShopPage() {
  const qc = useQueryClient();
  const items = useQuery({ queryKey: ['shop'], queryFn: api.shopItems });
  const purse = useQuery({ queryKey: ['purse'], queryFn: () => api.purse() });
  const mine = useQuery({ queryKey: ['purchases'], queryFn: () => api.purchases() });
  const [asking, setAsking] = useState<ShopItem | null>(null);
  const buy = useMutation({
    mutationFn: (id: number) => api.buy(id),
    onSettled: () => {
      setAsking(null);
      for (const k of ['shop', 'purse', 'purchases']) qc.invalidateQueries({ queryKey: [k] });
    },
  });
  const wallet = purse.data?.wallet ?? 0;
  return (
    <div className="repo-page game-page">
      <div className="mr-head">
        <h1 className="mr-title">Shop</h1>
        {purse.data && (
          <span className="panel">
            Your gold: <Gold amount={wallet} />
          </span>
        )}
      </div>
      {buy.error && (
        <p className="form-error" role="alert">
          {buyError(buy.error)}
        </p>
      )}
      {buy.isSuccess && <p className="panel" role="status">Bought! An admin will hand it over.</p>}
      <div className="shop-grid">
        {items.data
          ?.filter((i) => i.active)
          .map((i) => {
            const soldOut = i.stock === 0;
            const short = Math.max(0, i.price - Math.max(wallet, 0)) + (wallet < 0 ? -wallet : 0);
            const why = soldOut ? 'Sold out.' : wallet < 0 ? 'Your wallet is negative after a revert.' : short > 0 ? `You need ${fmtNum(short)} more gold.` : null;
            return (
              <article key={i.id} className="panel shop-item" aria-labelledby={`item-${i.id}`}>
                <PixelIcon rows={i.icon} scale={5} />
                <h3 id={`item-${i.id}`}>{i.name}</h3>
                <p>{i.description}</p>
                <Gold amount={i.price} />
                <p className="commit-meta">
                  {i.stock === null ? 'Plenty in stock' : `${i.stock} left`}
                  {i.per_user_limit !== null && ` · at most ${i.per_user_limit} each`}
                </p>
                <button className="text-btn primary" disabled={!!why || buy.isPending} aria-label={`Buy ${i.name}`} onClick={() => setAsking(i)}>
                  Buy
                </button>
                {why && <p className="commit-meta">{why}</p>}
              </article>
            );
          })}
      </div>
      {items.data?.length === 0 && <p className="panel">The shop is empty for now.</p>}
      <section className="panel">
        <h3>My purchases</h3>
        <ul className="plain-list">
          {mine.data?.map((p) => (
            <li key={p.id}>
              {p.item?.name ?? 'item'} · {fmtGold(p.price)} · {p.state} <span className="commit-meta">{when(p.created_at)}</span>
            </li>
          ))}
        </ul>
        {mine.data?.length === 0 && <p className="commit-meta">Nothing yet.</p>}
      </section>
      {asking && <Confirm item={asking} wallet={wallet} onBuy={() => buy.mutate(asking.id)} onClose={() => setAsking(null)} />}
    </div>
  );
}
