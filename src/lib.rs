//! `ikigai-browse` — repository browsing as ikigai resources.
//!
//! A standalone **ikigai module crate** (like `ikigai-fs` / `ikigai-repo`): a
//! host links it in and mounts [`space`] (or [`space_with_explain`]) over a
//! set of named **roots** — `(name, directory)` pairs. Each root then answers
//! these resource families:
//!
//! - `urn:repo:{repo}:tree` / `urn:repo:{repo}:tree:{path}` — a directory
//!   listing. Faces: `text/plain` (default; one `name<TAB>kind<TAB>size` entry
//!   per line), `as=text/html` (an htmx-navigable fragment — entries `hx-get`
//!   the child tree/file resources into `#browse`, ikigai-runbook's
//!   server-driven house style), `as=text/turtle` (the skolemized graph:
//!   `ik:Directory` / `ik:File` nodes under stable `urn:repo:…` IRIs, no blank
//!   nodes).
//! - `urn:repo:{repo}:file:{path}` — file content. Raw bytes by default under
//!   an extension-mapped media type (`application/octet-stream` fallback, with
//!   a UTF-8 sniff to `text/plain`); `as=text/html` renders a
//!   syntax-highlighted, line-numbered view whose lines carry `id="L{n}"`
//!   anchors (the surface S2's annotations target), inline markers at
//!   annotated lines, and — explanations mounted — an explain link and a
//!   review link, each beside its own "… with" backend menu. `proposals=`
//!   (store mounted; a list of the finding contract's severity words) draws
//!   the file's PENDING review findings of those severities beside their
//!   lines as proposal marks — labelled proposals, never annotations, nothing
//!   published — and the default draws nothing.
//! - `urn:repo:{repo}:state` — the **freshness oracle**: the git HEAD sha plus
//!   a short-status digest, one line; `as=application/json` yields
//!   `{head, dirty: [paths]}`. Uncacheable by design — it exists to be the
//!   cheap "has anything changed?" probe that later stages key caches on.
//! - `urn:repo:{repo}:hash[:{path}]` — the **content hash** (S1): sha-256 of a
//!   file's bytes, or the merkle construction over a directory's entries, so
//!   one edit re-keys exactly the path to the root.
//! - `urn:repo:{repo}:explain[:{path}]` + `:explain-versions[:{path}]` — the
//!   S1 **explanation archive** ([`space_with_explain`]): LLM-derived
//!   orientation, derived once per `(path, content-hash, version-tag)` and
//!   persisted in a host-injected Oxigraph store. `:explain-status[:{path}]`
//!   says what a plain explain click would do now (archived, or derive with a
//!   named model) by the explain's own key — the cost line the faces load
//!   under their explain button (the private `progress` module).
//! - `urn:iki:annotation:{id}` + `urn:repo:{repo}:annotations[:{path}]` — S2 **Web
//!   Annotations** (`oa:`) on files ([`space_with_annotations`], and included
//!   by [`space_with_explain`] — one shared store): quote + position selectors
//!   that RE-ANCHOR when the target drifts and are orphan-flagged (never
//!   dropped) when the quote is gone. The file HTML face gains an annotations
//!   panel and marks annotated lines; a successful annotate from its form
//!   returns to the same view with the new card focused (`focus={id}`).
//! - `urn:repo:{repo}:review:{path}` + `:review-options:{path}` — the S4
//!   **machine review pass** ([`space_with_explain`]): region-grain LLM
//!   commentary minted as PENDING FINDINGS (provenance-distinguished —
//!   `dcterms:creator`, `sh:resultSeverity` = the model's proposal,
//!   `prov:wasGeneratedBy`), the pass archived by `(path, content-hash,
//!   review-tag)` so re-sourcing unchanged content mints nothing.
//!   `review-options` is the host's `provider=` allowlist grouped by MODEL —
//!   what the file face's "review with…" menu renders, derivation-free and
//!   needing only the browse grant. `:review-status:{path}` is the review
//!   button's cost line, by the review's own key. ⚠ `review-options` is not a
//!   listing of archived passes:
//!   the findings listing already carries `creator` and `generated_by` on
//!   every finding.
//! - `urn:iki:finding:{id}` + `urn:repo:{repo}:findings[:{path}]` — the
//!   **pending review queue** ([`space_with_explain`]). ★ **Nothing a machine
//!   produces reaches the annotation family on its own**: a review pass mints
//!   findings, and `Sink urn:iki:finding:{id} decision=publish` — gated by
//!   `urn:cap:annotate` — is the only promotion path. The model PROPOSES a
//!   severity from a closed set; the human accepts or re-rates it and **both
//!   ratings are kept**, on the finding and on its decision node. Declining
//!   keeps the finding as a record rather than discarding it. ⚠ A queue, not
//!   a gate: a pending finding blocks no commit, push or merge.
//! - `urn:repo:{repo}:prs` + `urn:repo:{repo}:pr:{n}` (and, explanations
//!   mounted, `…:pr:{n}:explain` / `…:pr:{n}:review`) — the **pull-request
//!   family**: ikigai-repo's pr facades resolved THROUGH THE KERNEL at
//!   runtime (`dir=` the root's directory; no crate dependency, and a typed
//!   NotFound when they are not mounted). The PR page's DIFF is an annotation
//!   surface — annotations target the PR IRI and drift like file ones — and
//!   the derived layers archive by the HEAD COMMIT (`headRefOid`), so new
//!   commits re-derive and prior entries stay addressable.
//! - `urn:repo:style` — the **theme stylesheet** the classed highlight faces
//!   bind to (`text/css`, root-independent, cacheable): each configured theme
//!   inside its own `@media (prefers-color-scheme: …)` block, all targeting the
//!   `hl-` classes the HTML faces emit. The themes and the contrast floor come
//!   from the layered `a11y.toml` via `ikigai-a11y` (see [`Mount::app`]), and
//!   every colour below that floor is lifted to its own theme's default
//!   foreground — repaired in the theme's palette, nothing invented.
//!   Cacheable with a golden thread per candidate config file, and
//!   [`Mount::space_watched`] hands the host the watch that cuts them, so an
//!   edited `a11y.toml` lands on the next read instead of the next restart.
//! - `urn:repo:style:layout` — the **layout stylesheet** for the `browse-*`
//!   classes the HTML faces emit (`text/css`, root-independent, cacheable, a
//!   build constant): crumbs, entry lists, the action strip, the explain and
//!   review disclosure menus, annotation cards and the create form, the
//!   pull-request listings. A door serving these faces links it BESIDE
//!   `urn:repo:style` — that one is the syntax theme inside a file view, this
//!   one is the page furniture. ★ It styles only what this crate emits (no bare
//!   `body`/`button`/`pre` rules), so a host can link it inside its own chrome.
//!   A door that knows the caller cannot write annotations sets
//!   `data-browse-posture="read-only"` on any ancestor and the create form is
//!   hidden — presentation only; the Sink is capability-gated regardless. See
//!   the `layout` module docs for why it is a sibling rather than an extension.
//! - `urn:repo:{repo}:prs:{path}` — the **contextual** listing: the PRs that
//!   touched anything at or under a path, newest first — open PRs by
//!   intersecting their changed files (`urn:repo:pr:files`), merged PRs mined
//!   from the path-scoped commit log (`urn:repo:log path=`) by the
//!   squash-merge `(#N)` subject convention. Subdirectory tree pages lazy-load
//!   THEIR listing; the root keeps the repo-wide block.
//!
//! ## Resolution is the access model
//!
//! A `{repo}` that is not a configured root is a **clean miss** — no bound
//! grammar mentions it, so resolution falls through to whatever else is
//! mounted rather than erroring here. Paths are **jailed** to their root:
//! `..` and absolute segments are rejected lexically, and the canonicalized
//! target must stay inside the canonicalized root. Every filesystem read then
//! walks from an open root handle with `openat(O_NOFOLLOW)` on each component,
//! closing the former check-then-act symlink-swap window. Concurrent changes
//! can fail a read; this is not a snapshot. Hard links, mount changes, and
//! control of the root's ancestors at initial open are outside the guarantee.
//! Git's working directory is pinned, but its own repository traversal is not
//! sandboxed by this jail.
//!
//! **`.git` is never served** (ledger #1126). A path any of whose components is
//! `.git` (ASCII case-insensitively: the default macOS volume is
//! case-insensitive, so `.GIT/config` opens the same file) is a `NotFound` at
//! every door that touches the filesystem — file, tree, hash, explain, review,
//! judge, and the annotation Sink's anchoring read — judged on the path as
//! written AND on its canonical form, so a symlink inside the tree that points
//! into `.git` is refused too. `.git/config` can carry a credentialed remote URL,
//! and nothing under `.git` is source this crate exists to show. The listing
//! hides the same entries (a `.git` directory or file), so the enumerator never
//! offers what the resolver refuses.
//!
//! **A link is listed iff it is served** (ledger #1130). The tree face resolves
//! every symlink it lists through the jail and drops the ones it refuses — into
//! `.git`, out of the root, dangling, looping — and offers a link to an in-root
//! directory under the tree door. Every other enumerator (the merkle hash, the
//! explain rollup, the judge's test index) skips links outright.
//! ⚠ A HARDLINK is not a link: it is the same file under a second name, and
//! nothing distinguishes it from one, so a hardlink to `.git/config` placed
//! inside the tree is served as an ordinary file. That is out of scope by
//! design: whoever can create a hardlink in the tree can equally COPY the file
//! there, and no check on names or inodes can see a copy. The jail governs
//! which NAMES resolve, not where the bytes behind a name came from.
//! ★ This is NOT the explain config's ignore set: that set (`target`,
//! `node_modules`, …) exists to keep churn out of the archive's hash, it is
//! host-configurable, and `target/` is legitimately browsable. A host that
//! empties the ignore set still never serves `.git`.
//!
//! ## Manifold citizenship
//!
//! Roots are known at bind time, so the space enumerates **per-configured-root
//! rows**: for each root, the concrete resources (`urn:repo:{name}:tree`,
//! `:state`, `:hash`, …) and the `{path}`-templated ones
//! (`urn:repo:{name}:file:{path}`, …) are separate entries — the catalog and
//! the capability-scoped action manifold (`urn:kernel:actions`) advertise
//! exactly the repos an agent can actually browse, and every templated row
//! survives the kernel's probe-expansion (a `{repo}` template cannot: no
//! placeholder names a configured root). The bare `urn:iki:annotation` (Sink mints
//! an id) stays resolvable but unlisted; `urn:iki:annotation:{id}` is its row.
//!
//! ## Capabilities
//!
//! Every action requires `urn:cap:browse:read:*` (the wildcard **offering**
//! form: "holds some grant under this prefix"). A **grant** names roots —
//! `urn:cap:browse:read:{repo}` — and enforcement checks the target's root is
//! granted; the literal `urn:cap:browse:read:*` scope is an all-roots grant.
//! Declared = enforced: the kernel baseline-checks the wildcard before
//! dispatch, and the per-root check here does the rest.
//!
//! ## Reads that write: the drift pass
//!
//! ⚠ **Some Sources write the store.** Every face that shows annotations or
//! findings runs the drift pass first (ledger #252): when the content a stored
//! selector anchors to has moved, the record is RE-ANCHORED (or flagged
//! orphaned, or whole again) and that is persisted before the answer is built.
//! Repeat reads of unchanged content write nothing. Those endpoints are
//! [`REANCHORING_READS`], by description id.
//!
//! That is the one read that REWRITES a record. The derivations (explain,
//! review, judge-finding and their pull-request layers) also write on a read,
//! but only to ADD what they derived, archived under a key that changes when
//! their input does; their families say so where they are documented above.
//!
//! Findings and groups opt into caching under an archive-graph thread, cut by the
//! decision, review and judge writers through a browse-scoped notification Sink.
//! Their kernel-sourced file dependencies still control expiry: an unwatched file
//! makes a populated listing live. Recurrence groups and the unconfirmed walk reconcile
//! their declined twins before rendering as well as their queue rows. A file cut happens
//! before lazy drift writes; depending on that file while rendering a twin's unreconciled
//! stored selectors would let another read rewrite the twin after the view was cached.
//! Reviews announce committed findings before awaiting judges, and each committed verdict
//! is announced before any further await, so cancellation cannot skip those cuts.
//! A host writing findings through a raw store handle must also sink the notification
//! thread (reported in the listing's representation) before and after its writes.
//! Store update/load/graph-update doors are covered by their own threads too.
//! Other re-anchoring reads remain uncacheable; a host caching them in front of browse
//! must invalidate its entries when the store changes.
//!
//! ## Platforms
//!
//! Native-only by design: it reads the filesystem directly (the roots are the
//! platform data it fronts, like `ikigai-repo`) and shells out to `git` for
//! the state oracle (argument vector, never a shell string). No wasm face.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, OnceLock};

use ikigai_core::{
    ArgSpec, Bindings, Body, Description, Endpoint, EndpointSpace, Error, FailureClass, FnEndpoint,
    Grammar, Invocation, Iri, ReprType, Representation, Result, UriTemplate, Verb,
};
use ikigai_fn::html::{attr, html_text};
use ikigai_store::SharedWriter;
use oxigraph::model::{GraphName, NamedNode};
use oxigraph::store::Store;
use syntect::html::{css_for_theme_with_class_style, line_tokens_to_classed_spans, ClassStyle};
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxDefinition, SyntaxSet};
use syntect::util::LinesWithEndings;

mod annotate;
mod archive;
/// The checkout a root serves, read from disk: every filesystem read and every
/// `git` run goes through its jailed paths (Hypothesis H).
mod checkout;
/// Store checks that list and never write — today, the records minted against
/// a `.git` path before 0.18.2 refused it (ledger #1130). Public so a host or
/// the `git-dir-doctor` example can run them over any store.
pub mod doctor;
mod explain;
mod file_body;
mod file_read;
mod finding;
/// Finding GROUPS — `group=` on the findings face: the machine proposes a set
/// of pending findings, a human decides it once. Proposals only; no Sink.
mod group;
mod hash;
pub use file_read::MAX_FILE_BYTES;
/// The JUDGE — a second call per serious review finding that confirms or
/// refutes it with the context the reviewer lacked, attached to the finding.
mod judge;
/// The layout stylesheet for the `browse-*` classes the HTML faces emit —
/// `urn:repo:style:layout`, the sibling of `urn:repo:style`. See the module
/// docs for why it is a sibling and not an extension.
mod layout;
/// The one-shot that moves a pre-0.3.0 store's annotations into the
/// `urn:iki:` namespace. Public because the `migrate-annotation-ns` binary
/// (feature `migrate`) is a separate crate target and because the transform
/// is the interesting part — the binary is `Store::open` and a table.
///
/// ★ A stopgap for a missing primitive: with a `urn:sparql:update` this would
/// be a query, not a program. See the module docs.
pub mod migrate;
mod pr;
mod pr_diff;
/// What a model-backed control will cost before the click (the
/// `explain-status`/`review-status` cost line) and what it is doing during the
/// wait (a polite live region named by `hx-indicator`).
mod progress;
mod review;
/// Revised and unconfirmed decisions (ledger #653): the computed `confirmed`
/// flag, bursts, and the `summary=unconfirmed` walk.
mod revision;
/// `superseded` — the state of an undecided finding whose file's current
/// review does not stand behind it; computed on read, never stored.
mod supersede;
/// The watch that keeps `urn:repo:style` fresh — see [`Mount::space_watched`].
mod watch;

use annotate::MarkerKind;
use archive::Archive;

pub use annotate::CAP_ANNOTATE;
pub use explain::ExplainConfig;
pub use layout::LAYOUT_IRI;
pub use watch::{ConfigWatch, StyleWatch, WatchError};

/// The wildcard capability every browse action declares: an agent is offered
/// these resources iff it holds *some* grant under this prefix. Held literally,
/// it is an all-roots grant.
pub const CAP_WILDCARD: &str = "urn:cap:browse:read:*";

/// The grant prefix: `urn:cap:browse:read:{repo}` grants one configured root.
pub const CAP_PREFIX: &str = "urn:cap:browse:read:";

/// The endpoints whose **Source can write the store**, by description id: each
/// runs the drift pass over the annotations or findings it shows, and persists a
/// record whose anchor moved (see "Reads that write" in the crate docs). A host
/// cache in front of any of them goes stale on a re-anchor unless it cuts on a
/// store write. No other browse read rewrites a stored record (a derivation adds
/// its own, under a new key).
///
/// The writing faces are: `annotation`, `finding`, `browse-annotations`,
/// `browse-findings`, `browse-review` and `browse-pr-review` (their minted
/// findings), `browse-file` and `browse-pr` (their overlays), and
/// `browse-explain` with `annotations=include`.
pub const REANCHORING_READS: [&str; 9] = [
    "annotation",
    "browse-annotations",
    "browse-explain",
    "browse-file",
    "browse-findings",
    "browse-pr",
    "browse-pr-review",
    "browse-review",
    "finding",
];

/// The datatype every scalar input in this crate declares.
///
/// Paths, face labels, enum-valued switches and annotation slugs are all
/// strings on the wire and strings in the value — there is no narrower XSD
/// datatype that is TRUE of them. The two exceptions declare their own: a pull
/// request number is `xsd:integer`, and an annotation's `target` is the
/// `ik:File` entity it names.
pub(crate) const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";

pub(crate) type Roots = Arc<BTreeMap<String, PathBuf>>;

/// Mount the browse module over `roots` — `(name, directory)` pairs.
///
/// Binds `urn:repo:{repo}:tree[:{path}]`, `urn:repo:{repo}:file:{path}`, and
/// `urn:repo:{repo}:state`, where `{repo}` only ever matches a configured root
/// name (anything else is a resolution miss, not an error). Roots need not be
/// git repositories: `state` reports "not a git repository" while `tree` and
/// `file` work unchanged.
///
/// # Panics
///
/// Fails loud at mount time on a misconfiguration: an empty root name, a name
/// containing `:` or `/` (it must embed cleanly in the URN grammar), or a
/// duplicate name.
pub fn space(roots: impl IntoIterator<Item = (String, PathBuf)>) -> EndpointSpace {
    Mount::new(roots).space()
}

/// [`space`] plus the S2 **annotation** family over a host-injected Oxigraph
/// store — no LLM anywhere: `urn:iki:annotation:{id}` (Sink creates/updates,
/// Source reads with drift re-anchoring, Delete removes) and
/// `urn:repo:{repo}:annotations[:{path}]` (the per-target listing), and the
/// file HTML face gains its annotations panel. [`space_with_explain`] includes
/// this family too, over the SAME store as the explanation archive.
pub fn space_with_annotations(
    roots: impl IntoIterator<Item = (String, PathBuf)>,
    store: Arc<Store>,
) -> EndpointSpace {
    Mount::new(roots).annotations(store).space()
}

/// [`space`] plus the S1 **explanation** family: `urn:repo:{repo}:explain[:{path}]`
/// (LLM-derived orientation, archived per content version in the injected
/// Oxigraph store) and `urn:repo:{repo}:explain-versions[:{path}]` (what the
/// archive holds for a path). See [`ExplainConfig`] for the knobs: providers,
/// token ceilings, model labels, and the ignore policy (which also governs the
/// directory hashes the archive keys on). The S2 **annotation** family rides
/// along over the same shared store ([`space_with_annotations`] gets it
/// without the LLM machinery).
pub fn space_with_explain(
    roots: impl IntoIterator<Item = (String, PathBuf)>,
    config: ExplainConfig,
) -> EndpointSpace {
    Mount::new(roots).explain(config).space()
}

/// A browse mount under construction — the seam that carries what the module
/// needs from the HOST rather than from a request.
///
/// The three `space*` functions are this builder with one knob set, kept because
/// they are what every existing host calls. Reach for the builder when a mount
/// needs a combination they do not spell — today that means [`Mount::app`],
/// which no positional constructor could take without changing three
/// signatures at once.
///
/// ```no_run
/// # use std::path::PathBuf;
/// let space = ikigai_browse::Mount::new([("core".to_string(), PathBuf::from("/src/core"))])
///     .app("dev-server")
///     .space();
/// ```
pub struct Mount {
    roots: Roots,
    pull_request_roots: Option<BTreeSet<String>>,
    app: Option<String>,
    config_home: ConfigHome,
    store: Option<Arc<Store>>,
    /// The HOST's writer, when it gave one ([`Mount::annotations_through`]): every browse write
    /// then commits on it instead of on a writer of browse's own (ledger #1252).
    writer: Option<SharedWriter>,
    /// The graph the mount owns, as STATED by the host. `None` is not "the
    /// default graph chosen" but "the host said nothing", which is what lets
    /// [`Mount::space_watched`] tell a real disagreement with an
    /// [`ExplainConfig::graph`] from an absence.
    graph: Option<NamedNode>,
    explain: Option<ExplainConfig>,
}

/// Where a [`Mount`]'s [`STYLE_IRI`] reads its `a11y.toml` layers from.
///
/// Private, and the arm that matters is the distinction it carries: a host that
/// has said NOTHING (read this machine's) is not the same as a host that has
/// STATED a home — including stating that there is none. A bare `Option<PathBuf>`
/// could not hold both, because `None` is a legal stated value: a process with no
/// config home is under-configured, not broken, which is
/// `ikigai_core::config::config_home`'s own contract carried up one level.
enum ConfigHome {
    /// This machine's, per `ikigai_core::config::config_home`.
    Ambient,
    /// Stated by the host. `None` states that this process has no config home.
    Stated(Option<PathBuf>),
}

impl ConfigHome {
    /// The home to layer within. For [`ConfigHome::Ambient`] this is the one
    /// ambient read, and it happens in [`Mount::space`] — a fact about the
    /// process, established where the host builds its mount, never a hidden
    /// input to a resolution.
    fn resolve(self) -> Option<PathBuf> {
        match self {
            ConfigHome::Ambient => ikigai_core::config::config_home(),
            ConfigHome::Stated(home) => home,
        }
    }
}

impl Mount {
    /// A mount over `roots` — `(name, directory)` pairs, validated as [`space`]
    /// validates them.
    pub fn new(roots: impl IntoIterator<Item = (String, PathBuf)>) -> Self {
        Mount {
            roots: build_roots(roots),
            pull_request_roots: None,
            app: None,
            config_home: ConfigHome::Ambient,
            store: None,
            writer: None,
            graph: None,
            explain: None,
        }
    }

    /// Name the roots that have a pull-request source configured by the host.
    ///
    /// By default every root is eligible. An empty iterator disables tree-page
    /// pull-request sections for all roots. Unknown names have no effect.
    /// Eligible roots show their lazy section only to viewers whose capability
    /// allows `urn:cap:exec:read:gh`. This controls presentation, not endpoint access.
    pub fn pull_request_roots(
        mut self,
        names: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.pull_request_roots = Some(names.into_iter().map(Into::into).collect());
        self
    }

    /// The **process's** name — `dev-server`, `web`, `cms-web` — which selects
    /// the `{app}.a11y.toml` layer `urn:repo:style` reads its themes and its
    /// contrast floor from.
    ///
    /// It is the host's name, not this crate's: `ikigai-browse` is a library,
    /// and the operator writing `dev-server.a11y.toml` is configuring the front
    /// end they are looking at, not a module linked into it. A host that says
    /// nothing gets the shared `a11y.toml` only, which is why this is optional
    /// rather than required — a mount that names no app is under-configured,
    /// never wrong.
    pub fn app(mut self, app: impl Into<String>) -> Self {
        self.app = Some(app.into());
        self
    }

    /// The config home [`STYLE_IRI`] layers its `a11y.toml` within — **stated by
    /// the host**, rather than read from the process environment at the moment
    /// something resolves.
    ///
    /// A mount that never calls this reads this machine's config home, which is
    /// what every host wants and what every host already got. The reason to state
    /// one is that `config_home()` reads process-global environment: a test that
    /// does not own the file it asserts against is asserting about the developer's
    /// machine, and `cargo test` shares one process across a crate's tests, so
    /// `set_var` is not an answer either. See `ikigai-core/docs/design/
    /// hermetic-endpoint-tests.md`.
    ///
    /// `Option<PathBuf>`, not a path: **`None` is a legal value, and a different
    /// statement from not calling this at all.** It says *this process has no
    /// config home* — built-in themes, the default floor, no candidate files and
    /// so no golden threads. That is the shape of a CI runner, and a mount on a
    /// machine that HAS a config home has no other way to ask for it.
    ///
    /// ★ What is held is the HOME, never a parsed config. [`STYLE_IRI`] is
    /// `.cacheable()` with a golden thread per candidate file, and the contract of
    /// that thread is that cutting it RECOMPUTES the answer; a mount that parsed
    /// its config here would serve the config the process started with forever
    /// while the watcher cut and the kernel re-resolved. `ikigai-a11y`'s
    /// `A11yHandle` holds the home for exactly this reason. The watcher itself
    /// is [`Mount::space_watched`]'s second half, over this same home.
    ///
    /// Spelled as a builder method rather than as the `*_with` constructor pair
    /// `ikigai-a11y` grew, because that dialect is for FREE FUNCTIONS that had to
    /// stay additive: [`Mount`] already is this crate's injection seam. The home
    /// lands beside [`Mount::app`] and for the same reason — it is a property of
    /// the mount, not of the process.
    pub fn config_home(mut self, home: Option<PathBuf>) -> Self {
        self.config_home = ConfigHome::Stated(home);
        self
    }

