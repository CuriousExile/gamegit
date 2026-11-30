import { useQuery } from '@tanstack/react-query';
import { Link } from 'react-router';
import { api, type PurseEntry, type TxnKind } from '../api';
import { fmtGold, fmtNum, Gold } from '../ui/Gold';
import { when } from './Commits';

const KINDS: Record<TxnKind, string> = {
  allowance: 'Monthly allowance',
  bounty: 'Bounty posted',
  refund: 'Bounty refunded',
  payout: 'Bounty earned',
  reversal: 'Taken back (revert)',
  purchase: 'Shop purchase',
  fulfil: 'Purchase fulfilled',
  shop_refund: 'Shop refund',
};

function Links({ e }: { e: PurseEntry }) {
  return (
    <>
      {e.project && e.issue_number != null && (
        <Link to={`/p/${encodeURIComponent(e.project)}/quests/${e.issue_number}`}>quest #{e.issue_number}</Link>
      )}
      {e.project && e.repo && e.mr_number != null && (
        <>
          {' '}
          <Link to={`/p/${encodeURIComponent(e.project)}/r/${encodeURIComponent(e.repo)}/mrs/${e.mr_number}`}>
            {e.repo}!{e.mr_number}
          </Link>
        </>
      )}
    </>
  );
}

export function PursePage() {
  const purse = useQuery({ queryKey: ['purse'], queryFn: () => api.purse() });
  if (purse.error) return <p className="on-stone" role="alert">{(purse.error as Error).message}</p>;
  const p = purse.data;
  if (!p) return null;
  return (
    <div className="repo-page game-page">
      <h1 className="mr-title">Purse</h1>
      <div className="purse-cards">
        <section className="panel" aria-label="Wallet">
          <h3>Wallet</h3>
          <p className="bounty-amount">
            <Gold amount={p.wallet} />
          </p>
          <p className="commit-meta">Gold you earned from quests. Spend it in the <Link to="/shop">shop</Link>.</p>
          {p.wallet < 0 && <p className="reverted-note">Your wallet is negative after a revert. You can buy again once it is above zero.</p>}
        </section>
        {p.budget != null && (
          <section className="panel" aria-label="Budget">
            <h3>Budget</h3>
            <p className="bounty-amount">
              <Gold amount={p.budget} />
            </p>
            <p className="commit-meta">{`${p.direct_reports} direct reports · ${fmtGold(p.monthly_income)} a month · capped at ${fmtGold(p.cap)}`}</p>
            {p.last_grant && <p className="commit-meta">{`Last allowance (${p.last_grant.period}): ${fmtGold(p.last_grant.amount)}`}</p>}
            <p className="commit-meta">Put it on quests to set their priority.</p>
          </section>
        )}
      </div>
      <section className="panel">
        <table className="ledger-table" aria-label="Ledger">
          <thead>
            <tr>
              <th>When</th>
              <th>Account</th>
              <th>What</th>
              <th>For</th>
              <th className="num">Amount</th>
              <th className="num">Balance</th>
            </tr>
          </thead>
          <tbody>
            {p.entries.map((e) => (
              <tr key={`${e.account}:${e.txn_id}`}>
                <td>{when(e.created_at)}</td>
                <td>{e.account === 'wallet' ? 'Wallet' : 'Budget'}</td>
                <td>{KINDS[e.kind]}</td>
                <td>
                  <Links e={e} /> <span className="commit-meta">{e.memo}</span>
                </td>
                <td className={`num ${e.amount < 0 ? 'stat-del' : 'stat-add'}`}>{e.amount > 0 ? `+${fmtNum(e.amount)}` : fmtNum(e.amount)}</td>
                <td className="num">{fmtNum(e.balance_after)}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {p.entries.length === 0 && <div className="diff-placeholder">No gold has moved yet.</div>}
      </section>
    </div>
  );
}
