# Changelog

## Unreleased

- Git reads in partial clones no longer fetch missing objects. A missing reviewed version or a known missing indexed rule produces a local read error instead of an incomplete result. If Git cannot list ignored files or the rule check cannot run, directory reads retain the name-only fallback. The rule check runs only when Git config identifies a partial clone or a promisor remote (ledger #5685).

- Orphaned annotations now wrap long quotes, paths, and the orphan label at phone widths. Annotation and finding controls fit within the panel (ledger #5680).
- Added the opt-in `gix-reads` feature and `Jailed::with_gix_repository`, the one function that opens a repository in-process through gitoxide for a browse root. It lends the repository to a closure and returns the closure's answer only if the root's names still lead to the directories the jail opened. It is no weaker than the hardened `git` CLI path: it discovers upward from the pinned root without reading any `GIT_*` variable and stops where git stops, and it refuses a bare repository (a linked worktree of one is served), a repository not owned by the current user that no `safe.directory` names, alternates outside the repository, symbolic links among the object folders, the refs and `index`, `config`, `config.worktree` and `shallow`, a `.git` file that is not a linked worktree, `include`/`includeIf`, `gitoxide` sections and unknown `extensions.*` keys in the repository's configuration, a `refStorage` other than `files`, and grafts. Only a repository that is not there is `NotFound`. Rules and tests: `docs/research/gix-reads.md`, "Opening a repository for a browse root". No endpoint reads through it yet, and a default build adds no crate (ledger #4263).
- Added an opt-in `gix-spike` status parity test comparing complete porcelain records for renames, submodules, sparse checkouts, ignored files, and a browse root below the worktree (ledger #4262). Default behavior is unchanged.
- The opt-in `gix-spike` test now measures cached and recomputed kernel reads and checks which readers run again when packed refs or worktree HEADs change. Browse behavior is unchanged (ledger #4259).

## 0.25.2

- A pull request whose diff holds binary bytes renders again instead of being refused whole ("returned a non-UTF-8 diff"). A file whose changes are not UTF-8, or hold a NUL, keeps its header lines and shows "Binary content, not shown: path" in place of its content; every other file's diff is unchanged. The path is read from git's C-quoted form too (`"b/caf\303\251.json"` shows `café.json`), without the tab git adds after a name holding a space, and escaped so it stays on one line; a header that gives no name reads "a file whose name could not be read". A control character other than tab, newline and a carriage return ending a line (CRLF), such as ESC or a lone carriage return in a text file, is shown escaped (`\x1b`, `\r`) on every face; a diff whose only control characters are CRLF line endings is unchanged byte for byte. The PR explanation and review never send binary content to a model: the prompt names the file and says its content was left out. A diff without such bytes keeps exactly its text and content hash, so no annotation drifts (ledger #5208).

## 0.25.1

- The repository pull request page can now reach older pull requests. A "Show more pull requests" button after the last row asks for twice as many, and the page says how many it is showing and when more are available. Past GitHub's 1,000-result search window, it says older pull requests may exist (ledger #4853).
- The directory pull request listing states the window it searches: how many recent commits touching the path, and how many recently updated open pull requests.

## 0.25.0

- Moved to ikigai-core 0.5.7, which enables clean reuse by default, and updated the related ikigai dependencies to their core 0.5 releases.
