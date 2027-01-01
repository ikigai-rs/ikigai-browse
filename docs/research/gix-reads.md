# Reading git in-process through gitoxide: a measured spike

Ledger #2496. Status: research note. The measurement example and the kernel test (ledger #4259)
use the opt-in `gix-spike` feature, which CI exercises. Default behavior is unchanged: every browse
endpoint still reads git through the hardened CLI in `src/checkout.rs`. Since ledger #4263 the
library has one function that opens a repository through `gix`, behind the opt-in `gix-reads`
feature, and no endpoint calls it yet (see "Opening a repository for a browse root" at the end).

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
6. **Done since this spike ran:** ledger #4263, "Opening a repository for a browse root" below.
   The original proposal follows. **Confine gix's repository reads like the jail confines names.** Specify how a gix-backed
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

## Opening a repository for a browse root (ledger #4263)

Follow-up 6 above. `Jailed::with_gix_repository` in `src/checkout/gix_repo.rs`, behind the opt-in
**`gix-reads`** feature (off by default, so a default build adds no crate), is the one function
in the crate that opens a repository in-process. The reads that replace a spawn (ledgers #4260
and #4261) open repositories only through it. The test `only_this_module_opens_a_repository`
fails if another source file calls `gix::open`, `gix::discover`, `gix::init`,
`ThreadSafeRepository`, `open_opts` or `upwards_opts`, or reaches another repository through the
one it is lent (`.submodules(`, `.worktrees(`, `main_repo(`, `into_repo`). `gix-spike` stays for
the example and the older tests.

It never returns a `gix::Repository`. It takes a closure: it opens the repository, runs the
caller's reads on it, then checks again that the root's names still lead to the directories the
jail opened, and returns the closure's answer only if they do. Every other rule below is checked
when the repository is opened, so a caller opens once for each request.

The rule behind every row: the gix path is no weaker than the CLI path's hardening
(`harden_git`: `REPOSITORY_ENV` and `TOKEN_ENV` removed; `safe.bareRepository=explicit`,
`core.fsmonitor=false` and `core.hooksPath=/dev/null` in the command scope; the working
directory pinned by `fchdir` to the jailed handle). Where gitoxide cannot do what the CLI does,
or where following the repository would read outside it, the repository is **refused** rather
than read. A refusal is `Error::Endpoint` naming the rule. Only a directory in no repository is
`Error::NotFound`; a permission error or another failure while looking is `Error::Endpoint` with
its cause, as `path_error` keeps it for the jail. Each test is in `src/checkout/gix_repo.rs`
(`checkout::gix_repo::tests`) and runs under `cargo test --features gix-reads`. CI runs them on
Linux and macOS through its existing `gix-spike` job: `gix-spike` turns `gix-reads` on.

| # | Rule | CLI path today | gix path | Test |
|---|---|---|---|---|
| 1 | Discovery bounds and ceiling | git starts in the jailed directory (`fchdir` on the pinned handle) and walks up to `/`, not across a filesystem unless `GIT_DISCOVERY_ACROSS_FILESYSTEM` is inherited, stopping at an inherited `GIT_CEILING_DIRECTORIES`. It stops at the first `.git` that is not a directory (an invalid gitfile, or one naming a missing folder) with an error | Starts at the jailed directory and walks up, never across a filesystem, with no ceiling: a root below its work tree's top is supported, as on the CLI path. gix takes a path, not a handle, so the jailed names must still lead to the directories the jail opened (device and inode of the root and of the directory), checked before discovery, after opening and after the caller's reads; a swap is refused. A `.git` that is not a directory in any folder from the root up to, not including, the work tree found refuses the repository | `discovery_starts_at_the_root_and_walks_up_like_the_cli`, `replacing_the_root_does_not_redirect_the_repository`, `swapping_the_root_during_the_reads_is_an_error` (mirror `git_runs_in_the_jailed_root`, `replacing_root_does_not_redirect_reads_lists_or_git`); `discovery_stops_where_git_stops`; `a_failure_while_looking_is_not_absence`. The filesystem boundary is not tested: a test cannot mount a filesystem |
| 2 | Refuse a discovered bare repository | `safe.bareRepository=explicit`: git refuses a bare repository it discovers, whether tracked files spell one or the root is one. A linked worktree of a bare repository is served | Discovery that finds a bare repository (`Path::Repository`) is refused. So is a repository whose configuration makes it bare (`core.bare=true`) or moves its work tree (`core.worktree` with `core.bare=false`): what is opened must be the work tree, git directory and common directory that were judged. `core.worktree` without `core.bare` is ignored, not refused, and the folder found is used. A linked worktree of a bare repository (`git clone --bare` then `git worktree add`, or the layout with a `.bare` folder) is served: only the bare refusal is skipped for it, and its work tree is still checked | `a_bare_repository_is_refused_as_the_cli_refuses_it` (mirrors `an_embedded_bare_repository_in_a_root_runs_none_of_its_config`), `configuration_may_not_make_it_bare_or_move_its_work_tree`, `a_linked_worktree_of_a_bare_repository_is_served`, `the_opened_repository_is_the_judged_one` |
| 3 | Ignore inherited `GIT_*` overrides | Removes `GIT_DIR`, `GIT_WORK_TREE`, `GIT_COMMON_DIR`, `GIT_INDEX_FILE`, `GIT_OBJECT_DIRECTORY`, `GIT_ALTERNATE_OBJECT_DIRECTORIES`, `GIT_NAMESPACE` and the GitHub tokens; appends to an inherited `GIT_CONFIG_COUNT` | Reads no `GIT_*` variable at all: discovery through `upwards_opts` (never the `_with_environment_overrides` entry points or `apply_environment`), and gitoxide's environment permissions deny everything but `HOME` and `XDG_CONFIG_HOME` (to find the user's configuration, as git does). Inherited `GIT_CONFIG_*`, `GIT_CONFIG_GLOBAL`, `GIT_CEILING_DIRECTORIES`, `GIT_DISCOVERY_ACROSS_FILESYSTEM` and `GIT_NO_REPLACE_OBJECTS` are ignored too | `the_inherited_git_environment_is_ignored`, in a child process so the variables reach no other test (mirrors `tests/host_env.rs`); the root is two levels below the inherited ceiling |
| 4 | `safe.directory` and ownership | git refuses a repository owned by another user ("dubious ownership") unless a protected `safe.directory` (system, global or command scope) names it | `bail_if_untrusted(true)`: refused unless gitoxide judges it fully trusted, which for another user's repository means a `safe.directory` in the system or global configuration names it. An empty `safe.directory` resets the list on both paths | `foreign_ownership_is_refused_unless_safe_directory_names_it`: each half runs in a child with a scratch `HOME` whose `.gitconfig` sets `directory = *` and then resets the list with an empty `directory =`, so the machine's own configuration decides nothing. Both paths refuse; with `*` alone both read; once the list names the repository after the reset, both read. A test cannot make a file another user's without root, so ownership is simulated on both paths: git's own `GIT_TEST_ASSUME_DIFFERENT_OWNER` for the CLI, and for gitoxide a test-only trust seam that replaces only the ownership probe |
| 5 | No program from the repository's configuration on object and ref reads | `core.fsmonitor=false`, `core.hooksPath=/dev/null` | The same three command-scope values are passed as API overrides. gitoxide starts no fsmonitor, hook or other program on object and ref reads in any case, so the test passes with or without them. `status` can run a filter program that the repository's configuration names (`filter.<driver>.clean` or `.process`), on both paths; nothing here reads `status` | `repository_configured_programs_do_not_run_on_gix_reads` (mirrors `repository_configured_programs_do_not_run_on_reads`, same fixture). It does not fail when the overrides are removed, since gitoxide starts no program there |
| 6 | Alternates, the object directory and repository files outside the repository | git follows `objects/info/alternates` anywhere, and an `objects` directory, folder or file that is a link to anywhere | Every alternate (resolved recursively) must resolve inside the repository's common directory, and a missing one is refused. A symbolic link at `objects`, its two-character folders, `objects/pack` or `objects/info`, in the repository and in each alternate inside it, refuses the repository, and so does one at `index`, `config`, `config.worktree` or `shallow`, in the common directory and in a linked worktree's private one. Loose objects themselves are not checked | `object_directories_outside_the_repository_are_refused` (the CLI reads the outside objects in the same fixture), `symbolic_links_among_the_repository_folders_are_refused`, `symbolic_links_among_the_refs_are_refused` (a linked worktree's private `index`) |
| 7 | A `.git` file that points elsewhere | git follows a `gitdir:` file, or a `.git` link, to any git directory | Followed only to a linked worktree: `.git` is a regular file, the target is `<common>/worktrees/<name>`, its `commondir` names `<common>` and its `gitdir` names this `.git` file back. A `.git` link, a `gitdir:` to another repository, and a submodule checkout's `.git` file are refused. A `.git` directory that has a `commondir` of its own is refused | `a_git_file_is_followed_only_to_a_linked_worktree` (a linked worktree reads as the CLI reads it; the CLI follows the others), `each_linked_worktree_link_is_checked` (each of the four links broken alone) |
| 8 | `include.path` and `includeIf` | git reads every file a configuration includes | No include is followed from any configuration file, and a repository whose own configuration (`config`, `config.worktree`) has an `include` or `includeIf` section is refused, since the CLI would read it | `includes_in_the_repository_configuration_are_refused` (the CLI reads the included value), `includes_are_not_followed` (the user's `.gitconfig` includes a file; the CLI reads its value, gitoxide does not) |
| 9 | Symbolic links among the refs | git follows a loose ref that is a link, and a linked `HEAD`, `packed-refs` or refs directory | A symbolic link at `HEAD`, `packed-refs` or anywhere under `refs/`, in the common directory or a linked worktree's private one, refuses the repository | `symbolic_links_among_the_refs_are_refused` (the CLI resolves the linked loose ref; a linked worktree's private `HEAD`) |
| 10 | Replace refs and grafts | git honors `refs/replace/` and `info/grafts` | Replace refs read as the CLI reads them (a replaced object reads as its replacement). gitoxide does not read grafts, so a repository with `info/grafts` is refused | `replace_refs_read_as_the_cli_and_grafts_are_refused`; `the_inherited_git_environment_is_ignored` also shows `GIT_NO_REPLACE_OBJECTS` is not read |
| 11 | `gitoxide` settings in the repository | git has no `gitoxide` settings and reads none | A repository whose own configuration (`config` or `config.worktree`) has any `gitoxide` section is refused, with its own message | `gitoxide_sections_in_the_repository_configuration_are_refused`: index file, shallow file, refs namespace and replace-ref base, and one in `config.worktree` |
| 12 | A format gitoxide cannot read as git does | git reads the formats it knows and refuses the others | An `extensions.*` key outside `objectFormat`, `worktreeConfig`, `relativeWorktrees`, `preciousObjects` and `refStorage` is refused, and so is a `refStorage` other than `files` | `formats_gitoxide_cannot_read_as_git_does_are_refused` (`partialClone`, an unknown key and `reftable` refused; `refStorage=files` and `worktreeConfig` read) |

Each check above was removed alone, and a test then failed (the pull request for ledger #4263
lists the runs), except these: the filesystem boundary (rule 1) and the program rule (rule 5),
which stay untested, and the refusals no fixture reaches (a repository with no work tree, a work
tree that does not enclose the root, an object or refs folder that cannot be read).

Some ordinary repositories are refused by this path though the CLI reads them: a work tree made
with `git init --separate-git-dir` (its `.git` file names a git directory that is no linked
worktree), a worktree moved by hand without `git worktree repair` (its `gitdir` no longer names
its `.git` file back), and a repository with a missing alternate.

Opening checks the refs folder for symbolic links, so its cost grows with the number of loose
refs. With 10,000 loose refs, opening and reading `HEAD` took 22 ms in a debug build, against 6 ms
for one `git` process (the review's measurement). The ignored test
`opening_cost_with_many_loose_refs` repeats it (`cargo test --features gix-reads --lib --
--ignored opening_cost --nocapture`): on the Linux machine that wrote this section, in a debug
build, 19 ms in-process against 37 ms for one `git rev-parse HEAD` through the CLI path, where a
`git` process in a repository with no extra refs also takes about 36 ms.

A repository's own `.git` is not tracked content: whoever can write it is on the host, as for the
CLI path's hooks (ledger #3988). The tree and file pages still read the work tree through the
jail, not through this function.