    /// Mount the S2 **annotation** family over a host-injected Oxigraph store.
    /// See [`space_with_annotations`].
    ///
    /// Browse commits its writes through `SharedWriter::over` on `store`, made at its first
    /// write and declaring the default graph and the mount's graph. Since `ikigai-store` 0.2.18
    /// that joins whatever writer the handle already has (ledger #1324): on a handle a
    /// `DurableStore` shared constructor gave out, the store's own writer; on a handle the
    /// host opened itself, the first `over` anyone made on it. So it commits on the handle's
    /// one thread under its one lock either way.
    ///
    /// ⚠ Two things it cannot do, and [`Mount::annotations_through`] can:
    /// - **A joining writer is narrowed to the FIRST writer's declaration.** If the host made
    ///   an `over` on this handle declaring fewer graphs than the mount writes, every browse
    ///   write to the rest is refused (the refusal says so). Make the widest writer first, or
    ///   give the mount the host's writer.
    /// - **The store recognizes the `Arc`, not the dataset.** Pass the very `Arc` the host's
    ///   writers were made on: a `Store` clone re-wrapped in a new `Arc` is a handle nobody
    ///   recorded, and browse's writer on it is a second thread beside the host's, which on
    ///   RocksDB can leave a browse record half written (`tests/host_writer.rs`).
    pub fn annotations(mut self, store: Arc<Store>) -> Self {
        self.store = Some(store);
        self.writer = None;
        self
    }

    /// Mount the S2 **annotation** family over the store `writer` writes, committing every
    /// browse write THROUGH that writer: the host's, from `DurableStore::shared_writer`
    /// (ledger #1252).
    ///
    /// # Why
    ///
    /// A store opened with `DurableStore::open_shared_declaring` (or `open_shared`) commits
    /// its own writes (`urn:iki:store:update`, `graph-update`, `load`) on ONE writer thread
    /// under ONE write lock. On RocksDB nothing else excludes two writers: a transaction reads
    /// a snapshot and commits a batch, so a door's read-modify-write can commit over a browse
    /// record written in between and leave half of it (`tests/host_writer.rs` reproduces
    /// exactly that with a second writer). Through the host's writer, browse's write waits its
    /// turn instead. It is also the thread that keeps RocksDB's skiplists healthy (ledger
    /// #1131): every write to the store, browse's included, advances one generator.
    ///
    /// Since `ikigai-store` 0.2.18 [`Mount::annotations`] on the same handle joins that writer
    /// too (ledger #1324), so the difference is no longer the thread. It is that the host's
    /// writer is CHECKED here, and its declaration is the ceiling browse is held to.
    ///
    /// # Browse writes only its own graphs
    ///
    /// The host's declaration may name more graphs than browse's. Browse does not write
    /// through the writer as given: it makes `SharedWriter::over` on the writer's handle
    /// (`SharedWriter::store`), declaring only the default graph and the mount's graph, which
    /// joins the host's writer and refuses every other graph (ledger #1324). A quad browse
    /// built for a neighbor's graph is refused at the store in a release build too.
    ///
    /// # What is checked when the space is built
    ///
    /// The writer carries the host's `SharerWrites` declaration, the promise that lets the
    /// store cache scoped reads of every graph its sharer does not write. Browse's graph
    /// ([`Mount::graph`], the default graph if unstated) must be one the declaration names,
    /// or every browse write would be refused at the store, record by record, long after
    /// startup. So [`Mount::space`] refuses it at once, naming both. A declaration naming
    /// MORE graphs than browse's is accepted (it covers everything that writes through the
    /// host's handle, and a wider one costs only cacheability), and a writer from
    /// `open_shared` declares nothing and refuses nothing.
    ///
    /// The same store may ride in an [`ExplainConfig`] too: it must be the writer's
    /// (the same `Arc`, as [`SharedWriter::store`] returns it), or the space refuses that
    /// as well.
    ///
    /// ```
    /// use ikigai_browse::Mount;
    /// use ikigai_store::{DurableStore, SharerWrites};
    /// use oxigraph::model::NamedNode;
    ///
    /// let browse = "urn:iki:browse:graph:default";
    /// // The host declares where browse writes, once, where it opens the store
    /// // (`open_shared_declaring` on disk; in memory here).
    /// let (store, _handle) = DurableStore::in_memory_shared_declaring(
    ///     SharerWrites::only_the_default_graph().and_named_graph(browse),
    /// )?;
    /// let writer = store.shared_writer().expect("a shared store has a writer");
    /// let root = std::env::temp_dir();
    ///
    /// // Browse's graph is one the writer may write: the space is built, and every browse
    /// // write commits on the store's own writer thread.
    /// let _space = Mount::new([("demo".to_string(), root.clone())])
    ///     .annotations_through(writer.clone())
    ///     .graph(NamedNode::new(browse)?)
    ///     .space();
    ///
    /// // A graph the declaration does not name is refused when the space is built, and
    /// // the refusal names both sides.
    /// let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
    ///     Mount::new([("demo".to_string(), root)])
    ///         .annotations_through(writer)
    ///         .graph(NamedNode::new("urn:iki:browse:graph:elsewhere").unwrap())
    ///         .space()
    /// }))
    /// .err()
    /// .expect("an undeclared graph was accepted");
    /// let message = refused.downcast_ref::<String>().unwrap();
    /// assert!(message.contains("this mount writes graph <urn:iki:browse:graph:elsewhere>"));
    /// assert!(message.contains(
    ///     "the host's writer declares the default graph and <urn:iki:browse:graph:default>"
    /// ));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn annotations_through(mut self, writer: SharedWriter) -> Self {
        self.store = Some(Arc::clone(writer.store()));
        self.writer = Some(writer);
        self
    }

    /// The **graph** every quad this mount stores is written to and read back
    /// from — annotations, the explanation archive, the review passes.
    ///
    /// A mount that never calls this uses the store's **default graph**, which
    /// is exactly what every host had before 0.4.0, byte for byte. Calling it
    /// is how a host puts browse's data inside a tenancy boundary: the default
    /// graph has no IRI, so no `urn:cap:store:{read,write}:graph:<iri>` token
    /// can name it and no graph-scoped query can see it — browse data in the
    /// default graph sits OUTSIDE the per-graph capability boundary entirely.
    ///
    /// ★ **Opting in is not free, and the cost is not in this crate.** A host
    /// that shares one dataset between browse and a graph-scoped store may be
    /// relying on browse being invisible to scoped reads in order to call them
    /// cacheable (`ikigai-gonk`'s `freshness` module does exactly this, and
    /// measures ~1000× on the ledger's hot read). Naming a graph here makes
    /// browse's writes visible to a scoped read of that graph, so that
    /// freshness argument no longer holds for it and the host must redo it —
    /// by declaring the browse-graph reads uncacheable, or by cutting their
    /// threads on a browse write. This crate cannot make that choice for a
    /// host, so it makes it **stated**: nothing changes until someone calls
    /// this.
    ///
    /// Reads move with writes. Before 0.4.0 the reads passed no graph at all,
    /// which in `quads_for_pattern` means *every graph in the store*; a knob
    /// that moved only the writes would have left browse writing into its own
    /// graph and still answering out of anyone else's. See [`crate::migrate`]
    /// for moving an existing store's quads into the graph named here.
    ///
    /// ★ Name the graph here OR on [`ExplainConfig::graph`], not both: two
    /// knobs that must agree are one more thing to keep in step, and a
    /// disagreement panics when the space is built. [`Mount::graph_name`] reads
    /// back the graph the mount resolved, whichever way it was stated.
    pub fn graph(mut self, graph: NamedNode) -> Self {
        self.graph = Some(graph);
        self
    }

    /// The graph this mount WILL write and read: browse's answer, from the one function
    /// [`Mount::space`] resolves it with, so a host can derive a promise from what browse
    /// does rather than from what the host told it (ledger #377).
    ///
    /// The default graph when neither [`Mount::graph`] nor [`ExplainConfig::graph`] named
    /// one; otherwise the graph named. ★ A host that states a graph should state it in
    /// exactly ONE of those two places. Both is legal while they agree, but it is two
    /// knobs to keep in step, and a disagreement panics here and in [`Mount::space`].
    ///
    /// ```
    /// use ikigai_browse::{ExplainConfig, Mount};
    /// use oxigraph::model::{GraphName, NamedNode};
    /// use oxigraph::store::Store;
    /// use std::sync::Arc;
    ///
    /// let roots = || [("demo".to_string(), std::env::temp_dir())];
    /// let store = Arc::new(Store::new()?);
    /// // Nothing named: browse writes the store's default graph.
    /// let plain = Mount::new(roots()).annotations(Arc::clone(&store));
    /// assert_eq!(plain.graph_name(), GraphName::DefaultGraph);
    ///
    /// // Named on the explain config alone: that is the graph the mount uses.
    /// let browse = NamedNode::new("urn:iki:browse:graph:default")?;
    /// let named = Mount::new(roots())
    ///     .explain(ExplainConfig::new(Arc::clone(&store)).graph(browse.clone()));
    /// assert_eq!(named.graph_name(), GraphName::NamedNode(browse));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Panics
    ///
    /// When [`Mount::graph`] and [`ExplainConfig::graph`] name different graphs, as
    /// [`Mount::space`] does.
    pub fn graph_name(&self) -> GraphName {
        graph_name(
            self.graph.clone(),
            self.explain.as_ref().and_then(|c| c.graph.clone()),
            "Mount",
        )
    }

    /// Mount the S1 **explanation** family (and the S4 review pass, and the
    /// derived pull-request layers) — the store rides in the config. See
    /// [`space_with_explain`].
    pub fn explain(mut self, config: ExplainConfig) -> Self {
        self.store = Some(Arc::clone(config.archive.store()));
        self.explain = Some(config);
        self
    }

    /// Build the space.
    ///
    /// [`space_watched`](Self::space_watched) with the watch dropped: the same
    /// space, the same threads declared on [`STYLE_IRI`], and nothing cutting
    /// them — an `a11y.toml` edit lands at the next restart. Legal, and what
    /// every host did before 0.3.2; a host that wants the edit to land calls the
    /// other one.
    pub fn space(self) -> EndpointSpace {
        self.space_watched().0
    }

    /// Build the space **and** hand back what keeps [`STYLE_IRI`] fresh.
    ///
    /// The stylesheet is `.cacheable()` with a golden thread per candidate
    /// `a11y.toml` layer, and a declared thread is a promise that something cuts
    /// it. The [`StyleWatch`] is that something, not yet started: a host starts
    /// it once its kernel exists, and from then on an edited or newly created
    /// layer file cuts exactly the threads the sheet declared — by name, with the
    /// kernel neither restarted nor rebuilt.
    ///
    /// ```no_run
    /// # use std::path::PathBuf;
    /// # use std::sync::Arc;
    /// use ikigai_core::Kernel;
    /// let (space, style) =
    ///     ikigai_browse::Mount::new([("core".to_string(), PathBuf::from("/src/core"))])
    ///         .app("dev-server")
    ///         .space_watched();
    /// let kernel = Arc::new(Kernel::new(Arc::new(space)));
    /// if let Err(e) = style.spawn(Arc::clone(&kernel)) {
    ///     // Not fatal — the sheet still serves — but the one symptom (an edit
    ///     // that does not land) is silent, so say it once at startup.
    ///     eprintln!("urn:repo:style will not follow a11y.toml edits: {e}");
    /// }
    /// ```
    ///
    /// The two halves come from ONE resolution of the config home, which is why
    /// they are returned together rather than the watch being built from the
    /// environment a second time: a watch over a different directory than the
    /// endpoint reads would cut threads nothing declared.
    pub fn space_watched(self) -> (EndpointSpace, StyleWatch) {
        // ONE resolution, and the same one `graph_name` answers a host with: what browse
        // reports is what it does (ledger #377).
        let graph = self.graph_name();
        let Mount {
            roots,
            pull_request_roots,
            app,
            config_home,
            store,
            writer,
            graph: _,
            explain,
        } = self;
        // The ambient read, if there is one, happens HERE — once, in the host's
        // own mount call — and everything below it takes a stated home.
        let home = config_home.resolve();
        let style = StyleWatch::new(home.clone(), app.clone());
        let app = app.as_deref();
        let home = home.as_deref();
        let Some(mut config) = explain else {
            let ignore = Arc::new(hash::default_ignore());
            let archive = store.map(|store| Arc::new(archive_for(store, writer, graph.clone())));
            let space = base_space(
                &roots,
                &ignore,
                archive.as_ref(),
                None,
                app,
                home,
                pull_request_roots,
            );
            let space = match archive {
                Some(archive) => {
                    finding::bind(annotate::bind(space, &roots, &archive), &roots, &archive)
                }
                None => space,
            };
            return (space, style);
        };
        let ignore = Arc::new(config.ignore.clone());
        // ONE archive for the whole mount: the annotation family, the
        // explanation archive, the review passes and the pull-request layers
        // have always shared one store, and now share one graph within it.
        // Rebuilding it here (rather than trusting the config's) is what makes
        // `Mount::graph` and `ExplainConfig::graph` a single decision with one
        // answer instead of two knobs that can drift apart unnoticed.
        let archive = Arc::new(archive_for(
            Arc::clone(config.archive.store()),
            writer,
            graph,
        ));
        config.archive = Arc::clone(&archive);
        let shared = Arc::new(config.clone());
        let space = base_space(
            &roots,
            &ignore,
            Some(&archive),
            Some(&shared),
            app,
            home,
            pull_request_roots,
        );
        let space = explain::bind(space, &roots, config);
        // The S4 review pass (machine-minted annotations) rides with the
        // explanation family: it needs the same LLM seam and the same store.
        let space = review::bind(space, &roots, &shared);
        // The judge rides with the review pass it serves: the same LLM seam,
        // the same archive (its verdicts hang off the findings).
        let space = judge::bind(space, &roots, &shared);
        // So do the pull-request derived layers (pr:{n}:explain / pr:{n}:review).
        let space = pr::bind_explain(space, &roots, &shared);
        // The pending-finding family rides with the annotation family: one
        // store, one drift pass, and the promotion that is the only door
        // between them (ledger #444).
        let space = annotate::bind(space, &roots, &archive);
        (finding::bind(space, &roots, &archive), style)
    }
}

/// The one graph a mount owns, from the two places a host can state it.
///
/// `None` from both is the default graph — today's behaviour, and the reason
/// this is `Option<NamedNode>` rather than `GraphName` all the way down: a
/// `GraphName::DefaultGraph` sitting in the config would be indistinguishable
/// from a host that never spoke, and the disagreement below could not be seen.
///
/// # Panics
///
/// When [`Mount::graph`] and [`ExplainConfig::graph`] name DIFFERENT graphs.
/// Fails loud at mount time, like a bad root name: a mount where the two
/// disagree has no correct reading — silently preferring either one would put
/// half a host's data somewhere it did not ask for, and only a store audit
/// would ever say so.
fn graph_name(mount: Option<NamedNode>, config: Option<NamedNode>, who: &str) -> GraphName {
    match (mount, config) {
        (Some(a), Some(b)) if a != b => panic!(
            "browse: {who}::graph(<{a}>) and ExplainConfig::graph(<{b}>) name different graphs; \
             a mount stores its annotations, explanations and review passes in ONE graph"
        ),
        (Some(a), _) => GraphName::NamedNode(a),
        (None, Some(b)) => GraphName::NamedNode(b),
        (None, None) => GraphName::DefaultGraph,
    }
}

/// The one archive a mount writes through: over the host's writer when it gave one
/// ([`Mount::annotations_through`]), else over a writer of browse's own.
///
/// # Panics
///
/// When the host's writer is over a different store than `store` (an [`ExplainConfig`] built
/// on another handle), or its declaration does not let it write `graph`. Fails loud at mount
/// time, like a bad root name or two graphs: either way every browse write would go wrong
/// later, one request at a time.
fn archive_for(store: Arc<Store>, writer: Option<SharedWriter>, graph: GraphName) -> Archive {
    let Some(writer) = writer else {
        return Archive::new(store, graph);
    };
    assert!(
        Arc::ptr_eq(writer.store(), &store),
        "browse: Mount::annotations_through's writer and ExplainConfig::new's store are two \
         different store handles; a mount writes ONE store, so build the ExplainConfig on \
         the writer's own (`SharedWriter::store`)"
    );
    Archive::through(writer, graph).unwrap_or_else(|refused| panic!("{refused}"))
}

fn build_roots(roots: impl IntoIterator<Item = (String, PathBuf)>) -> Roots {
    let mut map = BTreeMap::new();
    for (name, dir) in roots {
        // No `:`/`/` (the name must embed cleanly in the URN grammar) and no
        // `{`/`}` (it is spliced literally into per-root URI templates).
        assert!(
            !name.is_empty() && !name.contains([':', '/', '{', '}']),
            "browse: root name `{name}` must be non-empty and contain no `:`, `/`, `{{`, or `}}`"
        );
        assert!(
            map.insert(name.clone(), dir).is_none(),
            "browse: duplicate root name `{name}`"
        );
    }
    Arc::new(map)
}

/// The families S0 shipped plus the S1 content-hash oracle, over shared roots.
/// `store` (present when the host mounted the annotation/explanation store)
/// lets the file HTML face render its annotations overlay; `explain` (the
/// explanation family is mounted) lets the tree and file HTML faces render
/// their explain affordances — on a plain mount the link would dangle (no
/// bound grammar answers it), so it is simply not rendered. The config itself
/// rides along for the PR page, which says inline what its explain button
/// will cost (it already holds the head commit that keys the archive).
fn base_space(
    roots: &Roots,
    ignore: &Arc<BTreeSet<String>>,
    archive: Option<&Arc<Archive>>,
    config: Option<&Arc<ExplainConfig>>,
    app: Option<&str>,
    home: Option<&Path>,
    pull_request_roots: Option<BTreeSet<String>>,
) -> EndpointSpace {
    let explain = config.is_some();
    let tree: Arc<dyn Endpoint> = Arc::new(tree_endpoint(roots, explain, pull_request_roots));
    let file: Arc<dyn Endpoint> = Arc::new(file_endpoint(roots, archive, explain));
    let state: Arc<dyn Endpoint> = Arc::new(state_endpoint(roots));
    let hash: Arc<dyn Endpoint> = Arc::new(hash::hash_endpoint(roots, ignore));
    let space = EndpointSpace::new();
    let space = bind_family(space, roots, tree, Some("tree"), Some("tree:{path}"));
    let space = bind_family(space, roots, file, None, Some("file:{path}"));
    let space = bind_family(space, roots, state, Some("state"), None);
    let space = bind_family(space, roots, hash, Some("hash"), Some("hash:{path}"));
    // The theme stylesheet: one concrete row shared by all roots.
    let space = space.bind(StyleRow, style_endpoint(app, home));
    // Its sibling, the LAYOUT sheet for the `browse-*` classes the faces emit
    // — the same shape, and a build constant rather than a derived one.
    let space = space.bind(layout::LayoutRow, layout::layout_endpoint());
    // The pull-request pages ride with every variant: they need no store and
    // no LLM — only ikigai-repo's pr facades resolved through the kernel at
    // runtime (unmounted facades answer a typed NotFound, not a panic).
    pr::bind_pages(space, roots, archive, config)
}

// --- grammar ----------------------------------------------------------------

/// One manifold row for one configured root: a concrete IRI
/// (`urn:repo:{name}:tree`) or a URI template whose `{repo}` is already fixed
/// (`urn:repo:{name}:tree:{path}`). `pattern()` IS the row the manifold
/// advertises, so a concrete row resolves directly and a templated row
/// survives the catalog's **probe-expansion** (core expands each `{var}` with
/// a placeholder and the expansion must match the grammar that owns the row —
/// see `ikigai-core`'s `describe_entry`). The earlier `{repo}`-templated
/// grammar could not: no placeholder names a configured root, so every browse
/// row was invisible to every manifold. The root name is injected as the
/// `repo` binding either way, so endpoints keep reading `bindings["repo"]`,
/// and an unconfigured repo stays a clean resolution MISS — no bound grammar
/// mentions it at all.
pub(crate) struct RootRow {
    repo: String,
    matcher: RowMatcher,
}

enum RowMatcher {
    Exact(String),
    Template(UriTemplate),
}

impl RootRow {
    fn exact(repo: &str, iri: String) -> Self {
        RootRow {
            repo: repo.to_string(),
            matcher: RowMatcher::Exact(iri),
        }
    }

    fn template(repo: &str, template: &str) -> Self {
        RootRow {
            repo: repo.to_string(),
            matcher: RowMatcher::Template(
                UriTemplate::parse(template).expect("browse templates are valid"),
            ),
        }
    }
}

impl Grammar for RootRow {
    fn match_iri(&self, iri: &Iri) -> Option<Bindings> {
        let mut bindings = match &self.matcher {
            RowMatcher::Exact(exact) => (iri.as_str() == exact).then(Bindings::new)?,
            RowMatcher::Template(template) => template.match_iri(iri)?,
        };
        bindings.insert("repo", self.repo.as_str());
        Some(bindings)
    }

    fn pattern(&self) -> String {
        match &self.matcher {
            RowMatcher::Exact(exact) => exact.clone(),
            RowMatcher::Template(template) => template.source().to_string(),
        }
    }
}

/// Bind one resource family for every configured root, all rows sharing one
/// endpoint: per root, the concrete row (`urn:repo:{name}:{concrete}`) and/or
/// the templated row (`urn:repo:{name}:{templated}`). Roots are known at bind
/// time, so the space's `entries()` enumerates exactly the repos an agent can
/// browse — the manifold advertises per-root rows instead of a `{repo}`
/// template no probe can satisfy, and the old `[:...]` display sugar becomes
/// its real concrete + templated pair.
pub(crate) fn bind_family(
    mut space: EndpointSpace,
    roots: &Roots,
    endpoint: Arc<dyn Endpoint>,
    concrete: Option<&str>,
    templated: Option<&str>,
) -> EndpointSpace {
    for name in roots.keys() {
        if let Some(suffix) = concrete {
            space = space.bind_arc(
                RootRow::exact(name, format!("urn:repo:{name}:{suffix}")),
                Arc::clone(&endpoint),
            );
        }
        if let Some(suffix) = templated {
            space = space.bind_arc(
                RootRow::template(name, &format!("urn:repo:{name}:{suffix}")),
                Arc::clone(&endpoint),
            );
        }
    }
    space
}

// --- shared helpers ---------------------------------------------------------

/// The repo binding and its configured root directory. The grammar only
/// matches configured roots, so the lookup failing means a caller reached the
/// endpoint outside resolution — still answered honestly.
pub(crate) fn repo_root<'a>(
    inv: &'a Invocation<'_>,
    roots: &'a BTreeMap<String, PathBuf>,
) -> Result<(&'a str, &'a Path)> {
    let repo = inv
        .bindings
        .get("repo")
        .ok_or_else(|| Error::MissingArgument("repo".to_string()))?;
    let root = roots
        .get(repo)
        .ok_or_else(|| Error::NotFound(format!("browse: `{repo}` is not a configured root")))?;
    Ok((repo, root))
}

/// The per-root capability check (the declared wildcard's enforcement): the
/// capability must grant this root (`urn:cap:browse:read:{repo}`) or all roots
/// (the literal wildcard); root capability passes via [`Capability::allows`].
pub(crate) fn granted(inv: &Invocation<'_>, repo: &str) -> Result<()> {
    let scope = format!("{CAP_PREFIX}{repo}");
    if inv.capability.allows(&scope) || inv.capability.allows(CAP_WILDCARD) {
        return Ok(());
    }
    // Typed `Denied` — a permanent authority failure the trace, manifold, and
    // wire recognize as a 403-equivalent without sniffing message text.
    Err(Error::Denied(
        format!("browse: capability does not grant `{scope}`").into(),
    ))
}

/// The decoded `path` binding, or `""` (the root) when the grammar captured
/// none. IRIs carry percent-encoded paths (a space is not IRI-legal), so the
/// binding is decoded before it touches the filesystem.
pub(crate) fn path_binding(inv: &Invocation<'_>) -> Result<String> {
    match inv.bindings.get("path") {
        Some(path) => iri_decode(path),
        None => Ok(String::new()),
    }
}

/// The lexical half of the jail, shared by [`resolve`] and the path-scoped PR
/// listing (which scopes HISTORY — a deleted directory's past is still real,
/// so the path is never canonicalized there): `..` and absolute segments are
/// rejected outright.
pub(crate) fn lexical_jail(rel: &str) -> Result<()> {
    for component in Path::new(rel).components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir => {
                return Err(bad_path("parent-directory (`..`) segments are not allowed"));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(bad_path("absolute paths are not allowed"));
            }
        }
    }
    Ok(())
}

