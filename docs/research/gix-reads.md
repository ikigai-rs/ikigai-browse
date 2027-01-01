# Reading git in-process through gitoxide: a measured spike

Ledger #2496. The measurement example and the kernel test (ledger #4259) use the opt-in
`gix-spike` feature, which CI exercises. No library code calls `gix`. Browse endpoints still
read git through the hardened CLI in `src/checkout.rs`.

## Question

Would browse serve its git **reads** better through the `gix` library (gitoxide) than through
`git` subprocesses? Writes, `gh` and GitHub stay on the CLI whatever the answer is. The item
listed five claims. Each one is graded below as **held**, **partly held**, **did not hold** or
**not tested**.

## What browse actually runs today

Before timing anything, I counted the git spawns per endpoint from the source (every spawn goes
through `Jailed::git` / `Jailed::git_batch` in `src/checkout.rs`):

| Endpoint | git spawns per request | Commands |
|---|---|---|
| `tree`, `file` | **0** | none: both read the working tree through the jail (`openat`, `O_NOFOLLOW`), not git objects |
| `git-state` | 3 | `status --porcelain -z -- .`, `rev-parse --show-prefix`, `rev-parse HEAD` (`src/lib.rs`, `git_state`) |
| `hash:` | 1 | `ls-files -z --others --ignored --exclude-standard --directory` (`src/hash.rs`, `git_ignored`) |
| review judgment (find the reviewed version) | 3 | `rev-list --all -- <path>`, `cat-file --batch-check`, `cat-file --batch` (`src/judge.rs`) |

There is no "log for a path" endpoint today. The nearest thing is the judgment's
`rev-list --all -- <path>`. This changes the scope of claim 1: the most common pages (tree and
file) spawn no git at all, so a git library cannot speed them up. Only `git-state`, `hash:` and
review judgment can gain.

## Method

`examples/gix-read-spike.rs` (`cargo run --release --example gix-read-spike --features gix-spike --
<repo> [path] [n]`) runs each read three ways and compares the answers:

- **cli**: `git -C <repo> …`, one process per read. This is the same as browse's spawns, minus
  the `fchdir` pre-exec and the environment scrubbing, which cost nothing measurable.
- **gix warm**: one `gix::Repository` opened once and reused. A long-lived module would hold it
  this way.
- **gix cold**: `gix::open` on every read. This is the like-for-like comparison with a spawn,
  which rediscovers the repository each time.

Each cell is the median of `n` runs after one warm-up run. The `parity` column compares the
CLI's answer with gix's (a hash, an entry count, a size or a dirty-path count).

- Machine: a macOS laptop, Rust 1.99.1, git 2.54.0, release build, `gix` 0.90.0.
- Load: quiet. These are not the loaded upper-bound conditions of the item's original numbers,
  which were 7.5–16 ms per call.
- Repositories: this crate's own checkout, which is a linked worktree (about 270 tracked files,
  one modified and one untracked), and seven small fixtures built by script under
  `target/spike-fixtures`.

## Results

### This checkout (worktree, `n=50`, path `Cargo.toml`)

| Read | cli | gix warm | gix cold | parity |
|---|---:|---:|---:|---|
| `rev-parse HEAD` | 5.06 ms | 0.036 ms | 0.214 ms | same |
| `ls-tree -r HEAD` (entry count) | 5.82 ms | 0.241 ms | 0.467 ms | same |
| `cat-file -s HEAD:<path>` (size only) | 5.40 ms | 0.087 ms | 0.268 ms | same |
| `cat-file -p HEAD:<path>` (bytes) | 5.53 ms | 0.163 ms | 0.348 ms | same |
| `log -1 -- <path>` | 5.51 ms | 0.184 ms | 0.368 ms | same |
| `status --porcelain` (dirty count) | 11.3 ms | 5.03 ms | 5.31 ms | same |
| **`git-state` page (3 reads)** | **21.4 ms** | **5.06 ms** | **5.35 ms** | same |

With `src/lib.rs` (a 4,000-line file) as the path, the numbers were within 0.15 ms of these.

### Awkward cases (`n=10`, path `a.txt`)

| Fixture | `git-state` page, cli → gix warm | Object/ref reads, cli → gix warm | parity |
|---|---|---|---|
| loose refs | 15.3 → 0.25 ms | ≈5.0–5.3 → 0.03–0.19 ms | all same |
| packed refs (`pack-refs --all`, `gc`; no loose heads) | 15.4 → 0.13 ms | ≈5 → 0.01–0.03 ms | all same |
| empty repository (unborn `main`) | 15.0 → 0.11 ms | ≈4.9 → 0.01 ms | see below |
| SHA-256 object format | 15.4 → 0.25 ms | ≈5 → 0.04–0.11 ms | all same |
| sparse checkout (cone `d`) | 15.7 → 0.34 ms | ≈5 → 0.04–0.31 ms | all same |
| superproject with a dirty submodule | 19.7 → 0.84 ms | ≈5 → 0.04–0.20 ms | all same (both report `sub` modified) |
| linked worktree on another branch | 15.6 → 0.37 ms | ≈5 → 0.04–0.19 ms | all same |

