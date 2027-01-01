# Changelog

## Unreleased

- Added the opt-in `gix-reads` feature and `Jailed::gix_repository`, the one function that opens a repository in-process through gitoxide for a browse root. It is no weaker than the hardened `git` CLI path: it discovers upward from the pinned root without reading any `GIT_*` variable, and refuses a bare repository, a repository not owned by the current user that no `safe.directory` names, object directories or alternates outside the repository, a `.git` file that is not a linked worktree, `include`/`includeIf` in the repository's configuration, symbolic links among the refs, and grafts. Rules and tests: `docs/research/gix-reads.md`, "Opening a repository for a browse root". No endpoint reads through it yet, and a default build adds no crate (ledger #4263).
- Added an opt-in `gix-spike` status parity test comparing complete porcelain records for renames, submodules, sparse checkouts, ignored files, and a browse root below the worktree (ledger #4262). Default behavior is unchanged.

## 0.25.2

- A pull request whose diff holds binary bytes renders again instead of being refused whole ("returned a non-UTF-8 diff"). A file whose changes are not UTF-8, or hold a NUL, keeps its header lines and shows "Binary content, not shown: path" in place of its content; every other file's diff is unchanged. The path is read from git's C-quoted form too (`"b/caf\303\251.json"` shows `café.json`), without the tab git adds after a name holding a space, and escaped so it stays on one line; a header that gives no name reads "a file whose name could not be read". A control character other than tab, newline and a carriage return ending a line (CRLF), such as ESC or a lone carriage return in a text file, is shown escaped (`\x1b`, `\r`) on every face; a diff whose only control characters are CRLF line endings is unchanged byte for byte. The PR explanation and review never send binary content to a model: the prompt names the file and says its content was left out. A diff without such bytes keeps exactly its text and content hash, so no annotation drifts (ledger #5208).

## 0.25.1

- The repository pull request page can now reach older pull requests. A "Show more pull requests" button after the last row asks for twice as many, and the page says how many it is showing and when more are available. Past GitHub's 1,000-result search window, it says older pull requests may exist (ledger #4853).
- The directory pull request listing states the window it searches: how many recent commits touching the path, and how many recently updated open pull requests.

## 0.25.0

- Moved to ikigai-core 0.5.7, which enables clean reuse by default, and updated the related ikigai dependencies to their core 0.5 releases.
