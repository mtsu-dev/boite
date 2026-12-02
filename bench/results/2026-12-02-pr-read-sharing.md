# Pull request reads per session, 2026-12-02

Measured with Bun 1.4.4 on Linux against `2c6644ec8` (before) and this branch
(after), with a temporary real core, echo threads and a scripted GitHub. No
`gh` login or real repository was used.

```sh
bun bench/pr-read-sharing.ts
```

Each variant runs 10 sessions of 55 minutes on a virtual clock. Three
threads watch one pull request: the agent that opened it at 0, its parent
20 s to 4 min later and a third thread 1 to 8 min in. Two more threads of the
repository sit in the sidebar. A desktop polls every badge each minute (every
15 s for a thread at work) and a phone polls the parent's. GitHub runs checks,
posts a bot walkthrough and review, takes a new head, gets a human approval,
and the user refreshes the parent's links by hand, then merges. Every
`gh` launch shares the core's one login, so the account is constant.

Two launches are equivalent when they make the same request. A launch counts
as reusable within W when an equivalent one started less than W before it.

## Before: one read per pull request per pass

| Read | Launches | Equivalent < 1 s | < 15 s | < 30 s | < 60 s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Watch fingerprint | 1639 | 0 | 734 (45%) | 1235 (75%) | 1615 (99%) |
| Watch detail | 307 | 0 | 106 (35%) | 189 (62%) | 229 (75%) |
| Watch remarks, each of 3 lists | 176 | 0 | 50 (28%) | 88 (50%) | 103 (59%) |
| Who merged | 30 | 0 | 12 (40%) | 20 (67%) | 20 (67%) |
| Repository page (badges, links, proofs) | 2010 | 0 | 0 | 1899 (94%) | 2000 (100%) |
| `gh pr view` (refresh, proof) | 10 | 0 | 0 | 0 | 0 |
| Base rules, branch protection | 50 each | 0 | 0 | 0 | 0 |
| All `gh` reads | 4624 | 0 | 1002 (22%) | 3607 (78%) | 4173 (90%) |

With the restart at 30 min: 4539 reads, 1240 (27%) equivalent within 15 s,
fingerprints 904 of 1644 (55%).

Every equivalent read within 15 s comes from the watches: staggered watches of
one pull request share nothing across passes. The repository page is already
shared for 15 s (repeats start at that age), and `gh pr view` runs only on
the manual refresh and the merge proof. Repository page counts move by about
5% from one run to the next, since badge polling follows which threads are at
work; the watch reads do not.

## After: watches share reads across passes

| Read | Launches | Equivalent < 15 s | < 60 s |
| --- | ---: | ---: | ---: |
| Watch fingerprint | 587 (-64%) | 39 (7%) | 97 (17%) |
| Watch detail | 132 (-57%) | 5 (4%) | 25 (19%) |
| Watch remarks, each of 3 lists | 80 (-55%) | 1 (1%) | 5 (6%) |
| Who merged | 10 (-67%) | 0 | 0 |
| Repository page | 1985 | 0 | 1975 (99%) |
| All `gh` reads | 3064 (-34%) | 47 (2%) | 2112 (69%) |

With the restart: 2963 reads (-35%), fingerprints 589. The fingerprints that
still repeat within 15 s include a new watch's first read, which never takes
an earlier one, and the read that ends a burst, which takes only one begun
after the burst was over.

Delivery did not change. Wakes over the 10 sessions: agent 50, parent 50,
third thread 49 or 50 from one run to the next, before and after alike (two
runs of each). Median delay from a GitHub event to the wake: 59 s before,
63 s after; 82 s before and 46 s after with the restart.
