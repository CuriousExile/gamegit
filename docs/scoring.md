# How merge requests earn points

Scores appear on each merge request's **Score** tab: a preview while it is open, and the final
score once it merges. See [reviewing and merging](reviewing.md) for the review flow.

Every merged merge request gets a **score**. It becomes XP for the author, and 10 % of it goes
to the approving reviewer. The score measures **how much functionality the change adds**, not
how many lines it has or how complicated the code looks. It is computed by a fixed, versioned
rule set: the same change always gets the same score, and nobody can edit a score by hand.
Every point comes with a line-by-line reason you can read on the merge request.

## What never earns anything

| Change | Points |
|---|---|
| Reformatting (rustfmt, gofmt, Prettier, re-indenting, line breaks, quote style, trailing commas) | 0 |
| Comments and doc comments | 0 |
| Markdown, text and other documentation files | 0 |
| Renaming variables, parameters or functions (call sites included) | 0 |
| Moving code to another place or file without changing it (also `.js` → `.ts`/`.tsx` renames) | 0 |
| Lockfiles (`*.lock`, `*.sum`, `package-lock.json`, …), generated files (`Code generated … DO NOT EDIT`, `*.min.js`, minified or very-long-line files, test snapshots), build output (`dist/`, `build/`, `out/`, `target/`, `vendor/`, `node_modules/`), binary files | 0 |
| Data and configuration files (JSON, YAML, TOML, XML, INI, …) | 0 |
| Empty functions, empty branches, and branches that do the same thing either way | 0 |
| Line-ending or byte-order-mark changes | 0 |

## What earns points

Points come from what your change makes the program **able to do**:

| Feature | Points | Example |
|---|---|---|
| A new outcome | 3 | an `if`/`else` branch, a `match`/`switch` arm, a ternary branch, an early `return`, an error path (`?`, `Err`, `throw`, `panic`) |
| New public surface | 2 | an exported function, type, field, enum variant or CSS selector |
| A new integration | 2 | calling a function or API that this file did not call before |
| New data | 1 | a new parameter or struct field |
| Statements | 0.25 each, at most 5 per unit | plain computation |

Loops on their own are not outcomes, because they repeat work rather than lead to a different
result; `break` and `continue` inside them are. Rows of a lookup table (`1 => 7` in a `match`)
count as statements, not outcomes. Calling the same API again in the same file is not a new
integration, and ubiquitous conversions and accessors (`clone`, `to_string`, `len`, `unwrap`,
`int64(…)`, `toString`, …) are never integration.

Logic inside macro arguments (`vec![…]`, `select!`, `view!`) is seen only as tokens: changes are
detected, but branches and calls inside a macro are not credited as such.

## What earns less

| Kind of change | Weight |
|---|---|
| Refactoring (same behaviour, different code) | 0.1 per changed statement, at most 2 per unit |
| Tests | 0.15 × |
| HTML and CSS | 0.5 × |
| Copy-paste of code that already exists or was removed recently, including near copies (70 % of the code already present) | 0.1 × |
| Deleting code | 1 point per removed unit that contained logic, at most 5 per merge request; nothing for removed tests or for code added in the last 14 days |
| Other file types (shell, …), files with syntax errors and files nested too deeply to analyse | a capped line count: 0.05 per new line, at most 10 per file |

If you extract a helper function or swap one call for another, the logic that "appears" in the
new place is matched against the logic that disappeared from the same file. That counts as a
refactor, not a feature, and the breakdown says how many features were "moved from elsewhere in
this file". Deleting unrelated code in other files never reduces a feature's score.

## Why bigger is not proportionally better

Points per file follow a curve with diminishing returns: full value up to 15 points, then 60 %,
35 %, and finally 20 %, with a ceiling of 100 points per file. Your recent work on the same file (last 14 days) counts toward the curve,
so splitting one feature into many small merge requests earns nothing extra. A clean
implementation and a convoluted one of the same feature land within about 30 % of each other.

A change with new behaviour in several modules gets a **reach** bonus of +10 % per extra module,
capped at +50 %. Only production code counts (not tests, HTML or CSS), and a module needs at
least 3 points of it.

## Reverts

When a merged change is reverted, either with `git revert` or by a change that restores the
previous code, the original XP and gold are reversed exactly. Nothing is re-scored. See
[quests.md](quests.md) for how XP, gold and reverts work for players.

## Languages

Full analysis: Rust, Go, JavaScript, TypeScript (including TSX), HTML and CSS. Other text
files use the capped line count.

## Versions

All constants belong to a versioned scoring profile (currently version 1). A future version
never changes the score of a merge request that has already been merged.