/// Resolve a root-relative path to a canonical path within the root — **the
/// jail** ([`checkout::Jailed::resolve`], where it lives beside every read it
/// guards).
pub(crate) fn resolve(root: &Path, rel: &str) -> Result<checkout::Jailed> {
    checkout::Jailed::resolve(root, rel)
}

/// The name of git's own directory (or, in a submodule or linked worktree, the
/// FILE naming it). Compared ASCII case-insensitively, because on a
/// case-insensitive volume `.GIT` opens `.git`; on a case-sensitive one a
/// directory really named `.GIT` is refused too, which costs nothing real.
const GIT_DIR: &str = ".git";

/// Is this one entry name git's directory? The listing's half of the rule.
pub(crate) fn is_git_dir_name(name: &std::ffi::OsStr) -> bool {
    name.as_encoded_bytes()
        .eq_ignore_ascii_case(GIT_DIR.as_bytes())
}

/// Does any component of a root-relative path name git's directory? The
/// resolver's half of the rule, which [`is_git_dir_name`] mirrors per entry.
fn names_git_dir(rel: &Path) -> bool {
    rel.components()
        .any(|c| matches!(c, Component::Normal(name) if is_git_dir_name(name)))
}

/// A `.git` path is ABSENT from the browsed space, not forbidden to this
/// caller: no capability reaches it, the root's included, so it is a
/// `NotFound` (the tree never lists it either) rather than a `Denied`, which
/// would say a different grant could open it.
fn git_dir_refusal(rel: &str) -> Error {
    Error::NotFound(format!(
        "browse: `{rel}` is not served — nothing under a `.git` directory is browsable \
         (it can carry credentials)"
    ))
}

fn bad_path(detail: &str) -> Error {
    Error::InvalidArgument {
        name: "path".to_string(),
        detail: detail.to_string(),
    }
}

pub(crate) fn repr(media: &str, body: String) -> Representation {
    Representation::new(ReprType::new(media), body.into_bytes())
}

pub(crate) fn repr_utf8(media: &str, body: String) -> Representation {
    Representation::new(
        ReprType::new(media).with_param("charset", "utf-8"),
        body.into_bytes(),
    )
}

/// The `annotations` arg shared by the file and explain faces: `include` (the
/// S2-recommended spelling) or `true` folds the target's annotations into the
/// response; `false` (the default) leaves it untouched. Anything else is a
/// typed argument error — the manifold declares exactly these values.
pub(crate) fn include_annotations(inv: &Invocation<'_>) -> Result<bool> {
    match inv.optional_str("annotations")?.unwrap_or("false") {
        "include" | "true" => Ok(true),
        "" | "false" => Ok(false),
        other => Err(Error::InvalidArgument {
            name: "annotations".to_string(),
            detail: format!("`{other}` is not a recognized value (include, true, or false)"),
        }),
    }
}

/// The `proposals` arg of the file face: a comma-separated list of severity
/// words, each validated against the finding contract's closed set
/// (`finding::is_severity` — the one place the words live). Absent or empty
/// draws nothing, which is the default: every consumer that does not ask
/// gets the page it always got. Order is kept and duplicates dropped, so the
/// panel names the words as the caller wrote them.
///
/// ★ The caller does not know the words either. gonk passes the complement of
/// its serious set, read from the finding Sink's `one_of` — so this face
/// accepts ANY subset the contract declares rather than a spelling of its own.
pub(crate) fn proposal_severities(inv: &Invocation<'_>) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for word in inv
        .optional_str("proposals")?
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|w| !w.is_empty())
    {
        if !finding::is_severity(word) {
            return Err(Error::InvalidArgument {
                name: "proposals".to_string(),
                detail: format!(
                    "`{word}` is not a severity — a comma-separated list of: {}",
                    finding::SEVERITIES.join(", ")
                ),
            });
        }
        if !out.iter().any(|w| w == word) {
            out.push(word.to_string());
        }
    }
    Ok(out)
}

/// Percent-encode a root-relative path for embedding in a `urn:repo:…` IRI.
/// `/` and the URN-safe punctuation stay literal; everything else (spaces,
/// `%`, non-ASCII) is encoded so the emitted IRI is RFC 3987-valid and the
/// encode/decode pair round-trips any UTF-8 filename.
///
/// Public so a host builds a browse IRI the way browse does instead of
/// mirroring the encoder (ledger #252): a host that names a golden thread per
/// file, or posts to `urn:repo:{repo}:review:{path}`, needs these exact bytes.
///
/// ★ **This is the shared home of this rule; there is no other copy to call.**
/// The rule is RFC 3986's `pchar` plus `/`, over UTF-8 bytes: a whole relative
/// PATH, kept readable. Neither shared encoder implements it (checked for
/// ledger #1813): `ikigai_fn::html::url_segment` encodes ONE segment, so `/`
/// and the sub-delims become escapes, and `ikigai_core::encode_name` spells a
/// NAME, so it keeps non-ASCII raw. Both differences are pinned below. A host
/// that needs a browse path in an IRI calls this; it does not copy it.
///
/// ```
/// use ikigai_browse::{iri_decode, iri_encode};
///
/// assert_eq!(iri_encode("src/lib.rs"), "src/lib.rs");
/// assert_eq!(iri_encode("docs/a b%.md"), "docs/a%20b%25.md");
/// assert_eq!(iri_encode("ü.txt"), "%C3%BC.txt");
/// assert_eq!(iri_decode(&iri_encode("docs/a b%ü.md")).unwrap(), "docs/a b%ü.md");
///
/// // Not `url_segment`: a path keeps its `/` and its sub-delims literal.
/// assert_eq!(iri_encode("a/b+c.rs"), "a/b+c.rs");
/// assert_eq!(ikigai_fn::html::url_segment("a/b+c.rs"), "a%2Fb%2Bc.rs");
/// // Not `encode_name`: non-ASCII is encoded, so the IRI is plain ASCII.
/// assert_eq!(ikigai_core::encode_name("ü.txt"), "ü.txt");
/// ```
pub fn iri_encode(path: &str) -> String {
    const SAFE: &[u8] = b"-._~/!$&'()*+,;=:@";
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || SAFE.contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Percent-decode a `{path}` binding: the inverse of [`iri_encode`].
/// Malformed escapes pass through literally; the decoded bytes must be UTF-8,
/// or it is refused as an invalid `path`.
///
/// ```
/// use ikigai_browse::iri_decode;
///
/// assert_eq!(iri_decode("docs/a%20b.md").unwrap(), "docs/a b.md");
/// assert_eq!(iri_decode("100%").unwrap(), "100%");
/// assert!(iri_decode("%FF").is_err());
/// ```
pub fn iri_decode(s: &str) -> Result<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], bytes.get(i + 1), bytes.get(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                let hex = |b: u8| (b as char).to_digit(16);
                if let (Some(hi), Some(lo)) = (hex(*hi), hex(*lo)) {
                    out.push((hi * 16 + lo) as u8);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            (byte, _, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| Error::InvalidArgument {
        name: "path".to_string(),
        detail: "not valid UTF-8 after percent-decoding".to_string(),
    })
}

/// A Turtle string literal (quote-and-escape). A `"…"` literal may not hold
/// a raw `"`, `\`, line feed or carriage return, so each is ESCAPED, never
/// dropped: every Turtle face must state the stored value, and CRLF text is
/// a stored value like any other (ledger #736).
pub(crate) fn ttl_str(s: &str) -> String {
    format!(
        "\"{}\"",
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\r', "\\r")
            .replace('\n', "\\n")
    )
}

/// The tree IRI browse serves for a configured root (`repo`) and a
/// root-relative directory path (`""` = the root), encoded by [`iri_encode`].
///
/// ```
/// use ikigai_browse::tree_iri;
///
/// assert_eq!(tree_iri("core", ""), "urn:repo:core:tree");
/// assert_eq!(tree_iri("core", "src/a b"), "urn:repo:core:tree:src/a%20b");
/// ```
pub fn tree_iri(repo: &str, rel: &str) -> String {
    if rel.is_empty() {
        format!("urn:repo:{repo}:tree")
    } else {
        format!("urn:repo:{repo}:tree:{}", iri_encode(rel))
    }
}

/// The file IRI browse serves for a configured root (`repo`) and a
/// root-relative file path, encoded by [`iri_encode`]: the name a host maps a
/// changed path to when it cuts a per-file golden thread rather than a
/// per-root one (ledger #252).
///
/// ```
/// use ikigai_browse::file_iri;
///
/// assert_eq!(file_iri("core", "src/lib.rs"), "urn:repo:core:file:src/lib.rs");
/// assert_eq!(file_iri("core", "notes/día 1.md"), "urn:repo:core:file:notes/d%C3%ADa%201.md");
/// ```
pub fn file_iri(repo: &str, rel: &str) -> String {
    format!("urn:repo:{repo}:file:{}", iri_encode(rel))
}

// --- directory listing ------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    // Only the Unix jail constructs these entries; other platforms refuse listings.
    #[cfg_attr(not(unix), allow(dead_code))]
    Dir,
    #[cfg_attr(not(unix), allow(dead_code))]
    File,
    Link,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Dir => "dir",
            Kind::File => "file",
            Kind::Link => "link",
        }
    }
}

pub(crate) struct Entry {
    name: String,
    kind: Kind,
    /// Byte size — files only (a directory's disk size is not its meaning).
    size: Option<u64>,
    /// A link whose target is a directory inside the root, so the tree door
    /// (not the file door) serves it. Set by the tree face, which resolves
    /// every link it lists ([`tree_endpoint`]); `false` everywhere else.
    to_dir: bool,
}

// --- tree endpoint ----------------------------------------------------------

fn tree_endpoint(
    roots: &Roots,
    explain: bool,
    pull_request_roots: Option<BTreeSet<String>>,
) -> FnEndpoint {
    let held = Arc::clone(roots);
    FnEndpoint::new("browse-tree", move |inv: &Invocation<'_>| {
        let (repo, root) = repo_root(inv, &held)?;
        granted(inv, repo)?;
        let rel = path_binding(inv)?;
        let dir = resolve(root, &rel)?;
        if !dir.is_dir() {
            return Err(Error::NotFound(format!(
                "browse: `{rel}` is not a directory ({} serves its content)",
                file_iri(repo, &rel)
            )));
        }
        let mut entries = dir.list()?;
        // The enumerator never outruns the resolver: a link is listed iff
        // [`resolve`] serves its path, judged by resolve itself so the two
        // cannot drift. That drops a link into `.git` (ledger #1126) and an
        // escaping, dangling or looping one (ledger #1130) — nothing a caller
        // can hold opens those, so they are absent, as `.git` is — and marks a
        // link to an in-root directory, which the tree door serves and the
        // file door refuses.
        entries.retain_mut(|e| {
            if e.kind != Kind::Link {
                return true;
            }
            match resolve(root, &child_rel(&rel, &e.name)) {
                Ok(target) => {
                    e.to_dir = target.is_dir();
                    true
                }
                Err(_) => false,
            }
        });
        match inv.optional_str("as")?.unwrap_or("text/plain") {
            t if t.starts_with("text/turtle") => {
                Ok(repr("text/turtle", tree_turtle(repo, &rel, &entries)))
            }
            t if t.starts_with("text/html") => Ok(repr_utf8(
                "text/html",
                tree_html(
                    repo,
                    &rel,
                    &entries,
                    explain,
                    inv.capability.allows("urn:cap:exec:read:gh")
                        && pull_request_roots
                            .as_ref()
                            .is_none_or(|names| names.contains(repo)),
                ),
            )),
            _ => Ok(repr_utf8("text/plain", tree_text(&entries))),
        }
    })
    .with_description(tree_description(explain))
}

/// A root-relative child path (`""` is the root).
fn child_rel(rel: &str, name: &str) -> String {
    if rel.is_empty() {
        name.to_string()
    } else {
        format!("{}/{name}", rel.trim_end_matches('/'))
    }
}

/// NOTE (the manifold contract): `repo` is deliberately NOT an ArgSpec. Every
/// advertised row fixes the root in its pattern (`urn:repo:{name}:tree…`), so
/// there is no `{repo}` variable left to declare — declaring one would make
/// MCP/validate demand an argument no row can substitute. The `repo` binding
/// the endpoint reads is injected by [`RootRow`], not supplied by callers.
fn tree_description(explain: bool) -> Description {
    let mut summary = String::from(
        "A directory listing of a configured browse root — urn:repo:{repo}:tree is the \
         top, urn:repo:{repo}:tree:{path} a subdirectory. text/plain (default) is one \
         name<TAB>kind<TAB>size entry per line; as=text/html is an htmx-navigable \
         fragment (entries hx-get child tree/file resources into #browse); \
         as=text/turtle is the skolemized graph (ik:Directory/ik:File nodes under \
         stable urn:repo: IRIs, no blank nodes). Live and uncacheable.",
    );
    if explain {
        summary.push_str(
            " The html face links the directory's explain resource and each entry's \
             (urn:repo:{repo}:explain[:{path}]), with the directory's cost line loaded \
             after the page paints from urn:repo:{repo}:explain-status[:{path}] and a polite \
             live region each explain control names in hx-indicator.",
        );
    }
    Description::new("browse-tree")
        .title("Repository tree")
        .summary(summary)
        .verb(Verb::Source)
        .verb(Verb::Meta)
        .requires(CAP_WILDCARD)
        .input(
            ArgSpec::new("path")
                .binding()
                .optional()
                .class(XSD_STRING)
                .summary("directory path within the root, percent-encoded (omitted = the top)"),
        )
        .input(
            ArgSpec::new("as")
                .optional()
                .class(XSD_STRING)
                .summary("the face to render")
                .one_of(["text/plain", "text/html", "text/turtle"])
                .default_value("text/plain"),
        )
        .output("text/plain;charset=utf-8")
        .output("text/html;charset=utf-8")
        .output("text/turtle")
}

fn tree_text(entries: &[Entry]) -> String {
    entries
        .iter()
        .map(|e| {
            let size = e.size.map_or("-".to_string(), |s| s.to_string());
            format!("{}\t{}\t{}", e.name, e.kind.label(), size)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The home affordance every crumb strip starts with: a plain anchor to the
/// HOST's index. `href="/"` is deliberate — in ikigai-web `/` is the host
/// index, so it works untouched; any other host either styles/rebinds
/// `.browse-home-link` (its adapter owns the page) or ships it harmlessly
/// unstyled. Documented in the README's host-contract section.
fn home_link_html() -> &'static str {
    "<a class=\"browse-home-link\" href=\"/\" aria-label=\"home\">&#8962;</a>\
     <span class=\"browse-sep\">/</span>"
}

/// The generalized breadcrumb strip: the home affordance, then one crumb per
/// item. `Some(iri)` crumbs `hx-get` that resource's html face into
/// `#browse`; `None` is the inert current segment. Labels are escaped here.
pub(crate) fn crumb_trail(items: &[(String, Option<String>)]) -> String {
    let mut out = String::from("<nav class=\"browse-crumbs\" aria-label=\"Breadcrumb\">");
    out.push_str(home_link_html());
    for (label, target) in items {
        match target {
            Some(iri) => out.push_str(&format!(
                "<button class=\"browse-crumb\" hx-get=\"/k/source {} as=text/html\" \
                 hx-target=\"#browse\" hx-swap=\"innerHTML\">{}</button>\
                 <span class=\"browse-sep\">/</span>",
                attr(iri),
                html_text(label)
            )),
            None => out.push_str(&format!(
                "<span class=\"browse-here\">{}</span>",
                html_text(label)
            )),
        }
    }
    out.push_str("</nav>");
    out
}

/// The path-shaped breadcrumb strip: the repo name and every ancestor
/// directory `hx-get` their tree face; the final segment (the current dir or
/// file) is inert text.
pub(crate) fn crumbs_html(repo: &str, rel: &str) -> String {
    let segments: Vec<&str> = if rel.is_empty() {
        Vec::new()
    } else {
        rel.split('/').collect()
    };
    let mut items = Vec::with_capacity(segments.len() + 1);
    items.push((
        repo.to_string(),
        (!segments.is_empty()).then(|| tree_iri(repo, "")),
    ));
    for (i, segment) in segments.iter().enumerate() {
        let last = i + 1 == segments.len();
        let prefix = segments[..=i].join("/");
        items.push((
            segment.to_string(),
            (!last).then(|| tree_iri(repo, &prefix)),
        ));
    }
    crumb_trail(&items)
}

/// The explain affordance (rendered only when the explanation family is
/// mounted): a button that hx-gets the target's explain face into #browse,
/// like every other navigation here. `title` names the target for the
/// compact per-row `?` form; the header form is self-evident and passes
/// none. `progress` is the attribute pair that names where the wait is shown
/// (see [`progress`]): the header's own region and cost line, or a row's.
fn explain_button(
    repo: &str,
    rel: &str,
    label: &str,
    title: Option<&str>,
    progress: &str,
) -> String {
    let title = title
        .map(|t| format!(" title=\"{}\"", attr(t)))
        .unwrap_or_default();
    format!(
        "<button class=\"browse-explain-link\"{title} hx-get=\"/k/source {iri} \
         as=text/html\" hx-target=\"#browse\" hx-swap=\"innerHTML\"{progress}>{label}</button>",
        iri = attr(&explain::explain_iri(repo, rel)),
    )
}

/// The progress region every row's `?` names on a tree page: ONE live region
/// for the listing, not one per row (a thousand live regions would each be a
/// place assistive technology watches). The row itself shows a short visual
/// note beside its `?` while its request is in flight (`closest li`), hidden
/// from assistive technology because this region already says it.
const ENTRIES_BUSY_ID: &str = "browse-entries-busy";

/// What a row's `?` shows while in flight. A row cannot say which kind its
/// click will be without a status read per row, which a listing must not cost;
/// so it says what is true of every row.
const ENTRIES_BUSY: &str = "Explaining… when an entry has no archived explanation yet, a \
     model writes one now, which may take a while.";

/// The header strip under the crumbs on a FILE face: face-level actions (the
/// explain and review links, when those families are mounted; empty
/// otherwise), followed by their option menus.
///
/// Explain and review ride the same `Mount::explain` config — they are bound
/// together or not at all — so one flag gates both and neither link can dangle.
/// ⚠ The tree face builds its own row instead of calling this: **the review
/// pass is file-grain** (findings anchor in text, so a directory target is a
/// typed `NotFound`), and a directory review button would be an affordance
/// whose only possible answer is a refusal.
///
/// A menu is a SIBLING of the action row, not a member of it: the row is
/// `display:flex` in every host that styles it, and a disclosure opened inside
/// a flex row is sized to its content — on a phone that is a column of
/// wrapped fragments. Block-level below the row, it lays out at any width with
/// no CSS at all.
fn actions_html(repo: &str, rel: &str, explain: bool) -> String {
    if !explain {
        return String::new();
    }
    format!(
        "<nav class=\"browse-actions\" aria-label=\"Actions\">{}{}{}</nav>{}{}{}{}",
        explain_button(
            repo,
            rel,
            "explain",
            None,
            &progress::control_attrs("explain")
        ),
        review::review_button_html(repo, rel),
        // ★ Without this link the interim between this arc and gonk's Queue
        // page is a black hole: a click on `review` would appear to do nothing
        // at all, because its findings exist and nothing can see them.
        finding::findings_link_html(repo, rel),
        // What each click will cost, loaded after the page paints, and where
        // each one's wait is announced. Below the row, not in it: the row is a
        // flex strip, and a sentence inside it wraps into a column on a phone.
        explain::status_slot_html(repo, rel),
        review::status_slot_html(repo, rel),
        explain::menu_html(repo, rel),
        review::menu_html(repo, rel),
    )
}

fn tree_html(
    repo: &str,
    rel: &str,
    entries: &[Entry],
    explain: bool,
    pull_requests: bool,
) -> String {
    let mut out = String::from("<div class=\"browse\">");
    out.push_str(&crumbs_html(repo, rel));
    // The header actions: the explain affordance (family mounted), and — at
    // the top only — the repo's pull requests when configured and permitted.
    let mut actions = String::new();
    if explain {
        actions.push_str(&explain_button(
            repo,
            rel,
            "explain",
            None,
            &progress::control_attrs("explain"),
        ));
    }
    if pull_requests && rel.is_empty() {
        actions.push_str(&format!(
            "<button class=\"browse-prs-link\" hx-get=\"/k/source {} as=text/html\" \
             hx-target=\"#browse\" hx-swap=\"innerHTML\">pull requests</button>",
            attr(&pr::prs_listing_target(repo)),
        ));
    }
    if !actions.is_empty() {
        out.push_str(&format!(
            "<nav class=\"browse-actions\" aria-label=\"Actions\">{actions}</nav>"
        ));
    }
    // The directory's own option menu, once — NOT one per row. The rows keep
    // their compact `?`; a listing of a thousand entries must not carry a
    // thousand disclosures, each of which would read the archive and the model
    // inventory the moment it opened.
    if explain {
        out.push_str(&explain::status_slot_html(repo, rel));
        out.push_str(&explain::menu_html(repo, rel));
        if !entries.is_empty() {
            out.push_str(&progress::busy_region(ENTRIES_BUSY_ID, Some(ENTRIES_BUSY)));
        }
    }
    out.push_str("<ul class=\"browse-entries\">");
    for e in entries {
        let child = if rel.is_empty() {
            e.name.clone()
        } else {
            format!("{rel}/{}", e.name)
        };
        let (iri, label) = match e.kind {
            Kind::Dir => (tree_iri(repo, &child), format!("{}/", html_text(&e.name))),
            Kind::Link if e.to_dir => (tree_iri(repo, &child), format!("{}/", html_text(&e.name))),
            _ => (file_iri(repo, &child), html_text(&e.name)),
        };
        // Escaped like every attribute value: `iri_encode` keeps `&` (it is
        // IRI-legal), and the browser entity-decodes the attribute before htmx
        // reads it, so a raw `a&lt;b.rs` would request `a<b.rs` (ledger #736).
        let iri = attr(&iri);
        let size = e
            .size
            .map(|s| format!(" <span class=\"browse-size\">{}</span>", human_size(s)))
            .unwrap_or_default();
        // The per-row explain affordance: one compact `?` per entry (its
        // tooltip names the target) — the archive answers instantly once
        // derived, so the row stays honest about cost only on first click.
        let explain_link = if explain {
            format!(
                " {}<span class=\"browse-busy-note\" aria-hidden=\"true\"> explaining…</span>",
                explain_button(
                    repo,
                    &child,
                    "?",
                    Some(&format!("explain {}", e.name)),
                    &format!(" hx-indicator=\"closest li, #{ENTRIES_BUSY_ID}\""),
                )
            )
        } else {
            String::new()
        };
        out.push_str(&format!(
            "<li><button class=\"browse-{kind}\" hx-get=\"/k/source {iri} as=text/html\" \
             hx-target=\"#browse\" hx-swap=\"innerHTML\">{label}</button>{size}\
             {explain_link}</li>",
            kind = e.kind.label(),
        ));
    }
    out.push_str("</ul>");
    // Fetch only after insertion, and only for configured, permitted roots.
    // The root loads recent PRs; subdirectories load the path-scoped listing.
    // chrome=embed avoids repeating this page's breadcrumbs.
    if pull_requests {
        let (iri_with_args, label) = if rel.is_empty() {
            (
                format!("{} state=all limit=10", pr::prs_iri(repo)),
                "recent pull requests".to_string(),
            )
        } else {
            (
                format!("{} limit=10", pr::prs_scoped_iri(repo, rel)),
                "pull requests touching this directory".to_string(),
            )
        };
        out.push_str(&format!(
            "<section class=\"browse-recent-prs\"><h4>{label}</h4>\
         <div hx-get=\"/k/source {iri_with_args} chrome=embed as=text/html\" \
         hx-trigger=\"load\" hx-swap=\"innerHTML\">\
         <p class=\"browse-recent-prs-loading\">loading&#8230;</p></div></section>",
            iri_with_args = attr(&iri_with_args),
        ));
    }
    out.push_str("</div>");
    out
}

pub(crate) fn human_size(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} B"),
        1024..=1048575 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1048576.0),
    }
}

/// The Turtle face: the listed directory and its entries, **skolemized** —
/// every node is the stable `urn:repo:…` IRI that also *resolves*, so the
/// graph is diffable, SPARQL-able, and navigable. Directory children are
/// `tree:` IRIs, file children `file:` IRIs. No blank nodes.
fn tree_turtle(repo: &str, rel: &str, entries: &[Entry]) -> String {
    let mut ttl = String::from("@prefix ik: <https://ikigai-rs.dev/ns#> .\n");
    let child_iri = |e: &Entry, child: &str| match e.kind {
        Kind::Dir => tree_iri(repo, child),
        Kind::Link if e.to_dir => tree_iri(repo, child),
        _ => file_iri(repo, child),
    };
    let mut props = vec![
        "a ik:Directory".to_string(),
        format!("ik:repo {}", ttl_str(repo)),
    ];
    if !rel.is_empty() {
        props.push(format!("ik:path {}", ttl_str(rel)));
    }
    let child_rel = |e: &Entry| {
        if rel.is_empty() {
            e.name.clone()
        } else {
            format!("{rel}/{}", e.name)
        }
    };
    if !entries.is_empty() {
        let refs: Vec<String> = entries
            .iter()
            .map(|e| format!("<{}>", child_iri(e, &child_rel(e))))
            .collect();
        props.push(format!("ik:entry {}", refs.join(", ")));
    }
    ttl.push_str(&format!(
        "\n<{}> {} .\n",
        tree_iri(repo, rel),
        props.join(" ;\n    ")
    ));
    for e in entries {
        let child = child_rel(e);
        let class = match e.kind {
            Kind::Dir => "ik:Directory",
            Kind::File => "ik:File",
            Kind::Link => "ik:Symlink",
        };
        let mut props = vec![
            format!("a {class}"),
            format!("ik:fileName {}", ttl_str(&e.name)),
            format!("ik:path {}", ttl_str(&child)),
        ];
        if let Some(size) = e.size {
            props.push(format!("ik:byteSize {size}"));
        }
        ttl.push_str(&format!(
            "\n<{}> {} .\n",
            child_iri(e, &child),
            props.join(" ;\n    ")
        ));
    }
    ttl
}

