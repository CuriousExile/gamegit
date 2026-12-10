# Gamegit — The Vision

> **Make every line of real engineering work visible, fairly valued and worth celebrating,
> on a git platform good enough that a 1,000-engineer company drops GitLab for it and never looks back.**

Gamegit bets on something most of the industry thinks is impossible: **the value of a code
change can be measured deterministically, explained line by line and protected against
gaming.** If that holds, quiet engineers who fix the hard bugs get seen, reviewers get credit,
gold sets the priorities instead of meetings, and work becomes something you *want* to pick up.
We build the whole forge from scratch to prove it: our own git, our own CI, our own pixel-art
world, all in one offline binary.

## North star

**An engineering organisation of 1,000 people runs entirely on Gamegit (code, review, quests,
CI and the economy) on an air-gapped network. Engineers rank it the best tool they use at
work, and they trust its score for a merge request more than any single senior engineer's
opinion.**

## The five pillars

### I. The Oracle: the fairest measure of engineering contribution ever built
- **Agrees with experts:** on a blind benchmark of 5,000 real merge requests, its pairwise
  ranking matches a panel of senior engineers ≥ 85 % of the time.
- **Unfarmable:** a standing public Exploit Bounty pays for any way to earn points without
  adding functionality, and every exploit found becomes a permanent golden test.
- **Explainable and polyglot:** every point traces back to one line and one plain reason, with
  full syntax-tree analysis for 20+ languages. Detection of copy-paste, splitting and reverts
  works across every repository on the instance.
- **The Gamegit Corpus:** an open, labelled set of 10,000+ scored diffs that becomes *the*
  benchmark for valuing code changes.

### II. The Forge: a git implementation that stands next to git itself
- **Zero divergence:** passes git's own transport tests and our conformance suite, with the
  native and binary backends behaving identically.
- **Full protocol surface:** smart HTTP v0/v2, SSH, shallow and partial clone, SHA-256,
  bitmaps, commit-graph.
- **Faster than the reference:** serves a cold clone of the Linux kernel faster than
  `git http-backend`, and one node sustains 10,000 pushes a minute.
- **Unbreakable:** kill -9 or pull the power cord in the middle of a push and the repository
  is never corrupt. This is proven by fault injection, not just promised.

### III. The Guild Hall: a complete platform, no second tool needed
- **Everything built in:** repositories, review, quests, CI/CD on our own runners, LDAP/AD,
  OIDC, audit log and search over everything.
- **GitLab-compatible CI:** ≥ 90 % of real-world `.gitlab-ci.yml` files run unchanged,
  without Docker and offline.
- **One binary, zero internet:** installs in under 5 minutes on an air-gapped box, with no
  CDN, no telemetry and no phone-home.
- **The Great Migration:** an importer from GitLab and GitHub that retro-scores the entire
  history, so on day one every profile already tells the story of years of work.

### IV. The Living World: a game people actually want to play
- **Gold is priority:** managers fund bounties from monthly budgets, so the quest board
  replaces the prioritisation meeting.
- **Healthy-team mechanics:**
  - *Lorekeeper* XP for spreading knowledge of modules only one person knows.
  - *Mentor* XP for reviewing newcomers.
  - Review XP that grows when reviewed code survives 90 days without a revert.
- **Guild raids and seasons:** cross-team epics are cooperative raids with shared rewards, and
  quarterly seasons give newcomers a fresh climb.
- **A real shop:** vacation days, conference tickets and hardware, bought with earned gold.

### V. The Craft: the most beautiful developer tool ever made
- **Every pixel procedural:** generated from seeds, nothing downloaded, and every native
  control re-forged in the theme.
- **Beauty never costs usability:** code and diffs dominate the screen with WCAG AA
  contrast, everything works from the keyboard, and *plain mode* is one click away.
- **Instant:** every interaction answers in under 100 ms, and texture generation never
  blocks the main thread.

## The scoreboard

| Metric | Target |
|---|---|
| Pairwise agreement with expert panel | ≥ 85 % |
| Reformatting / rename / move score | exactly 0, always |
| Open scoring exploits at release | 0 |
| Native vs. binary backend divergences | 0 |
| Corrupt repositories after fault injection | 0 |
| Languages with full syntax-tree scoring | 20+ |
| `.gitlab-ci.yml` files running unchanged | ≥ 90 % |
| Air-gapped install time | < 5 minutes |
| p95 page load / interaction | < 150 ms / < 100 ms |
| Engineers who call it the best tool they use at work | > 70 % |

## What we refuse to become

- **A surveillance tool:** XP is not a performance review, and nobody is ranked on hours,
  commit counts or lines.
- **A burnout machine:** no streaks that punish rest days, and cooperative mechanics outweigh
  competitive ones.
- **Gameable:** if points can be farmed, fixing that beats every other feature.
- **Manually adjustable:** nobody, not even admins, can hand out or change a score.
- **Dependent on the internet:** not at runtime and not for installation.

*Quests are the work. Gold is the priority. XP is the story.*