**Empty repository.** The rows reported as different are an artifact of how the example
compares output. `git rev-parse HEAD` on an unborn branch fails but still echoes `HEAD` on
stdout, and the example compares stdout without checking the exit status. browse's `git_state`
filters on success and gets `head: None`. gix's `head_id()` is an error, which also maps to
`None`. The two agree on what browse would serve.

### Dependency, build and MSRV cost

- **Features:** `gix` with `default-features = false` needs `sha1` and `sha256` (it refuses to
  compile with neither), plus `status` and `revision`. That covers every read above.
  - `hash:`'s ignored-path listing would also need gix's dir-walk / excludes support. It is not
    measured here.
- **Added crates:** 79 (238 against 159 unique normal and build dependencies, from `cargo tree`).
  Of those, 50 are `gix` or `gix-*` crates. None of them is in the default build.
- **Build time:** about 31 s of wall clock (≈375 CPU-seconds at 16 threads) to add `gix` to an
  otherwise built release tree, across two runs. This is approximate, not a clean measurement.
- **MSRV:** `gix` 0.90 declares `rust-version = 1.88`. This crate declares none.

## The claims

1. **Speed: an order of magnitude or more. Partly held.**
   - **Object and ref reads: held, by a wide margin.** They drop from about 5 ms to 0.01–0.3 ms
     warm, 25–150×. They are still ≥10× faster when the repository is opened again on every
     read.
   - **Working-tree status: did not hold on a real checkout.** It goes from 11.3 to 5.0 ms (2.2×)
     on this checkout, because stat-ing the work tree dominates and a library does not avoid
     that. On the small fixtures it was 20–60×.
   - **Per page:**
     - `git-state` drops from 21 to 5 ms (4×). It is bounded by status.
     - Tree and file pages spawn no git, so they gain nothing.
     - Review judgment's three spawns are all object/ref reads, so it is where the order of
       magnitude is real: about 15 ms of fixed cost per judgment becomes under 1 ms.