// --- file endpoint ----------------------------------------------------------

fn file_endpoint(roots: &Roots, archive: Option<&Arc<Archive>>, explain: bool) -> FileEndpoint {
    let has_store = archive.is_some();
    FileEndpoint {
        roots: Arc::clone(roots),
        archive: archive.map(Arc::clone),
        explain,
        description: file_description(has_store, explain),
    }
}

/// `urn:repo:{repo}:file:{path}`. Two paths beside each other (ledger #2281):
/// [`invoke`](Endpoint::invoke) reads the file into a buffer under
/// [`MAX_FILE_BYTES`] and renders whichever face is asked, as it always has;
/// [`invoke_body`](Endpoint::invoke_body), what the kernel calls, answers the
/// RAW face as a seekable file-backed body with its length and validator
/// ([`file_body`]), and every other face (html, annotations, proposals) by the
/// bytes path, collected under the run's byte budget.
struct FileEndpoint {
    roots: Roots,
    archive: Option<Arc<Archive>>,
    explain: bool,
    description: Description,
}

impl FileEndpoint {
    /// The judged target: its repo, its root-relative path and its resolved
    /// path, a file inside the root the caller is granted.
    fn target<'a>(
        &'a self,
        inv: &'a Invocation<'_>,
    ) -> Result<(&'a str, String, checkout::Jailed)> {
        let (repo, root) = repo_root(inv, &self.roots)?;
        granted(inv, repo)?;
        let rel = path_binding(inv)?;
        if rel.is_empty() {
            return Err(Error::MissingArgument("path".to_string()));
        }
        let target = resolve(root, &rel)?;
        if target.is_dir() {
            return Err(Error::NotFound(format!(
                "browse: `{rel}` is a directory ({} lists it)",
                tree_iri(repo, &rel)
            )));
        }
        Ok((repo, rel, target))
    }

    /// Whether the request asks for the raw face: no `as=text/html`, and no
    /// annotations or proposals folded in. A malformed one is an error, which
    /// the caller leaves to the bytes path to report.
    fn is_raw(inv: &Invocation<'_>) -> Result<bool> {
        let include = include_annotations(inv)?;
        let proposals = proposal_severities(inv)?;
        inv.optional_str("focus")?;
        let html = inv
            .optional_str("as")?
            .unwrap_or("")
            .starts_with("text/html");
        Ok(!html && !include && proposals.is_empty())
    }

    fn invoke_bytes(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let archive = &self.archive;
        let explain = self.explain;
        let (repo, rel, target) = self.target(inv)?;
        let bytes = file_read::read_file(&target)?;
        let include = include_annotations(inv)?;
        let proposals = proposal_severities(inv)?;
        let focus = inv.optional_str("focus")?;
        // Both folds need a mounted store. Checked before the face is chosen
        // so an unmounted `proposals=` fails loud on the html face too — an
        // opt-in that silently drew nothing would be indistinguishable from
        // "no proposals", which is the black hole the queue link's comment in
        // `finding.rs` describes.
        if !proposals.is_empty() && archive.is_none() {
            return Err(Error::InvalidArgument {
                name: "proposals".to_string(),
                detail: "no annotation store is mounted (space_with_annotations / \
                         space_with_explain)"
                    .to_string(),
            });
        }
        match inv.optional_str("as")?.unwrap_or("") {
            // The HTML face already renders the annotations panel when the
            // store is mounted — `annotations=include` changes nothing there.
            t if t.starts_with("text/html") => Ok(repr_utf8(
                "text/html",
                file_html(
                    repo,
                    &rel,
                    &bytes,
                    archive.as_deref(),
                    explain,
                    &proposals,
                    focus,
                )?,
            )),
            _ if include || !proposals.is_empty() => {
                // One resolution = content + human margin notes (the
                // agent-grounding face), and — `proposals=` — the pending
                // findings a human has not yet answered, marked as such. Only
                // a mounted store and textual content can honor either —
                // anything else fails loud.
                let which = match include {
                    true => "annotations",
                    false => "proposals",
                };
                let Some(archive) = archive.as_deref() else {
                    return Err(Error::InvalidArgument {
                        name: which.to_string(),
                        detail: "no annotation store is mounted (space_with_annotations / \
                                 space_with_explain)"
                            .to_string(),
                    });
                };
                let Ok(text) = std::str::from_utf8(&bytes) else {
                    return Err(Error::InvalidArgument {
                        name: which.to_string(),
                        detail: format!(
                            "`{rel}` is binary — there is no text face to fold {which} into"
                        ),
                    });
                };
                let mut out = text.to_string();
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                if include {
                    let included = annotate::included_for_text(archive, repo, &rel, text)?;
                    out.push('\n');
                    out.push_str(&included.margin_text());
                }
                if !proposals.is_empty() {
                    let drawn =
                        annotate::Proposals::for_text(archive, repo, &rel, text, &proposals)?;
                    if include {
                        out.push('\n');
                    }
                    out.push('\n');
                    out.push_str(&drawn.margin_text());
                }
                Ok(repr_utf8("text/plain", out))
            }
            _ => Ok(Representation::new(
                media_type_for(target.path(), &bytes),
                bytes,
            )),
        }
    }
}

#[async_trait::async_trait]
impl Endpoint for FileEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        self.invoke_bytes(inv)
    }

    async fn invoke_body(&self, inv: &Invocation<'_>) -> Result<Representation<Body>> {
        // Anything but a well-formed raw request takes the bytes path, refusals
        // included, so both paths refuse a request alike and in the same order.
        if !matches!(Self::is_raw(inv), Ok(true)) {
            return self.invoke_bytes(inv).map(Representation::into_body);
        }
        let (_, rel, target) = self.target(inv)?;
        file_body::raw_face(&target, &rel, media_type)
    }

    fn name(&self) -> &str {
        "browse-file"
    }

    fn describe(&self) -> Description {
        self.description.clone()
    }
}

/// `repo` is not an ArgSpec — see [`tree_description`]'s note.
fn file_description(has_store: bool, explain: bool) -> Description {
    let mut summary = String::from(
        "The content of one file within a configured browse root — \
         urn:repo:{repo}:file:{path}. Raw bytes by default, under an extension-mapped \
         media type (application/octet-stream fallback, UTF-8 sniffed to text/plain); \
         as=text/html renders a syntax-highlighted, line-numbered view whose lines \
         carry id=\"L{n}\" anchors — and, when the annotation store is mounted, marks \
         annotated lines with inline markers anchored to their cards and appends the \
         annotations panel with its create form. annotations=include (store mounted, \
         textual content) serves the text plus a compact margin-notes section — \
         content and human annotations in one resolution. proposals=minor,info (store \
         mounted) additionally draws the file's PENDING review findings of the named \
         severities as proposal marks — labelled proposals, never annotations, nothing \
         published, each linking its urn:iki:finding:{id} — with a proposals panel on the \
         html face and a proposals section on the text face; the default draws nothing. \
         Files over 16 MiB (16,777,216 bytes) fail with OverBudget, never truncating. \
         The raw face is a file-backed body: seekable, its length known, and its validator \
         the content id of the bytes, so a byte range reads only the range and a stage \
         handed the body caches on the validator; a file changed while read fails with \
         Conflict, never torn bytes. Live and uncacheable.",
    );
    if explain {
        summary.push_str(
            " The html face links the file's explain resource \
             (urn:repo:{repo}:explain:{path}) and its review pass \
             (urn:repo:{repo}:review:{path}), each beside a \"… with\" menu built from \
             urn:repo:{repo}:explain-versions:{path} and \
             urn:repo:{repo}:review-options:{path} and fetched only when opened, and \
             each with a cost line loaded after the page paints from \
             urn:repo:{repo}:explain-status:{path} and urn:repo:{repo}:review-status:{path} \
             (archived and instant, or a named model's derivation) plus a polite live region \
             its control names in hx-indicator.",
        );
    }
    let mut description = Description::new("browse-file")
        .title("Repository file")
        .summary(summary)
        .verb(Verb::Source)
        .verb(Verb::Meta)
        .requires(CAP_WILDCARD)
        .input(
            ArgSpec::new("path")
                .binding()
                .class(XSD_STRING)
                .summary("file path within the root, percent-encoded"),
        );
    // Declared only when a store is mounted — offering the arg on a plain
    // `space()` mount would make the manifold over-offer.
    if has_store {
        description = description.input(
            ArgSpec::new("annotations")
                .optional()
                .class(XSD_STRING)
                .summary(
                    "include folds the file's annotations in: the text face appends a \
                     margin-notes section, drift-reconciled against the very content served \
                     (the html face already renders them)",
                )
                .one_of(["include", "true", "false"])
                .default_value("false"),
        );
        // Not a `one_of`: the value is a LIST of the finding contract's
        // severity words (`urn:iki:finding:{id}`'s `severity` declares them),
        // and a one_of would validate the whole comma-joined string as one
        // word. Each word is checked against that set on the way in.
        description = description.input(
            ArgSpec::new("proposals")
                .optional()
                .class(XSD_STRING)
                .summary(
                    "a comma-separated list of severity words (the closed set \
                     urn:iki:finding:{id}'s severity declares: critical, major, minor, info, \
                     praise): draws this file's PENDING review findings of those severities \
                     beside the lines they anchor to as proposal marks — visibly not \
                     annotations, nothing drawn is published, each linking its \
                     urn:iki:finding:{id}. The html face marks lines and appends a proposals \
                     panel; the text face appends a proposals section. Default (absent or \
                     empty) draws nothing.",
                )
                .default_value(""),
        );
        description = description.input(focus_input());
    }
    description
        .input(
            ArgSpec::new("as")
                .optional()
                .class(XSD_STRING)
                .summary("text/html for the highlighted, line-anchored view")
                .one_of(["text/html"]),
        )
        .output("application/octet-stream")
        .output("text/html;charset=utf-8")
        .output("text/plain;charset=utf-8")
        // OverBudget past MAX_FILE_BYTES or the run's byte budget; Unknown for an
        // I/O error. Permanent (a bad argument, a missing path, a file changed
        // while read as a body: Conflict) is implied, and Denied rides `requires`.
        .fails(FailureClass::OverBudget)
        .fails(FailureClass::Unknown)
}

/// The `focus` arg of the file and pull-request html faces (ledger #658): the
/// id of an annotation on this target, whose card the face marks as just
/// written and focuses (`autofocus`, which htmx honors after a swap). It is
/// where the annotation Sink's html acknowledgement sends the reader back to.
/// Presentation only: an id that names no card here marks nothing, and the
/// other faces ignore it.
pub(crate) fn focus_input() -> ArgSpec {
    ArgSpec::new("focus")
        .optional()
        .class(XSD_STRING)
        .summary(
            "html face: the id of an annotation on this target, whose card is marked as just \
             written and focused — where a successful annotate returns the reader to the annotated view",
        )
}

/// The extension→media-type map for the raw face; unknown extensions fall back
/// to a UTF-8 sniff (`text/plain`) and finally `application/octet-stream`.
pub(crate) fn media_type_for(path: &Path, bytes: &[u8]) -> ReprType {
    media_type_with(path, || std::str::from_utf8(bytes).is_ok())
}

/// [`media_type_for`] with the UTF-8 verdict already known (the file body sniffs
/// it while it hashes, so the bytes are never held whole).
fn media_type(path: &Path, utf8: bool) -> ReprType {
    media_type_with(path, || utf8)
}

fn media_type_with(path: &Path, utf8: impl FnOnce() -> bool) -> ReprType {
    let media = match path.extension().and_then(|e| e.to_str()) {
        Some("txt") => "text/plain",
        Some("md") => "text/markdown",
        Some("ttl") => "text/turtle",
        Some("nt") => "application/n-triples",
        Some("json") => "application/json",
        Some("jsonld") => "application/ld+json",
        Some("html") | Some("htm") => "text/html",
        Some("css") => "text/css",
        Some("js") | Some("mjs") => "text/javascript",
        Some("xml") => "application/xml",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("pdf") => "application/pdf",
        Some("wasm") => "application/wasm",
        Some("toml") => "application/toml",
        Some("yaml") | Some("yml") => "application/yaml",
        Some("csv") => "text/csv",
        Some("rs") => "text/x-rust",
        Some("py") => "text/x-python",
        Some("sh") | Some("fish") => "text/x-shellscript",
        _ if utf8() => "text/plain",
        _ => "application/octet-stream",
    };
    if media.starts_with("text/") {
        ReprType::new(media).with_param("charset", "utf-8")
    } else {
        ReprType::new(media)
    }
}

/// The house Turtle/TriG definition (assets/): two-face's extended set (bat's
/// assets) still carries no RDF syntaxes, and the graph faces of this very
/// module deserve highlighting.
const TURTLE_SYNTAX: &str = include_str!("../assets/Turtle.sublime-syntax");

/// two-face's extended syntax set (~100 formats the stock syntect set misses —
/// TOML, TypeScript, Dockerfile, …) plus the embedded Turtle definition.
/// Unknown formats still degrade to escaped plain text.
fn syntaxes() -> &'static SyntaxSet {
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAXES.get_or_init(|| {
        let mut builder = two_face::syntax::extra_newlines().into_builder();
        builder.add(
            SyntaxDefinition::load_from_str(TURTLE_SYNTAX, true, None)
                .expect("the embedded Turtle syntax is valid"),
        );
        builder.build()
    })
}

/// The class prefix every highlight span and the theme stylesheet share.
/// Under [`CLASS_STYLE`] a scope like `comment.line.rust` renders as
/// `class="hl-comment hl-line hl-rust"`, and [`STYLE_IRI`]'s rules target
/// exactly those classes — markup and stylesheet cannot drift apart.
const CLASS_PREFIX: &str = "hl-";

/// syntect's class-based output mode: classes in the markup, colors in the
/// stylesheet — the host's color scheme decides, not the representation.
/// (S0-S5 baked InspiredGitHub's colors inline, forcing light islands on
/// dark hosts.)
const CLASS_STYLE: ClassStyle = ClassStyle::SpacedPrefixed {
    prefix: CLASS_PREFIX,
};

/// The theme stylesheet resource — one concrete, root-independent row (the
/// classed markup it styles renders on every mount). It cannot collide with
/// a root named `style`: root rows always carry a family segment
/// (`urn:repo:style:tree`), never the bare IRI.
pub const STYLE_IRI: &str = "urn:repo:style";

/// The generated theme stylesheet: the configured light theme, the configured
/// dark theme, each generated from two-face's embedded theme set via
/// `css_for_theme_with_class_style` and each run through `ikigai-a11y`'s
/// contrast-floor pass at the configured floor. The `.hl-code` base rule carries
/// each theme's foreground/background, which the `<pre>` opts into.
///
/// **Which themes, and which floor, are configuration** — the layered
/// `a11y.toml` ⊕ `{app}.a11y.toml`, read through `ikigai-a11y` from the config
/// home the MOUNT states ([`Mount::config_home`]; by default this machine's).
/// With no config files present the defaults are `InspiredGithub` /
/// `Base16OceanDark` / 4.5, which are the constants this function used to
/// hard-code, so a machine that has written no `a11y.toml` sees no change but
/// the floor pass.
///
/// **The floor pass replaces hand-patching.** Until 0.2.12 one dark rule was
/// corrected by a typed constant (`.hl-variable.hl-parameter { color: #c0c5ce }`,
/// written after parameters were noticed rendering at 3.23:1). That was one
/// instance of a general fact — some of any theme's scope colours miss the floor
/// against that theme's own ground — so it is now derived for every rule of both
/// themes: a sub-floor colour is lifted to **the theme's own default
/// foreground**, the one colour a theme guarantees is legible on its own ground.
/// Nothing is invented, and a rule whose own repainted background defeats even
/// that is left alone rather than churned (see `ikigai_a11y::css`).
///
/// **Each theme lives inside its OWN `prefers-color-scheme` block**, and that is
/// load-bearing rather than tidy. The light rules used to sit at top level with
/// only the dark ones in a media query — but **a media query contributes no
/// specificity**, so the two themes shared one cascade and the more specific
/// selector won regardless of scheme. syntect emits deeply nested scope
/// selectors (up to 33 classes in one selector here), so no prefix or `:root`
/// repetition could have made the dark block reliably outrank the light one;
/// the only fix is to stop the light rules matching in dark mode at all.
///
/// What that cost, concretely: a Rust parameter is `hl-variable hl-parameter`,
/// which light styles at `.hl-variable.hl-parameter` (0,2,0, `#323232`) while
/// dark's nearest applicable rule is the bare `.hl-variable` (0,1,0). Light won
/// in dark mode — `#323232` on `#2b303b`, a contrast ratio of about **1.03:1**,
/// which is to say invisible. Dark's own `.hl-variable.hl-parameter.hl-function`
/// never applied, because the markup carries no `hl-function` on a parameter.
/// Parameters were the visible case, not the only one: every scope where
/// InspiredGitHub is more specific than base16-ocean.dark leaked the same way.
///
/// The `.hl-code` floor stays OUTSIDE both blocks so a user agent matching
/// neither still gets a legible ground rather than dark-on-dark. Modern browsers
/// always report `light` or `dark` (the `no-preference` value was dropped from
/// the spec), so in practice one block always matches and the floor is belt and
/// braces — a monochrome-but-readable fallback, never a wrong-colour one.
fn style_css(config: &ikigai_a11y::Presentation) -> Result<String> {
    let themes = theme_set();
    let light = scheme_css(themes, &config.theme.light, config.contrast.min)?;
    let dark = scheme_css(themes, &config.theme.dark, config.contrast.min)?;
    // The floor IS the light theme's own `.hl-code` rule, read off the theme
    // rather than copied out of it — until 0.2.12 it was a constant a test had
    // to keep honest, and a configurable light theme has no constant to copy.
    let floor = format!(
        ".hl-code {{\n color: {};\n background-color: {};\n}}\n",
        light.foreground.to_css(),
        light.ground.to_css()
    );
    Ok(format!(
        "{floor}\n\
         @media (prefers-color-scheme: light) {{\n{}{}}}\n\
         @media (prefers-color-scheme: dark) {{\n{}{}}}\n",
        light.css,
        painted_grounds_css(&light, false, config.contrast.min),
        dark.css,
        painted_grounds_css(&dark, true, config.contrast.min),
    ))
}

/// The rules for what sits on a ground THIS crate paints over the theme's
/// (ledger #1653): the line-number gutter, and the syntax colors on an
/// annotated, targeted or proposed line's tint.
///
/// The floor pass measures every color against the theme's own ground, but a
/// marked line is painted with `--browse-mark` or `--browse-propose` from the
/// layout sheet, and a color that clears the floor on the ground can miss it on
/// the tint: axe measured base16-ocean.dark's `#b48ead` and `#d08770` at 3.3 to
/// 3.8:1 on them. So the pass runs again against each tint composited over the
/// ground, and each color it lifts is lifted ON THAT LINE only, by a rule one
/// class more specific (`.browse-line-annotated .hl-…`), so the theme's hues
/// stay everywhere they are legible. The tints are read from the layout sheet
/// ([`layout::palette_value`]); a door that overrides them is measured by
/// nobody, which is the same assumption the layout palette test states.
///
/// The gutter used to be the code's own color at `opacity:.4` (2.24:1 on white,
/// 2.5:1 on base16-ocean.dark). It is now a blend of the theme's own foreground
/// toward its ground, the faintest blend that still clears the floor on the
/// ground and on both tints: muted, but measured, and nothing invented.
fn painted_grounds_css(scheme: &SchemeCss, dark: bool, min: f64) -> String {
    use ikigai_a11y::Rgba;
    let tint = |name: &str| {
        layout::palette_value(dark, name)
            .and_then(|value| Rgba::parse(value).ok())
            .map(|tint| tint.over(scheme.ground))
    };
    let mark = tint("--browse-mark");
    let propose = tint("--browse-propose");
    let grounds: Vec<Rgba> = [Some(scheme.ground), mark, propose]
        .into_iter()
        .flatten()
        .collect();
    let mut out = format!(
        ".hl-code .browse-ln {{\n color: {};\n}}\n",
        gutter_color(scheme.foreground, scheme.ground, &grounds, min).to_css()
    );
    let tinted: [(Option<Rgba>, &[&str]); 2] = [
        (mark, &[".browse-line-annotated", ".browse-line:target"]),
        (propose, &[".browse-line-proposed"]),
    ];
    for (ground, lines) in tinted {
        let Some(ground) = ground else { continue };
        let pass = ikigai_a11y::apply_floor(&scheme.css, ground, scheme.foreground, min);
        for lift in &pass.lifted {
            let selectors: Vec<String> = lines
                .iter()
                .flat_map(|line| {
                    lift.selector
                        .split(',')
                        .map(move |selector| format!("{line} {}", selector.trim()))
                })
                .collect();
            out.push_str(&format!(
                "{} {{\n color: {};\n}}\n",
                selectors.join(", "),
                lift.to.to_css()
            ));
        }
    }
    out
}

/// The faintest blend of `foreground` toward `ground` (in twentieths, from
/// halfway) that clears `min` on every one of `grounds`; the foreground itself
/// when none does, which is the floor pass's own repair color.
fn gutter_color(
    foreground: ikigai_a11y::Rgba,
    ground: ikigai_a11y::Rgba,
    grounds: &[ikigai_a11y::Rgba],
    min: f64,
) -> ikigai_a11y::Rgba {
    let mix = |t: f64| {
        let channel =
            |f: u8, g: u8| (f64::from(g) + (f64::from(f) - f64::from(g)) * t).round() as u8;
        ikigai_a11y::Rgba::rgb(
            channel(foreground.r, ground.r),
            channel(foreground.g, ground.g),
            channel(foreground.b, ground.b),
        )
    };
    (10..=20)
        .map(|step| mix(f64::from(step) / 20.0))
        .find(|candidate| {
            grounds
                .iter()
                .all(|on| ikigai_a11y::ratio(*candidate, *on) >= min)
        })
        .unwrap_or(foreground)
}

/// two-face's embedded theme set, loaded once: it is ~2MB of data and a pure
/// function of the build, so memoizing it in the process is safe in the way
/// memoizing the CONFIG would not be (a config file can change under us; the
/// embedded themes cannot).
fn theme_set() -> &'static two_face::theme::EmbeddedLazyThemeSet {
    static THEMES: OnceLock<two_face::theme::EmbeddedLazyThemeSet> = OnceLock::new();
    THEMES.get_or_init(two_face::theme::extra)
}

/// One scheme's generated CSS, floor-repaired, with the theme's own ground and
/// default foreground — the two colours the floor rule is written from.
struct SchemeCss {
    css: String,
    ground: ikigai_a11y::Rgba,
    foreground: ikigai_a11y::Rgba,
}

/// Generate one configured theme's CSS and lift every sub-floor colour in it to
/// that theme's own foreground.
///
/// This is `ikigai_a11y::themes::theme_css` spelled out, for two reasons: it
/// shares ONE embedded theme set across both schemes rather than loading two,
/// and it needs the ground/foreground pair for the `.hl-code` floor rule, which
/// the turnkey call computes internally and does not return.
fn scheme_css(
    themes: &two_face::theme::EmbeddedLazyThemeSet,
    name: &str,
    min: f64,
) -> Result<SchemeCss> {
    // Unreachable via the config, which rejects an unknown theme name at parse
    // — but this function is also the seam a future caller could hand a raw
    // name, and a silent fallback to the default theme would leave an operator
    // believing they had changed something.
    let embedded = ikigai_a11y::themes::embedded(name).ok_or_else(|| {
        Error::Endpoint(format!(
            "browse: `{name}` is not an embedded theme (see ikigai_a11y::configurable_themes)"
        ))
    })?;
    let theme = &themes[embedded];
    let (ground, foreground) = ikigai_a11y::themes::ground_and_foreground(theme);
    let css = css_for_theme_with_class_style(theme, CLASS_STYLE)
        .map_err(|e| Error::Endpoint(format!("browse: `{name}` generates no CSS: {e}")))?;
    Ok(SchemeCss {
        css: ikigai_a11y::apply_floor(&css, ground, foreground, min).css,
        ground,
        foreground,
    })
}

