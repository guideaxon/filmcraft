@AGENTS.md

## Fork policy: upstream sync

We only pull `upstream/main`. Do not fetch, merge or cherry-pick other users' upstream branches, forks or tags. The `upstream` remote is configured to fetch `main` only (`git config remote.upstream.fetch`), with no tags. Review every pulled change for security first (see `docs/fork-history.md`).
