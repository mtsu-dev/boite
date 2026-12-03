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
and the user refreshes the parent's links by hand, then merges. Each woken
agent answers within the same second, so how long an echo turn takes in real
time does not decide which events share a wake: three runs of each variant
gave identical counts. Every `gh` launch shares the core's one login, so the
account is constant.

Two launches are equivalent when they make the same request. A launch counts
as reusable within W when an equivalent one started less than W before it.

## Before: one read per pull request per pass

| Read | Launches | Equivalent < 1 s | < 15 s | < 30 s | < 60 s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Watch fingerprint | 1613 | 0 | 789 (49%) | 1139 (71%) | 1589 (99%) |
| Watch detail | 307 | 0 | 123 (40%) | 183 (60%) | 222 (72%) |
| Watch remarks, each of 3 lists | 176 | 0 | 62 (35%) | 90 (51%) | 103 (59%) |
| Who merged | 30 | 0 | 14 (47%) | 18 (60%) | 20 (67%) |
| Repository page (badges, links, proofs) | 1101 | 0 | 0 | 543 (49%) | 1091 (99%) |
| `gh pr view` (refresh, proof) | 10 | 0 | 0 | 0 | 0 |
| Base rules, branch protection | 50 each | 0 | 0 | 0 | 0 |
| All `gh` reads | 3689 | 0 | 1112 (30%) | 2153 (58%) | 3231 (88%) |

With the restart at 30 min: 3744 reads, 1304 (35%) equivalent within 15 s,
fingerprints 931 of 1638 (57%).

Every equivalent read within 15 s comes from the watches: staggered watches of
one pull request share nothing across passes. The repository page is already
shared for 15 s (repeats start at that age), and `gh pr view` runs only on
the manual refresh and the merge proof.

## After: watches share reads across passes

| Read | Launches | Equivalent < 15 s | < 60 s |
| --- | ---: | ---: | ---: |
| Watch fingerprint | 567 (-65%) | 9 (2%) | 82 (14%) |
| Watch detail | 129 (-58%) | 5 (4%) | 18 (14%) |
| Watch remarks, each of 3 lists | 80 (-55%) | 1 (1%) | 5 (6%) |
| Who merged | 10 (-67%) | 0 | 0 |
| Repository page | 1101 | 0 | 1091 (99%) |
| All `gh` reads | 2157 (-42%) | 17 (1%) | 1206 (56%) |

With the restart: 2174 reads (-42%), fingerprints 574. The fingerprints that
still repeat within 15 s include a new watch's first read, which never takes
an earlier one, and the read that ends a burst, which takes only one begun
after the burst was over.

## What each thread was told

Every thread of every session received the same news items before and after
(712 items over 60 thread sessions, compared by the lines of each wake). Wakes
group them differently: agent 70 to 72, parent 74 to 72, third thread 66 to
67. An item reached its thread 4.4 s later on average, the same time at the
median, between 54 s earlier and 58 s later: a watch may take a read another
watch began up to an interval before its own was due. Median delay from a
GitHub event to the wake: 39 s before, 43 s after (42 s with the restart);
the longest is 79 s before and 78 s after. The items were compared on an
earlier revision of this branch; the after numbers above come from a rerun on
2026-12-03, whose wake counts per thread are the same.
