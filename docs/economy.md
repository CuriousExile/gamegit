# Running the economy (admins and operators)

## The org chart

A **manager** is anyone with at least one direct report. Admins set managers on **Users**
(`/admin/users`): pick a manager for each person. Cycles (someone managing their own manager)
are refused. These choices are marked as manual, so a later directory sync keeps them.

The **Guilds** page shows the result: every manager leads a guild of their direct reports.

## Allowances

Every UTC calendar month each manager receives

```
income = allowance_per_report × direct reports
```

but their budget is only topped up to `rollover_months × income`. Direct reports are counted
when the allowance is granted. The server grants it once per manager and month, at startup and
then hourly; a month the server was down for is not paid later.

Worked example with the defaults (1000 gold per report, 3 months): a manager with 2 reports
has an income of 2000 and a cap of 6000. With 5500 left in the budget, the next allowance is
500; at 6000 it is 0.

## Configuration

```toml
[economy]
allowance_per_report = 1000           # gold per direct report and month
rollover_months = 3                   # budgets are topped up to at most this many months
default_reviewer_share_permille = 100 # reviewers' share of bounties for new projects
unlimited_gold = false                # fund bounties from the mint instead of budgets
```

Maintainers change a project's reviewer share in its settings; each quest keeps the share it
had when it was created.

With `unlimited_gold = true`, bounties don't use the managers' budgets; refunds of such
bounties go back to the mint.

## The shop

Admins stock the shop on **Shop admin** (`/admin/shop`): name, description, a 12 × 12 pixel
icon, price, optional stock and an optional limit per person. Changing a price doesn't change
what earlier buyers paid.

Purchases wait under **Pending purchases**. **Mark handed over** completes one; **Refund**
gives the gold back and restocks the item.

## The ledger is the audit trail

Every movement of gold is an immutable, balanced ledger transaction: allowance, bounty,
refund, payout, reversal, purchase, fulfilment and shop refund. The database refuses edits to
the ledger, unbalanced transactions and overdrawn budgets. Only wallets may go negative, and
only when a revert takes back gold that was already spent.

There is no way to grant gold or XP by hand, and no way to change a score.

Org chart changes, shop item changes, fulfilments, refunds, cancelled quests and unassigned
claims are also written to the `audit_events` table (an audit view comes with the enterprise
milestone).