/// The effective accessibility PRESENTATION for this mount's application, read
/// from the config home the HOST stated ([`Mount::config_home`], or this
/// machine's resolved once at [`Mount::space`]) — never from the process
/// environment at the moment something resolves.
///
/// The rendering half only — themes, contrast floors — and not the whole config,
/// because this crate derives an ARTIFACT. `motion.reduce` and `text.scale` are
/// assistive-technology facts about the human at the keyboard; a stylesheet
/// served to whoever asks for `urn:repo:style` has no use for them, and a read
/// that cannot reach them cannot leak them. Same files, same layering, same
/// golden threads as the whole-config read — only the view narrows.
///
/// A mount with **no config home at all** (`home` is `None`: no `HOME`, no
/// `XDG_CONFIG_HOME`, or a host that stated it has none) gets the built-in
/// defaults rather than an error: it has not misconfigured anything, it simply
/// has nowhere to configure, and a stylesheet is the wrong place to discover
/// that. Every other failure — an unreadable file, a misspelled theme, an
/// out-of-range floor — is returned loud, because those are an operator having
/// changed something and being owed the news.
fn a11y_config(home: Option<&Path>, app: Option<&str>) -> Result<ikigai_a11y::Presentation> {
    let Some(home) = home else {
        return Ok(ikigai_a11y::Presentation::default());
    };
    ikigai_a11y::load::presentation_in(home, app)
        .map_err(|e| Error::Endpoint(format!("browse: {e}")))
}

fn file_html(
    repo: &str,
    rel: &str,
    bytes: &[u8],
    archive: Option<&Archive>,
    explain: bool,
    proposals: &[String],
    focus: Option<&str>,
) -> Result<String> {
    let mut out = String::from("<div class=\"browse\">");
    out.push_str(&crumbs_html(repo, rel));
    out.push_str(&actions_html(repo, rel, explain));
    match std::str::from_utf8(bytes) {
        Err(_) => out.push_str(&format!(
            "<p class=\"browse-binary\">binary file — {} ({})</p>",
            human_size(bytes.len() as u64),
            html_text(&media_type_for(Path::new(rel), bytes).media_type),
        )),
        Ok(text) => {
            // The S2 overlay, when the annotation store is mounted: which
            // lines carry a live anchor (marked in the view) plus the
            // annotations panel with its create affordance. The drift pass
            // runs against the very content being rendered.
            let overlay = archive
                .map(|archive| annotate::file_overlay(archive, repo, rel, text, focus))
                .transpose()?;
            let (mut marked, panel) = overlay.unwrap_or_default();
            // The `proposals=` overlay (ledger #496): the file's pending
            // findings of the named severities, through the SAME drift pass,
            // as proposal marks after the line's annotation markers, plus
            // their own panel after the annotations panel. Opt-in: with no
            // severities named this block runs nothing and the page is the
            // page it always was.
            let drawn = match (archive, proposals.is_empty()) {
                (Some(archive), false) => Some(annotate::Proposals::for_text(
                    archive, repo, rel, text, proposals,
                )?),
                _ => None,
            };
            if let Some(drawn) = &drawn {
                for (line, marks) in drawn.marks() {
                    marked.entry(line).or_default().extend(marks);
                }
            }
            out.push_str(&highlight_html(rel, text, &marked));
            out.push_str(&panel);
            if let Some(drawn) = &drawn {
                out.push_str(&drawn.panel_html());
            }
        }
    }
    out.push_str("</div>");
    Ok(out)
}

/// The highlighted, line-numbered code view. Every line is a span with
/// `id="L{n}"` and a self-link gutter number, so `#L42` deep-links a line —
/// the anchor surface S2's annotations target. Lines in `annotated` carry
/// the `browse-line-annotated` mark plus one inline marker per anchored
/// annotation, between the gutter number and the code (hosts may style it as
/// a margin dot): an anchor down to the annotation's card whose native
/// `title` tooltip reveals the note — no scripts, and inline flow keeps the
/// pre's line layout intact.
fn highlight_html(
    rel: &str,
    text: &str,
    annotated: &BTreeMap<u64, Vec<annotate::Marker>>,
) -> String {
    let syntaxes = syntaxes();
    let path = Path::new(rel);
    let syntax = path
        .extension()
        .and_then(|e| e.to_str())
        .and_then(|e| syntaxes.find_syntax_by_extension(e))
        // Extensionless well-known names (Dockerfile, Makefile, …): sublime
        // syntaxes list full file names among their "extensions".
        .or_else(|| {
            path.file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| syntaxes.find_syntax_by_extension(n))
        })
        .or_else(|| {
            text.lines()
                .next()
                .and_then(|l| syntaxes.find_syntax_by_first_line(l))
        })
        .unwrap_or_else(|| syntaxes.find_syntax_plain_text());
    let mut parse = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    // ★ One tab stop for the whole file (ledger #1653): the `<pre>` takes focus,
    // so a keyboard can scroll a long line, and each gutter link is out of the
    // tab order (`tabindex="-1"`), still a link to click and still in a screen
    // reader's links list. A keyboard user used to tab once per line through the
    // whole file to reach the annotations below it. The marks stay tab stops:
    // there are few, and each leads to its card.
    let mut out = format!("<pre class=\"browse-code {CLASS_PREFIX}code\" tabindex=\"0\"><code>");
    for (i, line) in LinesWithEndings::from(text).enumerate() {
        let n = i + 1;
        // Classed spans with PER-LINE balance: spans syntect leaves open
        // across lines (a block comment, a multi-line string) are closed at
        // the line's end and re-opened with the same classes at the next
        // line's start, so every line wrapper stays a well-formed unit and
        // the `#L{n}` anchor contract survives. A parser hiccup on one line
        // degrades that line to escaped plain text rather than failing the
        // whole face.
        let html = parse
            .parse_line(line, syntaxes)
            .ok()
            .and_then(|ops| {
                let reopened = reopen_spans(scopes.as_slice());
                line_tokens_to_classed_spans(line, &ops, CLASS_STYLE, &mut scopes)
                    .ok()
                    .map(|(spans, _)| {
                        let mut html = reopened;
                        html.push_str(&spans);
                        // The stack now reflects the line's END: everything
                        // still on it is a span this line opened (or
                        // re-opened) and must close.
                        html.push_str(&"</span>".repeat(scopes.len()));
                        html
                    })
            })
            .unwrap_or_else(|| html_text(line));
        let markers = annotated.get(&(n as u64));
        // A line is `annotated` when a published annotation anchors on it
        // and `proposed` when a pending finding does; both when both. The
        // two classes are distinct so a proposal never lights a line the way
        // an annotation does — a reader must be able to tell at the gutter.
        let mut class = String::from("browse-line");
        if let Some(markers) = markers {
            let (mut annotated, mut proposed) = (false, false);
            for m in markers {
                match m.kind {
                    MarkerKind::Proposal(_) => proposed = true,
                    MarkerKind::Human | MarkerKind::Machine => annotated = true,
                }
            }
            if annotated {
                class.push_str(" browse-line-annotated");
            }
            if proposed {
                class.push_str(" browse-line-proposed");
            }
        }
        let marks = markers.map_or_else(String::new, |markers| {
            markers
                .iter()
                .map(|m| {
                    // Solid for a human annotation, hollow for a machine
                    // (review) annotation, a hollow diamond for a proposal —
                    // three kinds, distinguishable at the line, and the
                    // proposal anchored to ITS card (`#proposal-`), never an
                    // annotation's. The glyph is not a name (ledger #1653): each
                    // mark is named in words, its kind and its note, so a screen
                    // reader does not read "black circle" and the note is not
                    // only in a hover tooltip.
                    match &m.kind {
                        MarkerKind::Human => format!(
                            "<a class=\"browse-annotation-marker\" href=\"#annotation-{}\" \
                             title=\"{note}\" aria-label=\"annotation: {note}\">●</a>",
                            attr(&m.id),
                            note = attr(&m.note)
                        ),
                        MarkerKind::Machine => format!(
                            "<a class=\"browse-annotation-marker browse-annotation-marker-machine\" \
                             href=\"#annotation-{}\" title=\"{note}\" \
                             aria-label=\"machine annotation: {note}\">○</a>",
                            attr(&m.id),
                            note = attr(&m.note)
                        ),
                        MarkerKind::Proposal(severity) => format!(
                            "<a class=\"browse-proposal-marker browse-proposal-marker-{severity}\" \
                             href=\"#proposal-{}\" title=\"proposal ({severity}): {note}\" \
                             aria-label=\"proposal ({severity}): {note}\">◇</a>",
                            attr(&m.id),
                            note = attr(&m.note),
                            severity = attr(severity),
                        ),
                    }
                })
                .collect()
        });
        out.push_str(&format!(
            "<span class=\"{class}\" id=\"L{n}\"><a class=\"browse-ln\" \
             href=\"#L{n}\" tabindex=\"-1\">{n}</a>{marks}{html}</span>"
        ));
    }
    out.push_str("</code></pre>");
    out
}

/// Re-open the spans a previous line left dangling: one `<span>` per scope
/// still on the stack, classed exactly as `line_tokens_to_classed_spans`
/// classes its own (each scope atom, prefixed — syntect keeps that mapping
/// private, but it is tiny, and the multi-line test pins ours against real
/// output: the re-opened comment span must carry the same `hl-comment` its
/// opener did).
fn reopen_spans(scopes: &[Scope]) -> String {
    let mut out = String::new();
    for scope in scopes {
        out.push_str("<span class=\"");
        for (i, atom) in scope.build_string().split('.').enumerate() {
            if i > 0 {
                out.push(' ');
            }
            out.push_str(CLASS_PREFIX);
            out.push_str(atom);
        }
        out.push_str("\">");
    }
    out
}

// --- style endpoint ---------------------------------------------------------

/// The stylesheet's one concrete grammar row: the bare [`STYLE_IRI`], no
/// bindings — it is the same stylesheet whatever the roots are.
struct StyleRow;

impl Grammar for StyleRow {
    fn match_iri(&self, iri: &Iri) -> Option<Bindings> {
        (iri.as_str() == STYLE_IRI).then(Bindings::new)
    }

    fn pattern(&self) -> String {
        STYLE_IRI.to_string()
    }
}

/// `urn:repo:style` — the theme stylesheet every classed highlight face binds
/// to. There is no per-root residual to enforce, so the declared wildcard IS the
/// whole check (the kernel baseline runs it before dispatch).
///
/// **Still cacheable, and that is the load-bearing part.** The sheet is now a
/// function of the build AND of the layered `a11y.toml`, and effective expiry
/// propagates from dependencies — so had the config been treated as
/// uncacheable-because-it-reads-a-file, every read of this stylesheet would
/// have become a cold generation (measured at ~1.4ms against ~2µs cached:
/// `cargo run --release --example style_cache`). Instead the representation
/// declares a **golden thread per candidate config file**, including the ones
/// that do not exist yet, so an operator creating `dev-server.a11y.toml`
/// invalidates this too — on a host that watches the config home and cuts those
/// threads. [`Mount::space_watched`] hands the host that watch ([`StyleWatch`]);
/// a host that never starts it has the threads declared and never cut, which
/// costs a restart to pick up an edit and costs nothing else.
fn style_endpoint(app: Option<&str>, home: Option<&Path>) -> FnEndpoint {
    let app = app.map(str::to_string);
    // The HOME, not a parsed config: the threads below promise that cutting one
    // recomputes this sheet, and a closure holding a `Presentation` would hand
    // back the startup config forever. See [`Mount::config_home`].
    let home = home.map(Path::to_path_buf);
    FnEndpoint::new("browse-style", move |_inv: &Invocation<'_>| {
        let app = app.as_deref();
        let home = home.as_deref();
        let config = a11y_config(home, app)?;
        let mut repr = repr_utf8("text/css", style_css(&config)?).cacheable();
        // No config home means no candidate files: nothing to watch, nothing to
        // declare — the same case `a11y_config` already decided is not an error.
        for thread in home
            .map(|home| ikigai_a11y::load::threads_in(home, app))
            .unwrap_or_default()
        {
            repr = repr.depends_on(thread);
        }
        Ok(repr)
    })
    .with_description(style_description())
}

fn style_description() -> Description {
    Description::new("browse-style")
        .title("Highlight stylesheet")
        .summary(
            "The theme stylesheet the classed highlight faces bind to — urn:repo:style, \
             text/css. The configured light and dark themes (a11y.toml ⊕ {app}.a11y.toml, \
             defaulting to InspiredGithub and Base16OceanDark), each inside its OWN \
             @media (prefers-color-scheme: …) block: one stylesheet, both schemes, neither \
             able to outrank the other by specificity. Every colour below the configured \
             contrast floor (default 4.5:1, WCAG AA) is lifted to its own theme's default \
             foreground — repaired in-palette, nothing invented. Every rule targets the \
             hl- classes the html faces emit, plus an unconditional .hl-code floor \
             (foreground/background) their <pre> carries, so a client matching neither \
             scheme still reads. Cacheable, with a golden thread per candidate config file.",
        )
        .verb(Verb::Source)
        .verb(Verb::Meta)
        .requires(CAP_WILDCARD)
        .output("text/css;charset=utf-8")
}

// --- state endpoint ---------------------------------------------------------

struct GitState {
    /// `None` when the root is not a git repository, or on an unborn branch.
    head: Option<String>,
    /// ROOT-relative paths with uncommitted changes, from `git status
    /// --porcelain -z -- .` — only paths under the root, so a root below its
    /// work tree's top never names a path its jail refuses (ledger #736). A
    /// rename keeps its `old -> new` form when both sides are inside.
    dirty: Vec<String>,
    /// Whether the root is inside a git work tree at all.
    git: bool,
}

fn git_state(root: &Path) -> Result<GitState> {
    let root = checkout::Jailed::root(root)?;
    // `-- .` scopes the status to the root (git runs in it, via `-C`); `-z`
    // gives NUL-terminated, UNQUOTED paths, which is what makes them
    // strippable — the quoted form would hide the prefix inside the quote.
    let status = root
        .git(&["status", "--porcelain", "-z", "--", "."])
        .map_err(|e| Error::Endpoint(format!("browse: could not run git: {e}")))?;
    if !status.status.success() {
        let stderr = String::from_utf8_lossy(&status.stderr);
        if stderr.contains("not a git repository") {
            return Ok(GitState {
                head: None,
                dirty: Vec::new(),
                git: false,
            });
        }
        return Err(Error::Endpoint(format!(
            "browse: git status exited {}: {}",
            status.status.code().unwrap_or(-1),
            stderr.trim()
        )));
    }
    if let Some(missing) = root.check_index_rules(true)? {
        return Err(Error::Endpoint(missing));
    }
    // Porcelain paths are relative to the WORK TREE's top, whatever `-C`
    // says; the root's own place in it is `--show-prefix` (`""` at the top,
    // else `sub/dir/`).
    let prefix = root
        .git(&["rev-parse", "--show-prefix"])
        .map_err(|e| Error::Endpoint(format!("browse: could not run git: {e}")))?;
    if !prefix.status.success() {
        return Err(Error::Endpoint(format!(
            "browse: git rev-parse --show-prefix exited {}: {}",
            prefix.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&prefix.stderr).trim()
        )));
    }
    let prefix = String::from_utf8_lossy(&prefix.stdout);
    let prefix = prefix.strip_suffix('\n').unwrap_or(&prefix);
    let dirty = porcelain_z_paths(&String::from_utf8_lossy(&status.stdout), prefix);
    // An unborn branch (init, no commits) has no HEAD — that is `head: None`
    // with `git: true`, distinct from a non-repo.
    let head = root
        .git(&["rev-parse", "HEAD"])
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string());
    Ok(GitState {
        head,
        dirty,
        git: true,
    })
}

/// The root-relative paths of `git status --porcelain -z` output. Each record
/// is `XY path`; a rename or copy (`R`/`C` in either column) is followed by a
/// second record, the ORIGINAL path. A path outside `prefix` is never
/// reported (the pathspec should already exclude it; a rename's origin is the
/// one side it does not scope), and the root itself — wholly untracked — is
/// `./`.
fn porcelain_z_paths(out: &str, prefix: &str) -> Vec<String> {
    let inside = |path: &str| -> Option<String> {
        let rel = path.strip_prefix(prefix)?;
        Some(if rel.is_empty() {
            "./".to_string()
        } else {
            rel.to_string()
        })
    };
    let mut records = out.split('\0').filter(|r| !r.is_empty());
    let mut dirty = Vec::new();
    while let Some(record) = records.next() {
        let (Some(xy), Some(path)) = (record.get(..2), record.get(3..)) else {
            continue;
        };
        let origin = xy.contains(['R', 'C']).then(|| records.next()).flatten();
        let Some(path) = inside(path) else { continue };
        dirty.push(match origin.and_then(inside) {
            Some(from) => format!("{from} -> {path}"),
            None => path,
        });
    }
    dirty
}

fn state_endpoint(roots: &Roots) -> FnEndpoint {
    let held = Arc::clone(roots);
    FnEndpoint::new("browse-state", move |inv: &Invocation<'_>| {
        let (repo, root) = repo_root(inv, &held)?;
        granted(inv, repo)?;
        let state = git_state(root)?;
        match inv.optional_str("as")?.unwrap_or("text/plain") {
            t if t.starts_with("application/json") => {
                let json = serde_json::json!({ "head": state.head, "dirty": state.dirty });
                Ok(repr("application/json", json.to_string()))
            }
            _ => {
                let line = if !state.git {
                    "not a git repository".to_string()
                } else {
                    let head = state.head.as_deref().unwrap_or("unborn");
                    if state.dirty.is_empty() {
                        format!("{head} clean")
                    } else {
                        format!("{head} dirty:{}", state.dirty.len())
                    }
                };
                Ok(repr_utf8("text/plain", line))
            }
        }
    })
    .with_description(state_description())
}

/// `repo` is not an ArgSpec — see [`tree_description`]'s note.
fn state_description() -> Description {
    Description::new("browse-state")
        .title("Repository state (freshness oracle)")
        .summary(
            "The git state of a configured browse root — urn:repo:{repo}:state. One line: \
             the HEAD sha plus `clean` or `dirty:{n}` (or `not a git repository`); \
             as=application/json yields {head, dirty: [paths]} (head null off-git or on an \
             unborn branch; paths root-relative, only those under the root). Deliberately uncacheable: this is the cheap probe other \
             resources key their freshness on.",
        )
        .verb(Verb::Source)
        .verb(Verb::Meta)
        .requires(CAP_WILDCARD)
        .input(
            ArgSpec::new("as")
                .optional()
                .class(XSD_STRING)
                .summary("application/json for the structured form")
                .one_of(["text/plain", "application/json"])
                .default_value("text/plain"),
        )
        .output("text/plain;charset=utf-8")
        .output("application/json")
}

#[cfg(test)]
pub(crate) mod optional_arg_tests {
    use futures::executor::block_on;
    use ikigai_core::{ArgRef, Capability, ContentId, Error, Iri, Kernel, Request, Verb};

    pub(crate) fn check(
        kernel: &Kernel,
        cap: &Capability,
        verb: Verb,
        iri: &str,
        fixed: &[(&str, &str)],
        name: &str,
        valid: &str,
    ) {
        let request = || {
            let mut r = Request::new(verb, Iri::parse(iri).unwrap());
            for (key, value) in fixed {
                r = r.with_arg(*key, ArgRef::Inline(value.as_bytes().to_vec()));
            }
            r
        };
        block_on(kernel.issue(request(), cap))
            .unwrap_or_else(|e| panic!("{iri}, absent {name}: {e}"));
        block_on(kernel.issue(
            request().with_arg(name, ArgRef::Inline(valid.as_bytes().to_vec())),
            cap,
        ))
        .unwrap_or_else(|e| panic!("{iri}, valid {name}: {e}"));
        for value in [
            ArgRef::Inline(vec![0xff]),
            ArgRef::Content(ContentId::of(b"body")),
        ] {
            let error = block_on(kernel.issue(request().with_arg(name, value), cap))
                .expect_err("unreadable argument must be refused");
            match error {
                Error::InvalidArgument {
                    name: actual,
                    detail,
                } => {
                    assert_eq!(actual, name, "{iri}");
                    assert!(
                        !detail.is_empty(),
                        "{iri}: refusal must explain the problem"
                    );
                }
                other => panic!("{iri}, invalid {name}: {other:?}"),
            }
        }
    }
}

