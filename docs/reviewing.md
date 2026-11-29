# Reviewing and merging

Every change that should earn XP goes through a **merge request** (MR): a request to merge a
source branch into a target branch of the same repository. Someone other than the author
reviews it, approves it, and merges it in Gamegit.

## Opening a merge request

Push your branch, open the repository's **Merge requests** tab and choose **New merge
request**. Pick the source and target branches. The page shows the commits and the diff that
would be merged, so you can check them before you open it. Developers, maintainers and owners
can open merge requests.

An MR can't be opened if the branches share no history, or if the target already contains
everything in the source. Only one open MR can exist for the same pair of branches.

Pushing to the source branch updates the MR. Pushing to the target branch updates what the MR
is compared against.

## Discussing

- **Comments** on the overview start a thread; anyone in the project can reply.
- **Inline comments** sit on a line of the diff: click the line number. Shift-click a second
  line number on the same side to comment on a range.
- **Suggestions:** in an inline comment on a new line, **Suggest change** fills in a
  `suggestion` block with the current text. Edit it to what the code should say. A developer
  can then **Apply suggestion**, and Gamegit commits the change to the source branch in their
  name.
- A comment becomes **outdated** when its file changes on that side of the diff. Outdated
  suggestions can't be applied.
- The thread starter, the MR author or a maintainer can **resolve** a thread.

## Approving

Developers, maintainers and owners can approve; authors can't approve their own MR. Each
project sets how many approvals a merge needs (by default 1) on its **Review rules** page.

An approval counts only for the exact version it approved. When new commits arrive, earlier
approvals are shown as "approved an older version" and stop counting. Otherwise someone could
get an approval and push something else afterwards.

## Merging

Once nothing blocks it, a developer can merge. The merge panel lists what is missing in plain
words: approvals, conflicting files, a deleted source branch, or a merge method this project
doesn't allow. Three methods exist, and each project chooses which ones it allows:

| Method | Result on the target branch |
|---|---|
| Merge commit | A commit with two parents, so the branch history stays as it was. |
| Squash | One new commit containing all the changes, authored by the MR author. |
| Fast-forward | The target simply moves to the source's last commit. This only works when the target hasn't moved on since the branch started; rebase otherwise. |

If someone pushes to the target while you merge, the merge stops with "the target branch
changed". Reload and merge again. A merge never overwrites commits it didn't see.

## The score

The **Score** tab shows what the MR is worth and why, line by line (see
[how merge requests earn points](scoring.md)). The score you see while the MR is open is a
**preview**. It is recomputed whenever the branches change.

The **final** score is computed at the moment of merging, against your history at that point.
Merging several small MRs over the same code in a short time earns no more than one MR would,
so a later MR can be worth a little less than its preview. Final scores are stored and can
never be changed by anyone.

Changes too large to score (more than 2000 files or 64 MiB) can still be merged, but earn
nothing.

## Pushing directly to the target branch

If an MR's commits reach the target branch by a direct push, for example a local
`git merge` followed by `git push`, Gamegit marks the MR as merged outside Gamegit. It earns
**no XP**, because nobody reviewed what was merged.