2. **Caching by object ID and ref. Held for the kernel fixture** (ledger #4259).
   The original spike did not measure this. The [follow-up test](#ref-scoped-invalidation)
   covers immutable blobs, branch tips and two worktrees' HEADs. Working-tree reads remain
   outside this result.
3. **Structure: typed objects, ids, size known before reading. Held.**
   - `find_header(id).size()` gives a blob's size without reading its body. It matched
     `cat-file -s` everywhere and costs about half of a full read. That is enough to refuse an
     over-budget body up front.
   - Ids are typed `ObjectId`s, SHA-1 or SHA-256, and parity held on a SHA-256 repository.
4. **Authority: `ambient: fs` only, never `process`. Held for the spike.**
   - Every gix read in the example is in-process file I/O and spawns no `git`.
   - A production endpoint would still have to decide how gix's own repository discovery and
     reads relate to the `Jailed` name confinement. Like the CLI today, gix reads `.git` outside
     the jail, which refuses `.git` paths by design.
5. **Safety: gix does not run code that a repository's config names. Held for `core.fsmonitor`.**
   - I wrote a fixture whose `.git/config` sets `core.fsmonitor` to a script that touches a
     marker file.
   - `git status` ran it and the marker appeared.
   - gix's status alone (`SPIKE_GIX_STATUS_ONLY=1`) did not run it, and the marker was absent.
   - (Since fixed: browse PR 163, ledger #3988, turned these hooks off on the CLI path; the
     paragraph below describes the hardening as it was when the spike ran.)
   - This also shows that browse's then-current CLI hardening (`harden_git`: environment scrubbing and
     `safe.bareRepository=explicit`) does not stop a non-bare repository's **own** config from
     starting a hook on `status`. That config is not tracked content, so this is a host-trust
     question rather than a remote-content one, but it is a real difference between the two
     paths.
   - The `safe.directory` / ownership class was not exercised here.

## Ref-scoped invalidation

[The integration test](../../tests/gix_ref_cache.rs) gives each branch a golden thread named
for its full ref and each worktree a separate HEAD thread. The blob reader takes a fixed object
ID and needs no ref thread. A composed view reads the topic tip and that original blob through
the kernel. It inherits its dependencies from both reads. All return cacheable representations,
and the test checks expiry and counts endpoint executions so identical bytes cannot hide a miss.

Both branches start packed. The test checks the old cached answers after each attached commit
but before processing notifications, then checks the new answers against Git. The same kernel
serves the whole sequence.

| Operation | Readers that ran again |
|---|---|
| Commit on unrelated main | Main tip and main HEAD |
| Repack with `git pack-refs --all` | None |
| Change the file and commit on topic in the linked worktree | Topic tip, linked HEAD and composed view |
| Detach linked HEAD, then commit detached | Only linked HEAD on each change |
| Detach main HEAD | Only main HEAD |
| Delete packed-only main | Only main tip |

An attached commit moves the shared branch ref and changes the ID returned by `head_id()`.
The linked worktree's own `HEAD` file still says `ref: refs/heads/topic`. Its reader therefore
depends on both the private file and the branch. Detaching drops the branch dependency.

**Where extra work goes.** Cutting every ref on a `packed-refs` event made both tip readers,
both HEAD readers and the view run again on a repack that changed no tip. The test watcher
uses `notify` on the common Git directory tree to catch file replacements. On a loose ref
event it checks that name. On a packed rewrite it checks both tracked names through gix,
respecting loose overrides, and cuts only changed IDs (including deletion). It compares HEAD
file contents independently. No extra endpoint ran in this sequence. A packed rewrite still
costs a lookup per tracked branch. This fixture processes events after Git exits and does
not establish freshness during concurrent writes or recovery from lost events.

### Repeated view read

I ran `cargo test --release --features gix-spike --test gix_ref_cache -- --nocapture`
21 times, each with a fresh fixture, on an Apple M5 Pro running macOS 27.3.1, Rust 1.100.1,
Git 2.54.0, gix 0.90.0 and ikigai-core 0.5.19. Median elapsed time for the same view request
was **0.83 µs cached before the cut**, **141.21 µs recomputed** and **1.00 µs cached on the
next read**. The first hit still returned the old tip. Recomputing opened the repository
again for the topic lookup and reused the cached blob. The timer includes request construction,
kernel dispatch and copying the answer. Git writes, notification delivery, watcher lookups and
the cut are outside it. The assertions check values and execution counts, with no time limit
on read performance.

## Recommendation

- **Use gix for object and ref reads.** Move review judgment's history lookup (`rev-list --all
  -- <path>` plus the two `cat-file` batches) and the two `rev-parse` calls in `git-state` to
  gix, behind a feature first. That is where the order-of-magnitude gain holds, and it removes
  `process` authority from the review path.
- **Status is a closer call.** The 2× speedup and claim 5 (no repo-configured hooks) argue for
  moving it, but it is the read with the most edge-case semantics: renames, submodules, sparse
  checkouts and ignore rules. It needs a parity test over porcelain output, not just counts,
  before it moves.
- **Tree and file pages:** leave them alone. They read the working tree, not git.
- **Other consumers:** do not move ikigai-repo's read endpoints, or other tools' history reads,
  on these numbers alone. The per-call gain is real, but it pays off only where a caller makes
  many reads per request or holds a repository open. Measure each caller's spawns per request
  first, the way the table above does for browse.
- **Dependency cost:** budget for it. It is 79 crates, about 30 s of build and an MSRV floor of
  1.88. Keep it behind a feature while evaluating production readers.

## Proposed follow-up items

1. **Done in ledger #4259.** [Ref-scoped invalidation](#ref-scoped-invalidation) through the kernel.
2. **Move review judgment's version lookup to gix behind a feature.** Replace `rev-list --all --
   <path>` and the two `cat-file --batch` spawns in `src/judge.rs` with gix reads. Keep the CLI
   path as the default, and add a parity test over the existing judge corpus.
3. **Read `git-state`'s HEAD and prefix through gix.** Replace the two `rev-parse` spawns, and
   keep `status` on the CLI until item 4 lands. Cover the unborn-branch and not-a-repository
   answers.
4. **Write a status parity test between gix and `git status --porcelain -z`.** Compare full
   porcelain records, not counts, on renames, submodules (dirty and new commits), sparse
   checkouts, ignored files and a root below its work tree's top. Run it before status moves.
5. **Done since this spike ran:** browse PR 163 (ledger #3988, browse 0.24.1) turns off repo-configured
   `core.fsmonitor` and hooks on browse's git reads, and ikigai-repo 0.7.1 does the same.
   The original proposal follows. **Decide whether the CLI path should neutralize repo-configured hooks.** For browse's read
   spawns, consider `core.fsmonitor=false` (and similar) in the protected command-scope config
   next to `safe.bareRepository`. Mirror whatever is decided in ikigai-repo's copy of the
   hardening.
6. **Confine gix's repository reads like the jail confines names.** Specify how a gix-backed
   endpoint opens its repository: discovery bounds, the ceiling directories, refusing a tracked
   bare repository, and environment overrides. That way it is no weaker than `harden_git`.
7. **Count git spawns per request in ikigai-repo and other history readers.** Repeat this note's
   spawn census for each candidate caller before deciding whether its reads should follow.

## Status porcelain parity follow-up (ledger #4262)

`cargo test --features gix-spike --test gix_status_parity` compares complete
porcelain-v1 records, including both status columns and rename source and destination,
against `git status --porcelain -z -- .`. Each fixture checks Git's expected bytes first,
then compares records without relying on output order. The test-only adapter combines
gix's tree/index and index/worktree changes; it is not a production implementation.

| Fixture | Result |
|---|---|
| Staged rename with an additional worktree edit, and unstaged rename | Same |
| Dirty submodule | Same |
| Submodule at a new commit | Same |
| Cone sparse checkout | Same |
| Ignored files and a modified tracked file matching an ignore rule | Same |
| Browse root below the worktree, with changes inside and outside | Same |

These fixtures are a gate for a future status implementation, not proof of parity for
all Git configurations, conflicts, pathspecs, or file types. No default code path changes.