// --- tests ------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;
    use ikigai_core::{ArgRef, Capability, Kernel, Request};
    use std::process::Command;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn non_inline_optional_arguments_are_refused() {
        use ikigai_core::ContentId;
        let bindings = Bindings::new();
        let cap = demo_cap();
        for value in [
            ArgRef::Reference(Iri::parse("urn:example:value").unwrap()),
            ArgRef::Content(ContentId::of(b"value")),
        ] {
            for name in ["annotations", "proposals"] {
                let request = Request::new(Verb::Source, Iri::parse("urn:example").unwrap())
                    .with_arg(name, value.clone());
                let inv = Invocation::detached(&request, &bindings, &cap);
                let err = if name == "annotations" {
                    include_annotations(&inv).map(|_| ())
                } else {
                    proposal_severities(&inv).map(|_| ())
                }
                .unwrap_err();
                assert!(
                    matches!(err, Error::InvalidArgument { name: ref actual, ref detail } if actual == name && !detail.is_empty()),
                    "{err:?}"
                );
            }
        }
    }

    #[test]
    fn optional_arguments_on_basic_faces() {
        use crate::optional_arg_tests::check;
        let root = demo_root();
        assert!(Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success());
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        let cap = demo_cap();
        for (iri, name, valid, fixed) in [
            ("urn:repo:demo:tree", "as", "text/html", vec![]),
            ("urn:repo:demo:state", "as", "application/json", vec![]),
            (
                "urn:repo:demo:hash:src/lib.rs",
                "as",
                "application/json",
                vec![],
            ),
            ("urn:repo:demo:file:src/lib.rs", "as", "text/html", vec![]),
            (
                "urn:repo:demo:file:src/lib.rs",
                "annotations",
                "false",
                vec![],
            ),
            ("urn:repo:demo:file:src/lib.rs", "proposals", "", vec![]),
            (
                "urn:repo:demo:file:src/lib.rs",
                "focus",
                "abc",
                vec![("as", "text/html")],
            ),
            ("urn:repo:demo:file:src/lib.rs", "focus", "abc", vec![]),
        ] {
            check(&k, &cap, Verb::Source, iri, &fixed, name, valid);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalid_optional_annotations_are_refused() {
        let k = kernel(vec![("demo".to_string(), demo_root())]);
        let request = Request::new(
            Verb::Source,
            Iri::parse("urn:repo:demo:file:src/lib.rs").unwrap(),
        )
        .with_arg("annotations", ArgRef::Inline(vec![0xff]));
        let err = block_on(k.issue(request, &demo_cap())).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { ref name, .. } if name == "annotations"));
    }

    fn temp_dir() -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ikigai-browse-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A demo root: `src/lib.rs`, `README.md`, `img.png` (binary), and a
    /// file with a space in its name.
    fn demo_root() -> PathBuf {
        let root = temp_dir();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn main() {\n    ()\n}\n").unwrap();
        std::fs::write(root.join("README.md"), "# demo\n").unwrap();
        std::fs::write(root.join("img.png"), [0x89, 0x50, 0x4E, 0x47, 0x00, 0xFF]).unwrap();
        std::fs::write(root.join("hello world.txt"), "hi\n").unwrap();
        root
    }

    fn kernel(roots: Vec<(String, PathBuf)>) -> Kernel {
        Kernel::new(Arc::new(space(roots)))
    }

    fn source(
        kernel: &Kernel,
        iri: &str,
        args: &[(&str, &str)],
        cap: &Capability,
    ) -> Result<Representation> {
        let mut request = Request::new(Verb::Source, Iri::parse(iri).unwrap());
        for (k, v) in args {
            request = request.with_arg(*k, ArgRef::Inline(v.as_bytes().to_vec()));
        }
        block_on(kernel.issue(request, cap))
    }

    fn body(repr: &Representation) -> String {
        String::from_utf8_lossy(&repr.bytes).into_owned()
    }

    fn demo_cap() -> Capability {
        Capability::scoped(["urn:cap:browse:read:demo"])
    }

    #[test]
    fn tree_plain_lists_name_kind_size_dirs_first() {
        let root = demo_root();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        let out = source(&k, "urn:repo:demo:tree", &[], &demo_cap()).unwrap();
        assert_eq!(out.repr_type.media_type, "text/plain");
        let text = body(&out);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "src\tdir\t-", "{text}");
        assert!(lines.contains(&"README.md\tfile\t7"), "{text}");
        assert!(lines.contains(&"img.png\tfile\t6"), "{text}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn tree_resolves_subdirectories_and_unknown_repo_is_a_clean_miss() {
        let root = demo_root();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        let out = source(&k, "urn:repo:demo:tree:src", &[], &demo_cap()).unwrap();
        assert!(body(&out).contains("lib.rs\tfile"), "{}", body(&out));

        // An unconfigured {repo} never matches the grammar: the kernel reports
        // Unresolved (a miss that other mounted spaces could still answer),
        // not an error from this module.
        let err = source(&k, "urn:repo:nope:tree", &[], &Capability::root()).unwrap_err();
        assert!(matches!(err, Error::Unresolved(_)), "{err:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_jail_rejects_traversal_and_absolute_paths() {
        let root = demo_root();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        // `..` (encoded so the IRI parses) — rejected lexically.
        let err = source(
            &k,
            "urn:repo:demo:tree:%2E%2E/escape",
            &[],
            &Capability::root(),
        )
        .unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
        // An absolute path — rejected lexically.
        let err = source(
            &k,
            "urn:repo:demo:file:%2Fetc/passwd",
            &[],
            &Capability::root(),
        )
        .unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_cannot_escape_the_root_even_at_full_authority() {
        let root = demo_root();
        let outside = temp_dir();
        std::fs::write(outside.join("secret.txt"), "hidden").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        // Listing through the link escapes the canonical root — denied.
        let err = source(&k, "urn:repo:demo:tree:link", &[], &Capability::root()).unwrap_err();
        assert!(matches!(err, Error::Endpoint(_)), "{err:?}");
        // Reading a file through it, likewise.
        let err = source(
            &k,
            "urn:repo:demo:file:link/secret.txt",
            &[],
            &Capability::root(),
        )
        .unwrap_err();
        assert!(matches!(err, Error::Endpoint(_)), "{err:?}");
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&outside).ok();
    }

    /// Every `hx-get` value in `html`, entity-decoded the way a browser
    /// decodes an attribute before htmx reads it.
    fn hx_gets(html: &str) -> Vec<String> {
        html.split("hx-get=\"")
            .skip(1)
            .map(|rest| {
                rest[..rest.find('"').unwrap()]
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&quot;", "\"")
                    .replace("&amp;", "&")
            })
            .collect()
    }

    /// Ledger #736: `iri_encode` keeps `&` literal (it is IRI-legal), so an
    /// IRI interpolated into an attribute UNESCAPED is entity-decoded by the
    /// browser into a different IRI — a file named `a&lt;b.rs` got a row
    /// whose `hx-get` requests `a<b.rs`. Every navigation affordance that
    /// names a path must survive the decode. The tree row case is the
    /// review-value experiment's reproduction (ledger #723), failing on
    /// 0b1ec3e.
    #[test]
    fn hx_get_attributes_name_the_resource_they_list() {
        let (dir, file) = ("d&amp;e", "a&lt;b.rs");
        let rel = format!("{dir}/{file}");
        let entries = vec![
            Entry {
                name: file.to_string(),
                kind: Kind::File,
                size: None,
                to_dir: false,
            },
            Entry {
                name: "sub&gt;".to_string(),
                kind: Kind::Dir,
                size: None,
                to_dir: false,
            },
        ];
        let pages = [
            ("tree", tree_html("demo", dir, &entries, true, true)),
            ("crumbs", crumbs_html("demo", &format!("{rel}/x"))),
            (
                "explain button",
                explain_button("demo", &rel, "?", None, ""),
            ),
            ("explain menu", explain::menu_html("demo", &rel)),
            ("review button", review::review_button_html("demo", &rel)),
            ("review menu", review::menu_html("demo", &rel)),
            ("findings link", finding::findings_link_html("demo", &rel)),
        ];
        for (what, html) in &pages {
            let gets = hx_gets(html);
            assert!(!gets.is_empty(), "{what}: no hx-get in {html}");
            for get in &gets {
                assert!(
                    !get.contains("a<b") && !get.contains("d&e") && !get.contains("sub>"),
                    "{what}: hx-get decodes to another resource: {get:?} in {html}"
                );
            }
        }
        let tree = hx_gets(&pages[0].1);
        let wanted = format!("/k/source {} as=text/html", file_iri("demo", &rel));
        assert!(tree.contains(&wanted), "the file row: {tree:?}");
        let crumbs = hx_gets(&pages[1].1);
        let wanted = format!("/k/source {} as=text/html", tree_iri("demo", dir));
        assert!(crumbs.contains(&wanted), "the directory crumb: {crumbs:?}");
    }

    /// Ledger #1813: browse escapes through `ikigai_fn::html`, so `'` is
    /// escaped too (a value is safe inside a single-quoted attribute) and a C0
    /// control is U+FFFD in text. `iri_encode` keeps `'` literal (a sub-delim),
    /// so the row's `hx-get` carries it escaped and still decodes to the IRI.
    #[test]
    fn a_name_with_an_apostrophe_or_a_control_is_escaped_by_the_shared_rule() {
        let entries = vec![Entry {
            name: "it's\u{1}.rs".to_string(),
            kind: Kind::File,
            size: None,
            to_dir: false,
        }];
        let html = tree_html("demo", "", &entries, false, true);
        assert!(html.contains(">it&#39;s\u{FFFD}.rs</button>"), "{html}");
        assert!(!html.contains("it's"), "{html}");
        let iri = file_iri("demo", "it's\u{1}.rs");
        assert_eq!(iri, "urn:repo:demo:file:it's%01.rs");
        assert!(
            html.contains("hx-get=\"/k/source urn:repo:demo:file:it&#39;s%01.rs as=text/html\""),
            "{html}"
        );
    }

    #[test]
    fn tree_hides_pull_requests_without_gh_capability() {
        let root = demo_root();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        for iri in ["urn:repo:demo:tree", "urn:repo:demo:tree:src"] {
            let html = body(&source(&k, iri, &[("as", "text/html")], &demo_cap()).unwrap());
            assert!(!html.contains("browse-recent-prs"), "{html}");
            assert!(!html.contains("pull requests"), "{html}");
        }
        // The pre-split spelling is not the gate: ikigai-repo 0.6.0 refuses
        // `urn:cap:exec:gh`, so a section it would load must not be offered.
        let old = Capability::scoped(["urn:cap:browse:read:demo", "urn:cap:exec:gh"]);
        for iri in ["urn:repo:demo:tree", "urn:repo:demo:tree:src"] {
            let html = body(&source(&k, iri, &[("as", "text/html")], &old).unwrap());
            assert!(!html.contains("browse-recent-prs"), "{html}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tree_pull_request_roots_preserve_lazy_sections_only_where_enabled() {
        let root = demo_root();
        let cap = Capability::scoped(["urn:cap:browse:read:demo", "urn:cap:exec:read:gh"]);
        for (names, enabled) in [
            (None, true),
            (Some(vec!["demo"]), true),
            (Some(vec!["other"]), false),
            (Some(vec![]), false),
        ] {
            let mount = Mount::new([("demo".to_string(), root.clone())]);
            let mount = match names {
                Some(names) => mount.pull_request_roots(names),
                None => mount,
            };
            let k = Kernel::new(Arc::new(mount.space()));
            for (iri, target, heading) in [
                (
                    "urn:repo:demo:tree",
                    "urn:repo:demo:prs state=all limit=10",
                    "recent pull requests",
                ),
                (
                    "urn:repo:demo:tree:src",
                    "urn:repo:demo:prs:src limit=10",
                    "pull requests touching this directory",
                ),
            ] {
                let html = body(&source(&k, iri, &[("as", "text/html")], &cap).unwrap());
                assert_eq!(html.contains("browse-recent-prs"), enabled, "{html}");
                assert_eq!(html.contains(heading), enabled, "{html}");
                assert_eq!(html.contains("hx-trigger=\"load\""), enabled, "{html}");
                if enabled {
                    assert!(
                        html.contains(&format!(
                            "hx-get=\"/k/source {target} chrome=embed as=text/html\""
                        )),
                        "{html}"
                    );
                } else {
                    assert!(!html.contains("pull requests"), "{html}");
                }
                let html = body(&source(&k, iri, &[("as", "text/html")], &demo_cap()).unwrap());
                assert!(!html.contains("pull requests"), "{html}");
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tree_html_face_navigates_to_children() {
        let root = demo_root();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        let out = source(
            &k,
            "urn:repo:demo:tree",
            &[("as", "text/html")],
            &demo_cap(),
        )
        .unwrap();
        assert_eq!(out.repr_type.media_type, "text/html");
        let html = body(&out);
        // Directory entries hx-get the child tree; files the file face — both
        // into the #browse container (the runbook house style).
        assert!(
            html.contains("hx-get=\"/k/source urn:repo:demo:tree:src as=text/html\""),
            "{html}"
        );
        assert!(
            html.contains("hx-get=\"/k/source urn:repo:demo:file:README.md as=text/html\""),
            "{html}"
        );
        assert!(html.contains("hx-target=\"#browse\""), "{html}");
        // A space in a filename is percent-encoded in the IRI it links.
        assert!(
            html.contains("urn:repo:demo:file:hello%20world.txt"),
            "{html}"
        );
        // Every crumb strip opens with the host-wireable home affordance.
        assert!(
            html.contains("<a class=\"browse-home-link\" href=\"/\""),
            "{html}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// `ttl_str` round-trips every character a `"…"` literal must escape
    /// (ledger #736: the carriage return was dropped, so a CRLF quote's
    /// Turtle face disagreed with the stored value).
    #[test]
    fn ttl_str_round_trips_through_a_turtle_parser() {
        let value = "a \"quote\"\\ back\r\nCRLF\rCR\nLF\ttab é";
        let doc = format!("<urn:s> <urn:p> {} .", ttl_str(value));
        let store = oxigraph::store::Store::new().unwrap();
        store
            .load_from_reader(oxigraph::io::RdfFormat::Turtle, doc.as_bytes())
            .unwrap();
        let quad = store.iter().next().unwrap().unwrap();
        match quad.object {
            oxigraph::model::Term::Literal(l) => assert_eq!(l.value(), value, "{doc}"),
            other => panic!("not a literal: {other}"),
        }
    }

    #[test]
    fn tree_turtle_face_is_valid_and_skolemized() {
        let root = demo_root();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        let out = source(
            &k,
            "urn:repo:demo:tree",
            &[("as", "text/turtle")],
            &demo_cap(),
        )
        .unwrap();
        assert_eq!(out.repr_type.media_type, "text/turtle");
        let ttl = body(&out);
        // The graph parses as Turtle, and every node is a stable IRI — no
        // blank nodes anywhere.
        let triples: Vec<_> = oxttl::TurtleParser::new()
            .for_slice(out.bytes.as_slice())
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap_or_else(|e| panic!("turtle face must parse: {e}\n{ttl}"));
        assert!(!triples.is_empty());
        for t in &triples {
            assert!(!t.subject.to_string().starts_with("_:"), "{ttl}");
            assert!(!t.object.to_string().starts_with("_:"), "{ttl}");
        }
        assert!(
            ttl.contains("<urn:repo:demo:file:README.md> a ik:File"),
            "{ttl}"
        );
        assert!(
            ttl.contains("<urn:repo:demo:tree:src> a ik:Directory"),
            "{ttl}"
        );
        assert!(ttl.contains("ik:byteSize 7"), "{ttl}");
        // The listed directory links its entries.
        assert!(ttl.contains("ik:entry"), "{ttl}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn explain_affordances_render_only_when_the_family_is_mounted() {
        let root = demo_root();
        // A plain space(): no explain family, so no affordance anywhere — a
        // rendered link would dangle.
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        for iri in ["urn:repo:demo:tree", "urn:repo:demo:file:src/lib.rs"] {
            let html = body(&source(&k, iri, &[("as", "text/html")], &demo_cap()).unwrap());
            assert!(!html.contains("browse-explain-link"), "{iri}: {html}");
            // The option menu is part of the same family: an unmounted
            // explain-versions would answer nothing, so the disclosure that
            // fetches it must not render either.
            assert!(!html.contains("browse-explain-menu"), "{iri}: {html}");
            // Review rides the same config, so it is absent for the same
            // reason: `Mount::explain` binds both families or neither.
            assert!(!html.contains("browse-review-link"), "{iri}: {html}");
            assert!(!html.contains("browse-review-menu"), "{iri}: {html}");
        }

        // space_with_explain: the tree face links the directory's explain and
        // each entry's; the file face links its own.
        let store = Arc::new(oxigraph::store::Store::new().unwrap());
        let k = Kernel::new(Arc::new(space_with_explain(
            vec![("demo".to_string(), root.clone())],
            ExplainConfig::new(store),
        )));
        let html = body(
            &source(
                &k,
                "urn:repo:demo:tree",
                &[("as", "text/html")],
                &demo_cap(),
            )
            .unwrap(),
        );
        for target in [
            "hx-get=\"/k/source urn:repo:demo:explain as=text/html\"",
            "hx-get=\"/k/source urn:repo:demo:explain:src as=text/html\"",
            "hx-get=\"/k/source urn:repo:demo:explain:README.md as=text/html\"",
            // …and one option menu for the directory itself, pointing at its
            // versions face. One, not one per row.
            "hx-get=\"/k/source urn:repo:demo:explain-versions as=text/html\"",
        ] {
            assert!(html.contains(target), "missing {target}: {html}");
        }
        assert_eq!(html.matches("browse-explain-menu\"").count(), 1, "{html}");
        // ⚠ And NO review affordance on a directory: the pass is file-grain
        // (findings anchor in text), so a tree-level button would be an
        // affordance whose only possible answer is a typed NotFound.
        assert!(!html.contains("browse-review-link"), "{html}");
        assert!(!html.contains("browse-review-menu"), "{html}");
        let html = body(
            &source(
                &k,
                "urn:repo:demo:file:src/lib.rs",
                &[("as", "text/html")],
                &demo_cap(),
            )
            .unwrap(),
        );
        assert!(
            html.contains("hx-get=\"/k/source urn:repo:demo:explain:src/lib.rs as=text/html\""),
            "{html}"
        );
        // The review button beside it, and its own closed menu — the file face
        // is the only face that carries them.
        for target in [
            "hx-get=\"/k/source urn:repo:demo:review:src/lib.rs as=text/html\"",
            "hx-get=\"/k/source urn:repo:demo:review-options:src/lib.rs as=text/html\"",
        ] {
            assert!(html.contains(target), "missing {target}: {html}");
        }
        assert_eq!(html.matches("browse-review-menu\"").count(), 1, "{html}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn file_raw_face_passes_binary_through_with_a_mapped_type() {
        let root = demo_root();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        let out = source(&k, "urn:repo:demo:file:img.png", &[], &demo_cap()).unwrap();
        assert_eq!(out.repr_type.media_type, "image/png");
        assert_eq!(out.bytes, [0x89, 0x50, 0x4E, 0x47, 0x00, 0xFF]);
        // A known text extension maps and carries a charset.
        let out = source(&k, "urn:repo:demo:file:src/lib.rs", &[], &demo_cap()).unwrap();
        assert_eq!(out.repr_type.media_type, "text/x-rust");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn file_html_face_is_line_anchored() {
        let root = demo_root();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        let out = source(
            &k,
            "urn:repo:demo:file:src/lib.rs",
            &[("as", "text/html")],
            &demo_cap(),
        )
        .unwrap();
        let html = body(&out);
        // Three lines, each anchored: id="L{n}" spans with self-link numbers —
        // the surface S2 annotations will target.
        assert!(html.contains("id=\"L1\""), "{html}");
        assert!(html.contains("id=\"L3\""), "{html}");
        assert!(html.contains("href=\"#L2\""), "{html}");
        // One tab stop for the file, not one per line (ledger #1653): the gutter
        // links are out of the tab order and the pre takes focus to scroll.
        assert!(
            html.contains("href=\"#L2\" tabindex=\"-1\">2</a>"),
            "{html}"
        );
        assert!(
            !html.contains("class=\"browse-ln\" href=\"#L3\">"),
            "every gutter link leaves the tab order: {html}"
        );
        // Highlighted via CLASSES (the rules live in urn:repo:style), never
        // inline styles — the host's color scheme decides, not the markup.
        assert!(
            html.contains("<pre class=\"browse-code hl-code\" tabindex=\"0\">"),
            "{html}"
        );
        assert!(html.contains("class=\"hl-"), "{html}");
        assert!(!html.contains("style=\""), "{html}");
        assert!(!html.contains("color:#"), "{html}");
        // The binary sibling renders a stub, not garbage.
        let out = source(
            &k,
            "urn:repo:demo:file:img.png",
            &[("as", "text/html")],
            &demo_cap(),
        )
        .unwrap();
        assert!(body(&out).contains("binary file"), "{}", body(&out));
        std::fs::remove_dir_all(&root).ok();
    }

    // --- proposals= (ledger #496) -------------------------------------------

    /// The four-line first version of `src/lib.rs`: three findings anchor on
    /// lines that survive the edit below and one on a line that does not.
    const PROPOSED_V1: &str = "fn main() {\n    ()\n}\ngone\n";
    /// What the file is by the time the page is drawn — `gone` is gone, so
    /// its finding orphans and the other three re-anchor.
    const PROPOSED_V2: &str = "fn main() {\n    ()\n}\n";

    /// A demo root whose `src/lib.rs` carries one pending finding per
    /// severity of interest, minted against [`PROPOSED_V1`] and then served
    /// from [`PROPOSED_V2`]. Returns the kernel and the finding ids keyed by
    /// severity word — `orphan` for the second `minor`, whose quote is gone.
    fn proposed_root() -> (PathBuf, Kernel, BTreeMap<&'static str, String>) {
        let root = demo_root();
        let store = Arc::new(Store::new().unwrap());
        let archive = Archive::new(Arc::clone(&store), GraphName::DefaultGraph);
        let hash = annotate::content_hash(PROPOSED_V1.as_bytes());
        let mut ids = BTreeMap::new();
        for (key, severity, quote, note) in [
            ("major", "major", "fn main() {", "no caller anywhere."),
            ("minor", "minor", "    ()", "the unit is implicit."),
            ("info", "info", "}", "closes main."),
            ("orphan", "minor", "gone", "this line will not survive."),
        ] {
            let iri = annotate::mint_pending_finding(
                &archive,
                &file_iri("demo", "src/lib.rs"),
                "demo",
                "src/lib.rs",
                PROPOSED_V1,
                &hash,
                quote,
                note,
                Some(severity),
                "m1",
                "urn:ikigai:browse:review:test",
                None,
                annotate::Surface::File,
            )
            .unwrap();
            let annotate::Mint::Minted(iri) = iri else {
                panic!("the quote anchors in v1: {iri:?}");
            };
            ids.insert(
                key,
                iri.strip_prefix("urn:iki:finding:").unwrap().to_string(),
            );
        }
        std::fs::write(root.join("src/lib.rs"), PROPOSED_V2).unwrap();
        let k = Kernel::new(Arc::new(space_with_annotations(
            vec![("demo".to_string(), root.clone())],
            store,
        )));
        (root, k, ids)
    }

    fn html_of(k: &Kernel, args: &[(&str, &str)]) -> String {
        let mut args = args.to_vec();
        args.push(("as", "text/html"));
        body(&source(k, "urn:repo:demo:file:src/lib.rs", &args, &demo_cap()).unwrap())
    }

    /// ★ `proposals=minor,info` draws exactly those severities and not the
    /// `major`; the default draws none and is byte-identical; an orphan is
    /// counted and listed flagged but drawn at no line; and nothing drawn
    /// claims to be an annotation or offers a decision.
    #[test]
    fn proposals_draws_the_named_severities_and_the_default_draws_none() {
        let (root, k, ids) = proposed_root();
        // Default: not a trace. And the empty list IS the default, byte for
        // byte — a consumer that never heard of the argument and one that
        // passes it empty get the same page.
        let plain = html_of(&k, &[]);
        assert!(!plain.contains("proposal"), "{plain}");
        assert_eq!(plain, html_of(&k, &[("proposals", "")]));
        // The findings ARE in the store — and the default page draws no card
        // for them, as it never did.
        assert!(!plain.contains("browse-finding"), "{plain}");

        let html = html_of(&k, &[("proposals", "minor,info")]);
        let marker = |key: &str| format!("href=\"#proposal-{}\"", ids[key]);
        let card = |key: &str| format!("id=\"proposal-{}\"", ids[key]);
        // Drawn: the minor and the info, at their (re-anchored) lines.
        assert!(html.contains(&marker("minor")), "{html}");
        assert!(html.contains(&marker("info")), "{html}");
        assert!(html.contains(&card("minor")), "{html}");
        assert!(
            html.contains("browse-proposal-marker browse-proposal-marker-minor"),
            "{html}"
        );
        assert!(
            html.contains("browse-proposal-marker browse-proposal-marker-info"),
            "{html}"
        );
        assert!(html.contains("browse-line browse-line-proposed"), "{html}");
        // Not drawn: the major — not asked for, in any form.
        assert!(!html.contains(&marker("major")), "{html}");
        assert!(!html.contains(&card("major")), "{html}");
        assert!(!html.contains("browse-proposal-marker-major"), "{html}");
        // The orphan: counted in the header, listed flagged, no marker.
        assert!(html.contains("proposals (3, 1 orphaned)"), "{html}");
        assert!(!html.contains(&marker("orphan")), "{html}");
        assert!(html.contains(&card("orphan")), "{html}");
        assert!(
            html.contains(&format!(
                "browse-proposal browse-proposal-minor browse-proposal-orphaned\" {}",
                card("orphan")
            )),
            "{html}"
        );
        // What a card carries: the word, the model, the note, the IRI as a
        // link to the finding's own page.
        assert!(
            html.contains("<span class=\"browse-proposal-label\">proposal</span>"),
            "{html}"
        );
        assert!(
            html.contains("<span class=\"browse-proposal-model\">by m1</span>"),
            "{html}"
        );
        assert!(html.contains("the unit is implicit."), "{html}");
        assert!(
            html.contains(&format!(
                "hx-get=\"/k/source urn:iki:finding:{} as=text/html\"",
                ids["minor"]
            )),
            "{html}"
        );
        assert!(
            html.contains("Nothing in this section is published"),
            "{html}"
        );
        // What it must NOT carry: an annotation's class, an annotation's
        // "review by", or the decision form — a proposal is not an
        // annotation and the page decides nothing.
        let proposals = html
            .split("<div class=\"browse-proposals\">")
            .nth(1)
            .unwrap();
        assert!(!proposals.contains("browse-annotation"), "{proposals}");
        assert!(!proposals.contains("review by"), "{proposals}");
        assert!(!proposals.contains("browse-finding"), "{proposals}");
        assert!(!proposals.contains("<form"), "{proposals}");
        assert!(!html.contains("decision="), "{html}");
        // The annotations panel is untouched by the fold: still there, still
        // with its create form, still before the proposals.
        let annotations_at = html.find("<div class=\"browse-annotations\">").unwrap();
        let proposals_at = html.find("<div class=\"browse-proposals\">").unwrap();
        assert!(annotations_at < proposals_at, "{html}");
        // Order and repetition of the words are the caller's: the panel names
        // them as asked, once each.
        let html = html_of(&k, &[("proposals", "info, minor,info")]);
        assert!(html.contains("rated info, minor,"), "{html}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// A word outside the finding contract's set is a typed argument error
    /// naming the set; a store-less mount refuses the argument on every face
    /// rather than drawing nothing.
    #[test]
    fn proposals_rejects_an_unknown_word_and_an_unmounted_store() {
        let (root, k, _) = proposed_root();
        let err = source(
            &k,
            "urn:repo:demo:file:src/lib.rs",
            &[("proposals", "minor,urgent"), ("as", "text/html")],
            &demo_cap(),
        )
        .unwrap_err();
        match err {
            Error::InvalidArgument { name, detail } => {
                assert_eq!(name, "proposals");
                assert!(detail.contains("`urgent`"), "{detail}");
                assert!(
                    detail.contains("critical, major, minor, info, praise"),
                    "{detail}"
                );
            }
            other => panic!("{other:?}"),
        }
        std::fs::remove_dir_all(&root).ok();

        let root = demo_root();
        let bare = kernel(vec![("demo".to_string(), root.clone())]);
        for args in [
            vec![("proposals", "minor"), ("as", "text/html")],
            vec![("proposals", "minor")],
        ] {
            let err =
                source(&bare, "urn:repo:demo:file:src/lib.rs", &args, &demo_cap()).unwrap_err();
            assert!(
                matches!(&err, Error::InvalidArgument { name, .. } if name == "proposals"),
                "{err:?}"
            );
        }
        // And the empty list on a bare mount is still the default: nothing
        // asked, nothing refused.
        source(
            &bare,
            "urn:repo:demo:file:src/lib.rs",
            &[("proposals", "")],
            &demo_cap(),
        )
        .unwrap();
        std::fs::remove_dir_all(&root).ok();
    }

    /// The text face: `proposals=` appends a proposals section (after the
    /// margin notes when `annotations=include` is also asked), with the same
    /// counting and the same drift flags the margin notes carry.
    #[test]
    fn proposals_on_the_text_face_append_a_counted_section() {
        let (root, k, ids) = proposed_root();
        let out = source(
            &k,
            "urn:repo:demo:file:src/lib.rs",
            &[("proposals", "minor")],
            &demo_cap(),
        )
        .unwrap();
        assert_eq!(out.repr_type.media_type, "text/plain");
        let text = body(&out);
        assert!(text.starts_with(PROPOSED_V2), "{text}");
        assert!(
            text.contains("\n--- proposals (2, 1 orphaned) ---\n"),
            "{text}"
        );
        assert!(
            text.contains(&format!(
                "L2 [minor] [re-anchored] [proposed by m1] \"    ()\" -- the unit is \
                 implicit. -- urn:iki:finding:{}",
                ids["minor"]
            )),
            "{text}"
        );
        assert!(
            text.contains("[minor] [orphaned] [proposed by m1] \"gone\""),
            "{text}"
        );
        assert!(!text.contains(&ids["info"]), "{text}");
        assert!(!text.contains("--- annotations"), "{text}");
        // Both folds: annotations first, then proposals, blank-line separated.
        let both = body(
            &source(
                &k,
                "urn:repo:demo:file:src/lib.rs",
                &[("annotations", "include"), ("proposals", "info")],
                &demo_cap(),
            )
            .unwrap(),
        );
        assert!(
            both.contains("--- annotations (0) ---\n\n--- proposals (1) ---\n"),
            "{both}"
        );
        // And the raw face without the argument is still the raw face.
        let raw = source(&k, "urn:repo:demo:file:src/lib.rs", &[], &demo_cap()).unwrap();
        assert_eq!(raw.repr_type.media_type, "text/x-rust");
        assert_eq!(raw.bytes, PROPOSED_V2.as_bytes());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_extended_syntax_set_covers_wide_formats_and_turtle() {
        let syntaxes = syntaxes();
        // Formats the stock syntect set misses, now covered by two-face…
        for ext in ["toml", "ts", "tsx", "dockerfile"] {
            assert!(
                syntaxes.find_syntax_by_extension(ext).is_some(),
                "two-face should cover `{ext}`"
            );
        }
        // …the extensionless well-known name…
        assert!(syntaxes.find_syntax_by_extension("Dockerfile").is_some());
        // …and the embedded house Turtle/TriG definition.
        for ext in ["ttl", "trig"] {
            assert!(
                syntaxes.find_syntax_by_extension(ext).is_some(),
                "the embedded Turtle syntax should cover `{ext}`"
            );
        }
    }

    #[test]
    fn wide_formats_highlight_and_line_anchors_survive() {
        let root = temp_dir();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        std::fs::write(root.join("Dockerfile"), "FROM rust:1\nRUN cargo build\n").unwrap();
        std::fs::write(
            root.join("graph.ttl"),
            "@prefix ik: <https://ikigai-rs.dev/ns#> .\n<urn:x> a ik:File .\n",
        )
        .unwrap();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        for path in ["Cargo.toml", "Dockerfile", "graph.ttl"] {
            let out = source(
                &k,
                &format!("urn:repo:demo:file:{path}"),
                &[("as", "text/html")],
                &demo_cap(),
            )
            .unwrap();
            let html = body(&out);
            // A real syntax matched: the view carries more than one distinct
            // token class (plain-text degradation carries at most one).
            let classes: BTreeSet<&str> = html
                .split("<span class=\"hl-")
                .skip(1)
                .filter_map(|s| s.split('"').next())
                .collect();
            assert!(classes.len() >= 2, "{path} fell back to plain text: {html}");
            // The per-line anchor contract survives the two-face swap.
            assert!(html.contains("id=\"L1\""), "{path}: {html}");
            assert!(html.contains("id=\"L2\""), "{path}: {html}");
            assert!(html.contains("href=\"#L2\""), "{path}: {html}");
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// The per-line rebalance: a construct syntect keeps a span open across
    /// lines (here a Rust block comment) must (a) leave every line's span
    /// structure balanced — the line wrappers ARE the `#L{n}` anchor surface,
    /// an unclosed highlight span would swallow them — and (b) carry its
    /// classes onto the continuation lines via the re-opened spans, pinning
    /// our reimplementation of syntect's scope→class mapping against real
    /// output.
    #[test]
    fn multi_line_constructs_stay_balanced_and_keep_their_classes() {
        let root = temp_dir();
        std::fs::write(root.join("lib.rs"), "/* one\n   two\n*/\nfn x() {}\n").unwrap();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        let html = body(
            &source(
                &k,
                "urn:repo:demo:file:lib.rs",
                &[("as", "text/html")],
                &demo_cap(),
            )
            .unwrap(),
        );
        // Balanced overall…
        assert_eq!(
            html.matches("<span").count(),
            html.matches("</span>").count(),
            "{html}"
        );
        // …and per line: each browse-line chunk closes what it opens.
        for chunk in html.split("<span class=\"browse-line\"").skip(1) {
            let line = chunk.split("<span class=\"browse-line\"").next().unwrap();
            // +1 for the browse-line wrapper itself, closed within the chunk
            // (the next line's wrapper starts a new chunk).
            assert_eq!(
                line.matches("<span").count() + 1,
                line.matches("</span>").count(),
                "unbalanced line: {line}"
            );
        }
        // The comment's classes reach line 2 (only via the re-opened span —
        // no token starts there).
        let line2 = html
            .split("id=\"L2\"")
            .nth(1)
            .and_then(|s| s.split("id=\"L3\"").next())
            .unwrap();
        assert!(line2.contains("hl-comment"), "{line2}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// The stylesheet face: both scheme blocks in one text/css representation,
    /// classed to match the markup, and cacheable.
    ///
    /// It STATES that it has no config home, because the colours below are the
    /// BUILT-IN themes' and nothing else may decide them. Resolved over an
    /// ambient mount this test asserted the defaults while reading the
    /// developer's `a11y.toml`, so setting a theme turned it red — on that
    /// machine only, never on CI.
    #[test]
    fn the_style_face_serves_both_scheme_blocks_and_is_cacheable() {
        let k = styled_kernel(None, None);
        let cap = demo_cap();
        let out = source(&k, STYLE_IRI, &[], &cap).unwrap();
        assert_eq!(out.repr_type.media_type, "text/css");
        let css = body(&out);
        // The unconditional floor the <pre class="… hl-code"> opts into, before
        // either scheme block — a client matching neither still reads.
        let floor = css
            .split("@media")
            .next()
            .expect("there is text before the first media block");
        assert!(floor.contains(".hl-code {"), "{css}");
        assert!(floor.contains("background-color: #ffffff"), "{css}");
        // Each theme inside its OWN block: light (InspiredGitHub's white page)…
        let light = css
            .split("@media (prefers-color-scheme: light) {")
            .nth(1)
            .expect("the light block exists");
        assert!(light.contains("background-color: #ffffff"), "{css}");
        // …and dark (base16-ocean.dark's slate).
        let dark = css
            .split("@media (prefers-color-scheme: dark) {")
            .nth(1)
            .expect("the dark block exists");
        assert!(dark.contains(".hl-code {"), "{css}");
        assert!(dark.contains("background-color: #2b303b"), "{css}");
        // Scope rules target the same prefix the markup emits.
        assert!(css.contains(".hl-comment"), "{css}");
        // Cacheable: the second resolution is a cache hit.
        let request = Request::new(Verb::Source, Iri::parse(STYLE_IRI).unwrap());
        assert!(k.is_cached(&request, &cap), "the stylesheet should cache");
        // No browse grant at all ⇒ denied by the kernel baseline, like every
        // other browse action.
        let unrelated = Capability::scoped(["urn:cap:unrelated"]);
        let err = source(&k, STYLE_IRI, &[], &unrelated).unwrap_err();
        assert!(matches!(err, Error::Denied(_)), "{err:?}");
    }

    /// The LAYOUT face beside it: one `text/css` representation of the
    /// `browse-*` rules, cacheable, and behind the same grant every other
    /// browse action is.
    ///
    /// ★ The rules it carries are pinned against the MARKUP by
    /// `layout::tests::every_emitted_class_is_styled`; what is checked here is
    /// that a door can actually GET them — the failure ledger #441 recorded was
    /// not a missing rule but a missing resource.
    #[test]
    fn the_layout_face_serves_the_browse_rules_and_is_cacheable() {
        let k = styled_kernel(None, None);
        let cap = demo_cap();
        let out = source(&k, layout::LAYOUT_IRI, &[], &cap).unwrap();
        assert_eq!(out.repr_type.media_type, "text/css");
        let css = body(&out);
        // A sample of each region, so a sheet gutted to a stub fails here.
        for rule in [
            ".browse-entries{",
            ".browse-crumbs{",
            ".browse-actions{",
            ".browse-annotate{",
            ".browse-review-menu-panel",
            ".browse-recent-prs{",
        ] {
            assert!(css.contains(rule), "the layout sheet lost `{rule}`: {css}");
        }
        // ★ It carries NO `hl-` rule: the syntax theme is the other resource,
        // and a door links both. A sheet that started highlighting would make
        // the two IRIs fight over one cascade.
        assert!(
            !css.contains(".hl-"),
            "the layout sheet is not the theme: {css}"
        );
        // The one behavioural rule, keyed on what the DOOR states.
        assert!(
            css.contains("[data-browse-posture=\"read-only\"] .browse-annotate{display:none}"),
            "{css}"
        );
        // Cacheable: the second resolution is a cache hit.
        let request = Request::new(Verb::Source, Iri::parse(layout::LAYOUT_IRI).unwrap());
        assert!(k.is_cached(&request, &cap), "the layout sheet should cache");
        let unrelated = Capability::scoped(["urn:cap:unrelated"]);
        let err = source(&k, layout::LAYOUT_IRI, &[], &unrelated).unwrap_err();
        assert!(matches!(err, Error::Denied(_)), "{err:?}");
    }

    /// A kernel whose mount STATES its config home — the only form a test that
    /// resolves [`STYLE_IRI`] may use. Resolving it over an ambient mount asserts
    /// against whatever `a11y.toml` the developer's machine happens to hold, and
    /// that is a trap rather than a nuisance: CI has no config home, so the suite
    /// stays green there and turns red only on the machine of someone who uses
    /// the feature this crate ships, during unrelated work, looking like a
    /// regression they caused.
    ///
    /// No roots: the stylesheet is root-independent (one concrete grammar row),
    /// and `demo_cap`'s grant sits under the wildcard the style action declares.
    ///
    /// `home` is an `Option` because "this machine has NO config home" is a state
    /// a test must be able to STATE. It is CI's state, and a developer's machine
    /// can otherwise never reproduce it.
    fn styled_kernel(app: Option<&str>, home: Option<PathBuf>) -> Kernel {
        let mut mount = Mount::new(Vec::<(String, PathBuf)>::new()).config_home(home);
        if let Some(app) = app {
            mount = mount.app(app);
        }
        Kernel::new(Arc::new(mount.space()))
    }

    /// The stylesheet under the BUILT-IN defaults — never this machine's
    /// `a11y.toml`. A developer who has configured a different theme must not
    /// change what these tests measure, and CI (which has no config home
    /// contents) must measure the same thing they do.
    fn default_css() -> String {
        style_css(&ikigai_a11y::Presentation::default()).expect("the default themes generate CSS")
    }

    /// The two scheme blocks' inner text, light first.
    fn scheme_blocks(css: &str) -> (String, String) {
        let (light, dark) = css
            .split_once("@media (prefers-color-scheme: dark) {")
            .expect("the dark block exists");
        let light = light
            .split_once("@media (prefers-color-scheme: light) {")
            .expect("the light block exists")
            .1;
        (light.to_string(), dark.to_string())
    }

    /// A scheme block's own ground and foreground: the `.hl-code` base rule the
    /// theme generated, read back OUT of the sheet rather than restated beside
    /// it — so a retuned theme carries the baseline with it instead of turning
    /// every assertion about the floor into a chore.
    fn base_colours(block: &str) -> (ikigai_a11y::Rgba, ikigai_a11y::Rgba) {
        let decls = block
            .split_once(".hl-code {")
            .and_then(|(_, rest)| rest.split_once('}'))
            .map(|(decls, _)| decls)
            .expect("the block declares .hl-code");
        let value = |prop: &str| {
            decls
                .lines()
                .map(str::trim)
                // `color` cannot match `background-color: …`: the prefix is
                // anchored at the start of the trimmed declaration.
                .find_map(|line| line.strip_prefix(prop))
                .map(|rest| rest.trim_start_matches(':').trim().trim_end_matches(';'))
                .and_then(|value| ikigai_a11y::Rgba::parse(value).ok())
                .unwrap_or_else(|| panic!("the .hl-code rule declares {prop}: {decls}"))
        };
        (value("background-color"), value("color"))
    }

    /// The colour a browser paints on an element carrying exactly `classes`,
    /// given one scheme block: among the selectors that APPLY (every class in
    /// the selector is on the element), the one with the most classes wins and
    /// source order breaks ties. That is the CSS cascade minus the parts syntect
    /// never emits — and it is what the old substring assertions only stood in
    /// for. Asserting on the winning rule catches a regression that adds a more
    /// specific, worse rule, which a `contains` cannot.
    fn cascade_colour(block: &str, classes: &[&str]) -> Option<String> {
        // syntect writes a banner comment; a brace inside it is not structure.
        let mut stripped = String::new();
        let mut rest = block;
        while let Some((before, after)) = rest.split_once("/*") {
            stripped.push_str(before);
            rest = after.split_once("*/").map_or("", |(_, tail)| tail);
        }
        stripped.push_str(rest);

        let mut best: Option<(usize, String)> = None;
        for rule in stripped.split('}') {
            let Some((selectors, body)) = rule.split_once('{') else {
                continue;
            };
            let Some(colour) = body
                .lines()
                .find_map(|line| line.trim().strip_prefix("color:"))
            else {
                continue;
            };
            let colour = colour.trim().trim_end_matches(';').to_string();
            for selector in selectors.split(',') {
                let selector = selector.trim();
                if !selector.starts_with('.') || selector.contains(char::is_whitespace) {
                    continue;
                }
                let parts: Vec<&str> = selector.trim_start_matches('.').split('.').collect();
                if !parts.iter().all(|part| classes.contains(part)) {
                    continue;
                }
                let wins = match &best {
                    Some((count, _)) => parts.len() >= *count,
                    None => true,
                };
                if wins {
                    best = Some((parts.len(), colour.clone()));
                }
            }
        }
        best.map(|(_, colour)| colour)
    }

    /// The invariant that makes a cross-scheme leak structurally impossible: the
    /// ONLY rule outside a scheme block is the floor. A media query adds no
    /// specificity, so any theme rule left at top level competes with the other
    /// theme's rules in the other scheme — and syntect's selectors run to 33
    /// classes, so a leaked rule can be unbeatable. Confinement is the guard;
    /// nothing about specificity needs reasoning about once this holds.
    #[test]
    fn no_theme_rule_sits_outside_a_scheme_block() {
        let css = default_css();
        let floor = css
            .split("@media")
            .next()
            .expect("there is text before the first media block");
        assert_eq!(
            floor.trim(),
            ".hl-code {\n color: #323232;\n background-color: #ffffff;\n}",
            "only the .hl-code floor may sit outside a scheme block — anything \
             else can outrank the other theme in its own scheme"
        );
    }

    /// The exact collision that made parameters unreadable, pinned so it cannot
    /// return: a Rust parameter is `hl-variable hl-parameter`, and the light rule
    /// for it (`#323232`) must live inside the LIGHT block only. Against dark's
    /// `#2b303b` ground that colour is ~1.03:1 contrast — invisible.
    #[test]
    fn the_light_parameter_colour_cannot_reach_the_dark_ground() {
        let css = default_css();
        let (light, dark) = scheme_blocks(&css);
        assert!(
            light.contains(".hl-variable.hl-parameter"),
            "the light theme still styles parameters: {light}"
        );
        assert!(
            !dark.contains("#323232"),
            "the light foreground must not appear anywhere in the dark block: {dark}"
        );
    }

    /// A parameter must read at the dark theme's own foreground, not fall through
    /// to the palette's red — 7.63:1 rather than 3.23:1.
    ///
    /// Until 0.2.12 a hand-written constant supplied that colour for this one
    /// scope. It is now the floor pass's output: the bare `.hl-variable` rule the
    /// parameter falls through to was BELOW the floor, so the pass lifted it to
    /// the theme's own `#c0c5ce`. Same colour, from the theme, without the
    /// constant — and every other sub-floor scope repaired with it.
    #[test]
    fn a_parameter_reads_at_the_theme_s_own_foreground() {
        let css = default_css();
        let (_, dark) = scheme_blocks(&css);
        let colour = cascade_colour(&dark, &["hl-variable", "hl-parameter"])
            .expect("some rule styles a parameter");
        assert_eq!(colour, "#c0c5ce", "the dark theme's own foreground");
        let ratio = ikigai_a11y::ratio(
            ikigai_a11y::Rgba::parse(&colour).expect("a colour"),
            ikigai_a11y::Rgba::parse("#2b303b").expect("a colour"),
        );
        assert!(
            (ratio - 7.63).abs() < 0.01,
            "parameters read at 7.63:1, not {ratio:.2}:1"
        );
    }

    /// The floor rule IS the light theme's own `.hl-code`, derived from the theme
    /// rather than copied out of it — so the drift the old constant needed a test
    /// to catch cannot happen. What is still worth pinning is that
    /// `ground_and_foreground` and syntect's generated `.hl-code` agree about
    /// what the theme's ground and foreground ARE.
    #[test]
    fn the_floor_is_the_light_theme_s_own_base_rule() {
        let css = default_css();
        let floor = css
            .split("@media")
            .next()
            .expect("there is text before the first media block");
        let (light, _) = scheme_blocks(&css);
        let base = light
            .split_once(".hl-code {")
            .and_then(|(_, rest)| rest.split_once('}'))
            .map(|(decls, _)| decls.to_string())
            .expect("the light theme declares .hl-code");
        for decl in base.lines().map(str::trim).filter(|l| !l.is_empty()) {
            assert!(
                floor.contains(decl),
                "the floor has drifted from the light theme's .hl-code: missing {decl:?}"
            );
        }
    }

    /// Adopting the config changes nothing for a machine that has not written
    /// one: `ikigai-a11y`'s defaults ARE the constants this crate hard-coded.
    #[test]
    fn the_defaults_are_the_themes_this_crate_used_to_hard_code() {
        let default = ikigai_a11y::Presentation::default();
        assert_eq!(default.theme.light, "InspiredGithub");
        assert_eq!(default.theme.dark, "Base16OceanDark");
        assert_eq!(default.contrast.min, 4.5, "WCAG AA body text");
    }

    /// The pass ran, and ran to completion: a second pass over either block lifts
    /// nothing more. What it leaves in `unrepaired` is not a bug — those are
    /// rules that repaint their own background, where the theme's foreground
    /// would not clear the floor either and inventing a colour is not the pass's
    /// business. On base16-ocean.dark the leftovers are `.hl-meta.hl-separator`
    /// and `.hl-invalid.hl-illegal` (ledger #1653: this comment used to name the
    /// two git-gutter markers, and a probe found these two), so the test names
    /// them rather than describing them.
    #[test]
    fn the_floor_pass_is_complete_on_both_blocks() {
        let css = default_css();
        let (light, dark) = scheme_blocks(&css);
        for (block, ground, foreground, leftovers) in [
            (&light, "#ffffff", "#323232", &[][..]),
            (
                &dark,
                "#2b303b",
                "#c0c5ce",
                &[".hl-meta.hl-separator", ".hl-invalid.hl-illegal"][..],
            ),
        ] {
            let again = ikigai_a11y::apply_floor(
                block,
                ikigai_a11y::Rgba::parse(ground).expect("a colour"),
                ikigai_a11y::Rgba::parse(foreground).expect("a colour"),
                4.5,
            );
            assert!(
                again.lifted.is_empty(),
                "a second pass found more to lift: {:?}",
                again.lifted
            );
            assert!(again.repairable(4.5), "the theme can repair itself at all");
            let unrepaired: Vec<&str> = again
                .unrepaired
                .iter()
                .map(|finding| finding.selector.as_str())
                .collect();
            assert_eq!(unrepaired, leftovers, "what the pass cannot repair");
        }
    }

    /// ★ Every syntax color clears the floor on the grounds THIS crate paints
    /// under it, not only on the theme's (ledger #1653): an annotated or
    /// targeted line's `--browse-mark` and a proposed line's `--browse-propose`,
    /// each composited over the theme's ground. A rule the floor pass would
    /// lift on a tint has an override scoped to that line, and the gutter's
    /// color clears the floor on the ground and on both tints.
    #[test]
    fn every_syntax_color_clears_the_floor_on_the_line_tints() {
        use ikigai_a11y::{ratio, Rgba};
        let css = default_css();
        let (light, dark) = scheme_blocks(&css);
        let mut overrides = 0;
        for (block, is_dark) in [(&light, false), (&dark, true)] {
            let (ground, foreground) = base_colours(block);
            let gutter = block
                .split_once(".hl-code .browse-ln {\n color: ")
                .and_then(|(_, rest)| rest.split_once(';'))
                .map(|(value, _)| Rgba::parse(value).expect("a hex gutter color"))
                .expect("the block colors the gutter");
            assert_ne!(
                gutter, foreground,
                "the gutter is muted, not the text color"
            );
            assert!(ratio(gutter, ground) >= 4.5, "gutter {gutter} on {ground}");
            for (tint, line) in [
                ("--browse-mark", ".browse-line-annotated"),
                ("--browse-mark", ".browse-line:target"),
                ("--browse-propose", ".browse-line-proposed"),
            ] {
                let tinted = Rgba::parse(layout::palette_value(is_dark, tint).unwrap())
                    .unwrap()
                    .over(ground);
                assert!(
                    ratio(gutter, tinted) >= 4.5,
                    "gutter {gutter} on {tint} {tinted}"
                );
                assert!(
                    ratio(foreground, tinted) >= 4.5,
                    "the theme's own text color {foreground} on {tint} {tinted}"
                );
                // What the pass would lift on this tint, each with its scoped rule.
                for lift in ikigai_a11y::apply_floor(block, tinted, foreground, 4.5).lifted {
                    // A rule that is already a scoped override is the fix itself.
                    if lift.selector.starts_with(".browse-line") {
                        continue;
                    }
                    for selector in lift.selector.split(',') {
                        let scoped = format!("{line} {}", selector.trim());
                        assert!(
                            block.contains(&scoped),
                            "{} at {:.2}:1 on {tint} has no override `{scoped}`",
                            lift.from,
                            lift.ratio
                        );
                        overrides += 1;
                    }
                }
            }
        }
        // The default dark theme is the case axe found; the scan must see it.
        assert!(
            overrides > 0,
            "no color needed an override, so this test checks nothing"
        );
    }

    /// The themes are configuration now, not constants — asserted on a config
    /// value rather than on a file, so the test says what it means without
    /// depending on this machine's config home.
    #[test]
    fn a_configured_theme_reaches_the_stylesheet() {
        let mut config = ikigai_a11y::Presentation::default();
        config.theme.dark = "Nord".to_string();
        let css = style_css(&config).expect("Nord generates CSS");
        let (_, dark) = scheme_blocks(&css);
        assert!(
            dark.contains("background-color: #2e3440"),
            "the dark block is Nord's, not base16-ocean.dark's: {dark}"
        );
        // …and the floor still comes from the LIGHT theme, unchanged.
        assert!(css.starts_with(".hl-code {\n color: #323232;"), "{css}");
    }

    /// A theme name no theme answers to is refused rather than silently
    /// defaulted: an operator who misspells a theme is owed the news.
    #[test]
    fn an_unknown_theme_is_an_error_not_a_fallback() {
        let mut config = ikigai_a11y::Presentation::default();
        config.theme.light = "Base16OceanDrak".to_string();
        assert!(matches!(style_css(&config), Err(Error::Endpoint(_))));
    }

    /// The threads the stylesheet DECLARES — every thread on the answer but the
    /// one the kernel hangs on the answer's own canonical target.
    ///
    /// ⚠ Since `ikigai-core` 0.1.73 the kernel hangs EVERY cacheable answer on
    /// its own target's thread (`urn:repo:style` here), so the raw thread list
    /// grew by one on CI's fresh resolve while a stale local lock still read
    /// the old shape. That thread is the kernel's, not this endpoint's
    /// declaration; filtering it keeps these tests about what browse declares
    /// on either side of that release.
    pub(crate) fn declared_threads(rep: &ikigai_core::Representation) -> Vec<String> {
        rep.threads()
            .iter()
            .map(|t| t.to_string())
            .filter(|t| t != STYLE_IRI)
            .collect()
    }

    /// The stylesheet stays CACHEABLE while depending on the config, and names
    /// every CANDIDATE config file as a golden thread — including one that does
    /// not exist, so an operator creating an override invalidates the sheet on a
    /// host that watches the config home. An uncacheable config here would have
    /// made every read a cold generation (~1.4ms against ~2µs).
    #[test]
    fn the_stylesheet_is_cacheable_and_declares_the_config_files() {
        let home = temp_dir();
        let k = styled_kernel(Some("browse-test"), Some(home.clone()));
        let rep = block_on(k.issue(
            Request::new(Verb::Source, Iri::parse(STYLE_IRI).unwrap()),
            &demo_cap(),
        ))
        .expect("the stylesheet resolves");
        assert_eq!(rep.expiry, ikigai_core::Expiry::Never, "cacheable");
        let threads = declared_threads(&rep);
        // The shared layer and the app one, in that order — under the home this
        // test STATED, so the exact files can be named. Neither exists in the
        // scratch home, and that is the assertion: an operator CREATING an
        // override must invalidate the sheet, so the candidate is declared
        // before it is written.
        assert_eq!(threads.len(), 2, "{threads:?}");
        for (thread, file) in threads.iter().zip(["a11y.toml", "browse-test.a11y.toml"]) {
            let expected = home.join(file);
            assert!(
                thread.ends_with(&expected.display().to_string()),
                "expected a thread on {}, got {thread}",
                expected.display()
            );
        }
        assert!(String::from_utf8_lossy(&rep.bytes).starts_with(".hl-code {"));
        std::fs::remove_dir_all(&home).ok();
    }

    /// A mount that states it has NO config home: the built-in defaults render
    /// and nothing is declared to watch.
    ///
    /// This is CI's shape, and before the mount could state it the suite covered
    /// it only by accident — on a developer's machine the branch never ran, and
    /// on CI it was the only branch that ran. Now both are asserted in one place
    /// by every machine.
    #[test]
    fn a_mount_with_no_config_home_watches_nothing_and_serves_the_defaults() {
        let k = styled_kernel(Some("browse-test"), None);
        let rep = block_on(k.issue(
            Request::new(Verb::Source, Iri::parse(STYLE_IRI).unwrap()),
            &demo_cap(),
        ))
        .expect("the stylesheet resolves without a config home");
        assert_eq!(rep.expiry, ikigai_core::Expiry::Never, "still cacheable");
        assert!(
            declared_threads(&rep).is_empty(),
            "nothing to watch, nothing declared"
        );
        assert_eq!(String::from_utf8_lossy(&rep.bytes), default_css());
    }

    /// The configured contrast floor REACHES the stylesheet — asserted as the
    /// mechanism, not as a colour count.
    ///
    /// `contrast.min` is the one key this machine's real `a11y.toml` sets, and
    /// it currently sets it to the DEFAULT — which is the only reason the suite
    /// was green. Raising it to 7.0 took the generated sheet from 22 distinct
    /// colours to 14, same byte length, entirely different content, with every
    /// test still passing. Those counts are not what is pinned here: 22 and 14
    /// are today's numbers and a test holding them becomes a chore the first
    /// time a theme is retuned. What is pinned is that the sheet SATISFIES the
    /// floor it was generated under — the floor pass, re-run at the raised floor
    /// over the bytes the endpoint served, finds nothing left to lift.
    ///
    /// End to end through the kernel from a seeded `a11y.toml`, because the gap
    /// was in the WIRING: every link from the file to `apply_floor`'s `min`
    /// argument lies inside what this resolves.
    #[test]
    fn a_raised_contrast_floor_reaches_the_stylesheet() {
        // WCAG AAA: legal in a11y.toml, and above the 4.5 default.
        const STRICT: f64 = 7.0;
        let home = temp_dir();
        std::fs::write(
            home.join("a11y.toml"),
            format!("[contrast]\nmin = {STRICT:.1}\n"),
        )
        .unwrap();
        let k = styled_kernel(None, Some(home.clone()));
        let css = body(&source(&k, STYLE_IRI, &[], &demo_cap()).unwrap());
        let (light, dark) = scheme_blocks(&css);
        for (scheme, block) in [("light", &light), ("dark", &dark)] {
            let (ground, foreground) = base_colours(block);
            let again = ikigai_a11y::apply_floor(block, ground, foreground, STRICT);
            assert!(
                again.lifted.is_empty(),
                "the configured {STRICT}:1 floor did not reach the {scheme} block \
                 — {:?} still sit below it",
                again.lifted
            );
        }
        // …and that is not vacuously true: the sheet generated at the DEFAULT
        // floor does NOT clear 7:1. base16-ocean.dark was never built to, which
        // is what this machine's a11y.toml records trying and reverting.
        let default = default_css();
        let (_, dark) = scheme_blocks(&default);
        let (ground, foreground) = base_colours(&dark);
        assert!(
            !ikigai_a11y::apply_floor(&dark, ground, foreground, STRICT)
                .lifted
                .is_empty(),
            "the default sheet already clears {STRICT}:1, so this test no longer \
             proves a raised floor reached anything — raise STRICT, or state a \
             control theme that does not clear it"
        );
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn a_percent_encoded_path_resolves() {
        let root = demo_root();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        let out = source(&k, "urn:repo:demo:file:hello%20world.txt", &[], &demo_cap()).unwrap();
        assert_eq!(body(&out), "hi\n");
        std::fs::remove_dir_all(&root).ok();
    }

    /// `git -C dir` with a throwaway identity, asserting success.
    fn run_git(dir: &Path, args: &[&str]) {
        let mut all = vec![
            "-C",
            dir.to_str().unwrap(),
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
        ];
        all.extend(args);
        let out = Command::new("git").args(&all).output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn state_tracks_commits_and_dirt() {
        let root = temp_dir();
        std::fs::write(root.join("a.txt"), "one\n").unwrap();
        run_git(&root, &["init"]);
        run_git(&root, &["add", "a.txt"]);
        run_git(&root, &["commit", "-m", "first"]);
        let k = kernel(vec![("demo".to_string(), root.clone())]);

        let clean = body(&source(&k, "urn:repo:demo:state", &[], &demo_cap()).unwrap());
        assert!(clean.ends_with(" clean"), "{clean}");
        let head1 = clean.split_whitespace().next().unwrap().to_string();
        assert_eq!(head1.len(), 40, "{clean}");

        // Dirty the tree: the digest counts it and the JSON face names it.
        std::fs::write(root.join("a.txt"), "two\n").unwrap();
        let dirty = body(&source(&k, "urn:repo:demo:state", &[], &demo_cap()).unwrap());
        assert!(dirty.ends_with(" dirty:1"), "{dirty}");
        let json = body(
            &source(
                &k,
                "urn:repo:demo:state",
                &[("as", "application/json")],
                &demo_cap(),
            )
            .unwrap(),
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["head"].as_str().unwrap(), head1, "{json}");
        assert_eq!(parsed["dirty"][0].as_str().unwrap(), "a.txt", "{json}");

        // A new commit moves HEAD and cleans the digest.
        run_git(&root, &["add", "a.txt"]);
        run_git(&root, &["commit", "-m", "second"]);
        let after = body(&source(&k, "urn:repo:demo:state", &[], &demo_cap()).unwrap());
        assert!(after.ends_with(" clean"), "{after}");
        assert_ne!(after.split_whitespace().next().unwrap(), head1, "{after}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// Commit `files` into the work tree at `top`: repository CONTENT, which
    /// anyone who lands a pull request in a served repository controls.
    fn commit_content(top: &Path, files: &[(&str, &str)]) {
        for (rel, content) in files {
            let file = top.join(rel);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, content).unwrap();
        }
        run_git(top, &["add", "-A"]);
        run_git(top, &["commit", "-q", "-m", "content"]);
    }

    /// Ledger #3492 (the class of ikigai-repo PR 31): a root below its work
    /// tree's top whose TRACKED files spell a bare repository (`HEAD`,
    /// `config`, `objects/`, `refs/`). git, discovering from the root, finds no
    /// `.git` there and adopts the root itself, then runs ITS configuration:
    /// here `core.fsmonitor`, a shell command, on `state`'s `git status`. The
    /// host chose the root; a pull request's author chose the command.
    #[test]
    fn an_embedded_bare_repository_in_a_root_runs_none_of_its_config() {
        let top = temp_dir();
        run_git(&top, &["init", "-q"]);
        let marker = top.with_extension("fsmonitor-ran");
        let config = format!(
            "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tworktree = .\n\
             \tfsmonitor = \"touch '{}'; false\"\n",
            marker.display()
        );
        commit_content(
            &top,
            &[
                ("pub/HEAD", "ref: refs/heads/main\n"),
                ("pub/config", &config),
                ("pub/objects/.keep", ""),
                ("pub/refs/.keep", ""),
            ],
        );
        let k = kernel(vec![("pub".to_string(), top.join("pub"))]);
        let cap = Capability::scoped(["urn:cap:browse:read:pub"]);
        let out = source(&k, "urn:repo:pub:state", &[], &cap);
        let ran = marker.exists();
        std::fs::remove_file(&marker).ok();
        std::fs::remove_dir_all(&top).ok();
        assert!(
            !ran,
            "state ran the embedded repository's core.fsmonitor: {:?}",
            out.as_ref().map(body)
        );
        assert!(
            matches!(out, Err(Error::Endpoint(_))),
            "{:?}",
            out.map(|r| body(&r))
        );
    }

    /// A root BELOW its work tree's top (ledger #736): `state` reports only
    /// paths under the root, root-relative, never a dirty path outside it —
    /// which the root's jail refuses to serve. Ported from the review-value
    /// experiment's reproduction (ledger #723), which failed on 0b1ec3e.
    #[test]
    fn state_reports_only_paths_inside_the_root() {
        let top = temp_dir();
        run_git(&top, &["init"]);
        std::fs::write(top.join("outside.txt"), "committed\n").unwrap();
        let sub = top.join("pub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("a.rs"), "fn a() {}\n").unwrap();
        std::fs::write(sub.join("old.rs"), "fn old() {}\n").unwrap();
        run_git(&top, &["add", "."]);
        run_git(&top, &["commit", "-m", "first"]);
        // Dirt on both sides of the root's edge.
        std::fs::write(top.join("secret-plan.txt"), "outside the root\n").unwrap();
        std::fs::write(top.join("outside.txt"), "changed\n").unwrap();
        std::fs::write(sub.join("a.rs"), "fn a() { 1 }\n").unwrap();
        std::fs::write(sub.join("sp ace.rs"), "fn s() {}\n").unwrap();
        run_git(&top, &["mv", "pub/old.rs", "pub/new.rs"]);
        let k = kernel(vec![("pub".to_string(), sub.clone())]);
        let cap = Capability::scoped(["urn:cap:browse:read:pub"]);

        // The jail refuses the outside file…
        assert!(source(&k, "urn:repo:pub:file:..%2Fsecret-plan.txt", &[], &cap).is_err());
        // …and the state face does not name it either.
        let json = body(
            &source(
                &k,
                "urn:repo:pub:state",
                &[("as", "application/json")],
                &cap,
            )
            .unwrap(),
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        let mut dirty: Vec<&str> = parsed["dirty"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        dirty.sort_unstable();
        assert_eq!(
            dirty,
            ["a.rs", "old.rs -> new.rs", "sp ace.rs"],
            "root-relative, inside only: {json}"
        );
        let line = body(&source(&k, "urn:repo:pub:state", &[], &cap).unwrap());
        assert!(line.ends_with(" dirty:3"), "{line}");
        std::fs::remove_dir_all(&top).ok();
    }

    /// The pure half: porcelain `-z` records, prefix-stripped.
    #[test]
    fn porcelain_records_are_scoped_and_made_root_relative() {
        let out = "R  pub/b.rs\0pub/a.rs\0A  pub/moved.rs\0R  pub/in.rs\0elsewhere.rs\0?? pub/\0 M pub/x y.rs\0";
        assert_eq!(
            porcelain_z_paths(out, "pub/"),
            ["a.rs -> b.rs", "moved.rs", "in.rs", "./", "x y.rs"]
        );
        // At the work tree's top nothing is stripped.
        assert_eq!(porcelain_z_paths(" M a.rs\0", ""), ["a.rs"]);
        // A path outside the prefix is dropped.
        assert!(porcelain_z_paths(" M other/a.rs\0", "pub/").is_empty());
    }

    #[test]
    fn a_non_git_root_still_serves_tree_and_file() {
        let root = demo_root(); // no .git
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        let state = body(&source(&k, "urn:repo:demo:state", &[], &demo_cap()).unwrap());
        assert_eq!(state, "not a git repository");
        let json = body(
            &source(
                &k,
                "urn:repo:demo:state",
                &[("as", "application/json")],
                &demo_cap(),
            )
            .unwrap(),
        );
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed["head"].is_null(), "{json}");
        assert_eq!(parsed["dirty"].as_array().unwrap().len(), 0, "{json}");
        // tree and file are unaffected — future roots (memory, skills dirs)
        // need not be repositories.
        assert!(source(&k, "urn:repo:demo:tree", &[], &demo_cap()).is_ok());
        assert!(source(&k, "urn:repo:demo:file:README.md", &[], &demo_cap()).is_ok());
        std::fs::remove_dir_all(&root).ok();
    }

    /// A string literal broken across source lines without its `\`
    /// continuation carries the next line's indentation into the text
    /// (ledger #736, minor).
    #[test]
    fn the_focus_summary_reads_as_one_sentence() {
        let summary = focus_input().summary;
        assert!(!summary.contains("  "), "{summary:?}");
    }

    #[test]
    fn capability_gates_per_root() {
        let a = demo_root();
        let b = demo_root();
        let k = kernel(vec![
            ("alpha".to_string(), a.clone()),
            ("beta".to_string(), b.clone()),
        ]);
        // A grant naming alpha reads alpha…
        let alpha_only = Capability::scoped(["urn:cap:browse:read:alpha"]);
        assert!(source(&k, "urn:repo:alpha:tree", &[], &alpha_only).is_ok());
        // …and is denied on beta — typed, permanent.
        let err = source(&k, "urn:repo:beta:tree", &[], &alpha_only).unwrap_err();
        assert!(matches!(err, Error::Denied(_)), "{err:?}");
        assert!(!err.is_transient(), "{err:?}");
        // A capability with no browse grant at all is denied by the kernel's
        // baseline (declared = enforced) before the endpoint runs.
        let unrelated = Capability::scoped(["urn:cap:unrelated"]);
        let err = source(&k, "urn:repo:alpha:tree", &[], &unrelated).unwrap_err();
        assert!(matches!(err, Error::Denied(_)), "{err:?}");
        // The literal wildcard is an all-roots grant.
        let all = Capability::scoped([CAP_WILDCARD]);
        assert!(source(&k, "urn:repo:alpha:tree", &[], &all).is_ok());
        assert!(source(&k, "urn:repo:beta:state", &[], &all).is_ok());
        std::fs::remove_dir_all(&a).ok();
        std::fs::remove_dir_all(&b).ok();
    }

    /// Ledger #2281: the body path (what the kernel calls) answers the raw face
    /// as a file-backed body and every other face by the bytes path; collected,
    /// each answer equals what the bytes path (`invoke`) alone answers, its type
    /// and its refusals included.
    #[test]
    fn the_collected_body_equals_the_bytes_answer_on_every_face() {
        struct BytesOnly(FileEndpoint);
        #[async_trait::async_trait]
        impl Endpoint for BytesOnly {
            async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
                self.0.invoke(inv).await
            }
        }
        let root = demo_root();
        std::fs::write(root.join("NOTES"), "no extension, but UTF-8 — ✓\n").unwrap();
        std::fs::write(root.join("blob"), [0x00, 0xC3, 0x28, 0xFF]).unwrap();
        std::fs::write(root.join("empty.txt"), "").unwrap();
        let roots: Roots = Arc::new(BTreeMap::from([("demo".to_string(), root.clone())]));
        let store = Arc::new(oxigraph::store::Store::new().unwrap());
        let archive = Arc::new(Archive::new(store, GraphName::DefaultGraph));
        let mount = |endpoint: Arc<dyn Endpoint>| {
            Kernel::new(Arc::new(bind_family(
                EndpointSpace::new(),
                &roots,
                endpoint,
                None,
                Some("file:{path}"),
            )))
        };
        let body = mount(Arc::new(file_endpoint(&roots, Some(&archive), false)));
        let bytes = mount(Arc::new(BytesOnly(file_endpoint(
            &roots,
            Some(&archive),
            false,
        ))));
        let faces: [&[(&str, &str)]; 5] = [
            &[],
            &[("as", "text/html")],
            &[("annotations", "include")],
            &[("proposals", "minor")],
            &[("annotations", "sometimes")],
        ];
        let paths = [
            "src/lib.rs",
            "README.md",
            "img.png",
            "hello%20world.txt",
            "NOTES",
            "blob",
            "empty.txt",
            "src",
            "missing",
        ];
        let mut raw_bodies = 0;
        for path in paths {
            for args in faces {
                let iri = format!("urn:repo:demo:file:{path}");
                let mut request = Request::new(Verb::Source, Iri::parse(&iri).unwrap());
                for (k, v) in args {
                    request = request.with_arg(*k, ArgRef::Inline(v.as_bytes().to_vec()));
                }
                if let Ok(answer) = block_on(body.issue_body(request.clone(), &demo_cap())) {
                    if matches!(answer.bytes, Body::Replay(_)) {
                        raw_bodies += 1;
                    }
                }
                let streamed = block_on(body.issue(request.clone(), &demo_cap()));
                let buffered = block_on(bytes.issue(request, &demo_cap()));
                match (streamed, buffered) {
                    (Ok(s), Ok(b)) => {
                        assert_eq!(s.repr_type, b.repr_type, "{iri} {args:?}");
                        assert_eq!(s.bytes, b.bytes, "{iri} {args:?}");
                    }
                    (Err(s), Err(b)) => assert_eq!(s.to_string(), b.to_string(), "{iri} {args:?}"),
                    (s, b) => panic!("{iri} {args:?}: body {s:?}, bytes {b:?}"),
                }
            }
        }
        // Every file's raw face (the seven files, not the directory or the
        // missing path) was a file-backed body, not a buffer.
        assert_eq!(raw_bodies, 7);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn describe_declares_argspecs_and_the_wildcard_capability() {
        let root = demo_root();
        let roots: Roots = Arc::new(BTreeMap::from([("demo".to_string(), root.clone())]));
        for (endpoint, wants_path) in [
            (
                Arc::new(tree_endpoint(&roots, false, None)) as Arc<dyn Endpoint>,
                true,
            ),
            (Arc::new(file_endpoint(&roots, None, false)), true),
            (Arc::new(state_endpoint(&roots)), false),
        ] {
            let description = endpoint.describe();
            assert!(
                description.requires.contains(&CAP_WILDCARD.to_string()),
                "{}: requires {:?}",
                description.id,
                description.requires
            );
            let names: Vec<&str> = description.inputs.iter().map(|i| i.name.as_str()).collect();
            assert!(names.contains(&"as"), "{}: {names:?}", description.id);
            assert_eq!(names.contains(&"path"), wants_path, "{}", description.id);
            // `repo` is NOT an ArgSpec: every advertised row fixes the root in
            // its pattern, so declaring a repo argument would demand something
            // no row can substitute. The binding is grammar-injected.
            assert!(!names.contains(&"repo"), "{}: {names:?}", description.id);
        }
        // The annotations arg is offered only when a store is mounted —
        // declaring it on a plain space() would make the manifold over-offer.
        {
            use ikigai_core::Endpoint;
            let bare = file_endpoint(&roots, None, false).describe();
            assert!(!bare.inputs.iter().any(|i| i.name == "annotations"));
            let store = Arc::new(oxigraph::store::Store::new().unwrap());
            let archive = Arc::new(Archive::new(store, GraphName::DefaultGraph));
            let with_store = file_endpoint(&roots, Some(&archive), false).describe();
            let ann = with_store
                .inputs
                .iter()
                .find(|i| i.name == "annotations")
                .expect("declared when the store is mounted");
            assert_eq!(ann.one_of, vec!["include", "true", "false"]);
            // `proposals` rides the same rule: declared only with a store,
            // a LIST (so no one_of — each word is checked against
            // `finding::SEVERITIES` on the way in), and a default that
            // draws nothing, said in the summary in as many words.
            assert!(!bare.inputs.iter().any(|i| i.name == "proposals"));
            let proposals = with_store
                .inputs
                .iter()
                .find(|i| i.name == "proposals")
                .expect("declared when the store is mounted");
            assert!(!proposals.required);
            assert!(proposals.one_of.is_empty());
            assert_eq!(proposals.default.as_deref(), Some(""));
            assert!(
                proposals.summary.contains("draws nothing"),
                "{}",
                proposals.summary
            );
            for word in finding::SEVERITIES {
                assert!(proposals.summary.contains(word), "{}", proposals.summary);
            }
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// The acceptance IS the manifold: every browse family must reach
    /// `select_actions` under an authorizing capability, as per-configured-root
    /// rows, and every templated row must survive the catalog's
    /// probe-expansion (core expands each `{var}` with a placeholder and the
    /// expansion must match the very grammar that owns the row). This is what
    /// 0.2.2 failed: `{repo}`-templated grammars probe-expanded to
    /// `urn:repo:probe:…`, which no configured-root grammar matches, so browse
    /// rows never reached ANY manifold.
    #[test]
    fn the_manifold_offers_per_root_rows_that_survive_probe_expansion() {
        use ikigai_core::ActionQuery;
        let root = demo_root();
        let store = Arc::new(oxigraph::store::Store::new().unwrap());
        let k = Kernel::new(Arc::new(crate::space_with_explain(
            vec![("demo".to_string(), root.clone())],
            crate::ExplainConfig::new(store),
        )));
        // browse grant + a net grant (explain declares urn:cap:net:* too) +
        // annotate (the review pass mints, so it declares that as well; its
        // MENU does not, and is offered on the browse grant alone).
        let cap = Capability::scoped([
            "urn:cap:browse:read:demo",
            "urn:cap:net:localhost",
            "urn:cap:annotate",
        ]);
        let query = ActionQuery {
            capability: Some(&cap),
            ..Default::default()
        };
        let offered: BTreeSet<String> = k
            .select_actions(&query)
            .into_iter()
            .map(|m| m.endpoint)
            .collect();
        for row in [
            "urn:repo:demo:tree",
            "urn:repo:demo:tree:{path}",
            "urn:repo:demo:file:{path}",
            "urn:repo:demo:state",
            "urn:repo:demo:hash",
            "urn:repo:demo:hash:{path}",
            "urn:repo:demo:explain",
            "urn:repo:demo:explain:{path}",
            "urn:repo:demo:explain-versions",
            "urn:repo:demo:explain-versions:{path}",
            "urn:repo:demo:explain-status",
            "urn:repo:demo:explain-status:{path}",
            "urn:repo:demo:review:{path}",
            "urn:repo:demo:review-options:{path}",
            "urn:repo:demo:review-status:{path}",
            "urn:repo:demo:annotations",
            "urn:repo:demo:annotations:{path}",
            "urn:iki:annotation:{id}",
            "urn:repo:style",
            "urn:repo:style:layout",
        ] {
            assert!(
                offered.contains(row),
                "manifold is missing `{row}`; offered: {offered:#?}"
            );
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// What the capability grammar supports at SELECTION time: the browse
    /// actions declare the wildcard offering (`urn:cap:browse:read:*` = "holds
    /// some grant under this prefix"), and the description is per-endpoint —
    /// shared by every root's rows — so a single-root grant is offered ALL
    /// roots' rows. Root scoping is enforced at invoke time (`granted`), not
    /// narrowed per row at selection; a capability with no browse grant at all
    /// sees nothing. Pinned here so the residual over-offer is a documented
    /// fact, not an accident.
    #[test]
    fn selection_offers_wildcard_wide_and_enforcement_scopes_per_root() {
        use ikigai_core::ActionQuery;
        let a = demo_root();
        let b = demo_root();
        let k = Kernel::new(Arc::new(space(vec![
            ("alpha".to_string(), a.clone()),
            ("beta".to_string(), b.clone()),
        ])));
        let offered = |cap: &Capability| -> BTreeSet<String> {
            let query = ActionQuery {
                capability: Some(cap),
                ..Default::default()
            };
            k.select_actions(&query)
                .into_iter()
                .map(|m| m.endpoint)
                .collect()
        };
        // A single-root grant satisfies the wildcard offering, so BOTH roots'
        // rows are offered (invoking beta is still Denied — enforcement is the
        // authority, selection its pre-flight).
        let alpha_only = Capability::scoped(["urn:cap:browse:read:alpha"]);
        let rows = offered(&alpha_only);
        assert!(rows.contains("urn:repo:alpha:tree"), "{rows:#?}");
        assert!(rows.contains("urn:repo:beta:tree"), "{rows:#?}");
        // No browse grant ⇒ no browse rows at all.
        let unrelated = Capability::scoped(["urn:cap:unrelated"]);
        assert!(
            offered(&unrelated)
                .iter()
                .all(|r| !r.starts_with("urn:repo:")),
            "{:#?}",
            offered(&unrelated)
        );
        std::fs::remove_dir_all(&a).ok();
        std::fs::remove_dir_all(&b).ok();
    }

    #[test]
    fn reads_are_uncacheable_live_facts() {
        let root = demo_root();
        let k = kernel(vec![("demo".to_string(), root.clone())]);
        let cap = demo_cap();
        let request = Request::new(Verb::Source, Iri::parse("urn:repo:demo:tree").unwrap());
        block_on(k.issue(request.clone(), &cap)).unwrap();
        assert!(
            !k.is_cached(&request, &cap),
            "S0 reads are live — caching arrives with S1's content-hash keys"
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
