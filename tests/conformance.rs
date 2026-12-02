//! The module recipe as one test: `ikigai-conformance` walks every endpoint
//! [`ikigai_browse::Mount`] binds and reports every violation at once.
//!
//! ## The walk is a remote-code-execution surface, so the opt-out list was
//! written from the CATALOG, not from the first report
//!
//! (conformance PENDING #139/#145.) The suite FIRES every non-opted-out Source
//! under `Capability::root()`, and this crate binds a `git` seam, five `gh`-backed
//! pull-request facades and two LLM derivation endpoints. So the first run here was
//! `kernel.entries()` with no suite at all, followed by
//! `Checks::ARGSPECS | REQUIRES_VERB | NAMES` — the whole static picture (40 of the
//! 40 findings, as it turned out) with **zero invocation** — and only then was
//! anything fired. Nothing below reaches the network or an inference server.
//!
//! ## What is fired, and against what
//!
//! A hermetic scratch tree with one commit, a scratch config home, and an
//! in-memory store. Two deliberate subprocess spawns, both of `git`, both with a
//! fixed argument vector against a directory this test created:
//! [`Scratch::new`]'s `git init` and `urn:repo:demo:state`'s own oracle. That is
//! the same posture `ikigai-repo`'s adoption took, and it is the opposite of
//! #139's hazard: the hazard is a walk spawning a process by SURPRISE, in a tree
//! the test does not own. The `gh`-backed facades are stubs here (see below).
//!
//! The two LLM-derived endpoints (`browse-explain`, `browse-review`) are fired
//! against a **deterministic stub** bound at the configured provider IRIs, rather
//! than opted out as `ikigai-dev-server`'s composing walk had to opt them out.
//! That is the whole reason their `text/turtle` faces are probed here at all —
//! the review pass's `prov:`/`dcterms:` graph had never been under an RDF check.
//!
//! ## The pull-request family, fired against stub facades (ledger #189)
//!
//! The five pull-request endpoints resolve `urn:repo:pr:*` / `urn:repo:log`
//! **through the kernel**, and on a real host those shell out to `gh` (network and
//! GitHub auth). Until ledger #189 they were opted out of the walk whole, which
//! also dropped ENFORCED. They are now fired like every other endpoint, against
//! [`stub_repo`]: the five facades bound IN the fixture, answering canned `gh`
//! output, so the walk reaches their faces and still spawns nothing and opens no
//! socket. [`the_pull_request_family_is_denied_under_no_grants`] stays, for the
//! permanence of the refusal.

//! ## Declarations
//!
//! * No `namespace(..)`. The annotation overlay speaks the W3C Web Annotation Data
//!   Model end to end, and until `ikigai-conformance` 0.8.0 this suite registered
//!   `oa:` so its eleven standard terms were not reported as invented (conformance
//!   PENDING #141: 31 findings of pure noise). 0.8.0 lists `oa:` as well known
//!   (ledger #343), and its `DECLARATIONS` check reported the registration as
//!   accounting for no term, so it is gone.
//! * `required_on_mutating()` — `REQUIRED` drops each required input from the
//!   writes as well as the reads. Every write here lands in the fixture's in-memory
//!   store and the only model the kernel reaches is the stub, so a wrongly accepted
//!   drop mutates scratch state and nothing else.
//! * `opt_out_check("browse-file", Check::Outputs, …)` — the ONE per-rule waiver,
//!   on the one endpoint whose raw face is a pass-through (see
//!   [`the_raw_file_face_serves_the_extension_mapped_type`]). `opt_out` would have
//!   been the wrong lever and this crate knows the cost first-hand: one
//!   legitimately red `VOCABULARY` on `browse-review` took `ENFORCED`, `CACHEABLE`
//!   and `SKOLEM-RDF` off the crate's most security-relevant endpoint for a release
//!   cycle. The waiver names its own removal condition (core PENDING §20) in the
//!   reason string, so it travels into every report rather than living in a comment.
//! * `host_named_space(..)` — every space constructor this crate exports, five of
//!   them: [`ikigai_browse::space`], [`ikigai_browse::space_with_annotations`],
//!   [`ikigai_browse::space_with_explain`], [`Mount::space`] and
//!   [`Mount::space_watched`]. All are HOST-named (ledger #987): each is built
//!   over the roots it is handed, and the `Mount` path also reads the config home,
//!   so only the host knows which instance it holds and a name claimed here would
//!   be a cache claim that is false across hosts. `SPACE-NAME` holds each to
//!   claiming nothing — no `id()`, an anonymous topology root. The walked one is the
//!   very `Arc` the kernel runs over; the other four are built over the same
//!   scratch so the declaration is about the constructor, not a stand-in.
//! * `cacheable("browse-style")` / `cacheable("browse-layout")` — the stylesheets
//!   cache under a config watch or as a build constant. Findings also opt in, but
//!   the populated fixture reads unwatched files and inherits `Expiry::Always`.
//!   Their cache hits and writer cuts are pinned in `finding::tests`.
//! * `body_space(..)` — the same module `Arc` the kernel holds, so `BODIES`
//!   compares `invoke` with collected `invoke_body` and checks the smaller budget
//!   on deterministic Sources (style and layout). Volatile Sources remain explicitly
//!   unprobed with the suite's reason. No module argument declares `reads_body`, so
//!   `BODY-INPUTS` has no transports to compare and needs no content store yet.
//!   [`conforms`] rejects unexpected unprobed checks, including missing body setup.
//! * `check_failures()` — `FAILURES` (conformance 0.10.0, ledger #1546), the default
//!   since 0.11.0, where this call only records the request (DECLARATIONS reports it if
//!   FAILURES is ever subtracted). The six actions that ask a model declare the classes
//!   they can fail with ([`MODEL_FAILURES`]: the classes ikigai-llm 0.16's
//!   `urn:llm:{provider}:ask` declares, passed through with their types kept), and
//!   every failure the walk observes from them must be one the declaration admits; the
//!   file action declares [`FILE_FAILURES`] (ledger #2281).
//!   [`conforms`] reads `failures_seen()` back so that a declaration the walk never
//!   reached cannot read as clean.
//!
//! ## Seeded, so the RDF checks are not vacuous
//!
//! A face over an EMPTY store passes SKOLEM-RDF and VOCABULARY without seeing a
//! triple (conformance PENDING #26/#142): before the seed, `annotation` and
//! `browse-annotations` were clean because one could not resolve and the other
//! served an empty graph. Two annotations are seeded — one the listing faces read,
//! one the `annotation` entry's own fixture binds and the pipeline probe rewrites.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use ikigai_browse::{ExplainConfig, Mount, StyleWatch, CAP_ANNOTATE, CAP_WILDCARD, LAYOUT_IRI};
use ikigai_conformance::{Check, Fixture, SpaceNaming, Suite};
use ikigai_core::{
    ArgRef, Capability, Description, EndpointSpace, Error, Exact, Expiry, FailureClass, Fallback,
    FnEndpoint, Iri, Kernel, ReprType, Representation, Request, Verb,
};
use oxigraph::store::Store;

/// The one configured root every fixture below names.
const ROOT: &str = "demo";

/// The file the annotation fixtures target, and the quote they anchor on.
const TARGET: &str = "urn:repo:demo:file:README.md";
const QUOTE: &str = "A fixture tree.";

/// The annotation the LISTING faces read: seeded, never rewritten by the walk.
const SEED_ID: &str = "seed";
/// The annotation the `annotation` entry's fixture binds: the Source probe reads
/// it and the pipeline probe rewrites its body to the probe's `content`.
const WALK_ID: &str = "walk";

/// The provider IRIs `ExplainConfig`'s defaults ask, bound here to a stub.
const PROVIDERS: [&str; 2] = ["urn:llm:coder:ask", "urn:llm:ask"];

/// The pull-request facades, by description id and one bound IRI each.
const PR_FACADES: [(&str, &str); 5] = [
    ("browse-prs", "urn:repo:demo:prs"),
    ("browse-prs-scoped", "urn:repo:demo:prs:src"),
    ("browse-pr", "urn:repo:demo:pr:1"),
    ("browse-pr-explain", "urn:repo:demo:pr:1:explain"),
    ("browse-pr-review", "urn:repo:demo:pr:1:review"),
];

/// Why `browse-file` waives `OUTPUTS` and nothing else, printed in every report.
///
/// The removal condition is named so the waiver cannot outlive its cause: core
/// PENDING §20 is the pass-through output spelling `Description` does not have.
const RAW_FACE_IS_A_PASS_THROUGH: &str =
    "the raw face serves the file's EXTENSION-mapped type (a property of the path, not \
     of the endpoint); the closed 26-type map cannot be declared because three of them \
     are RDF faces and declaring one makes SKOLEM-RDF/VOCABULARY parse an arbitrary \
     file as a graph. Pinned by hand in \
     `the_raw_file_face_serves_the_extension_mapped_type`; remove this waiver when \
     `Description` grows a pass-through output marker (core PENDING §20)";

/// Every description id this crate binds. A new endpoint without a line here
/// is held to a weaker standard; a listed id that binds nothing is a stale list.
const ENDPOINTS: [&str; 25] = [
    "annotation",
    "browse-annotations",
    "browse-explain",
    "browse-explain-status",
    "browse-explain-versions",
    "browse-file",
    "browse-findings",
    "browse-findings-written",
    "browse-hash",
    "browse-judge",
    "browse-judge-finding",
    "browse-judge-tag",
    "browse-layout",
    "browse-pr",
    "browse-pr-explain",
    "browse-pr-review",
    "browse-prs",
    "browse-prs-scoped",
    "browse-review",
    "browse-review-options",
    "browse-review-status",
    "browse-state",
    "browse-style",
    "browse-tree",
    "finding",
];

// ---------------------------------------------------------------------------
// The fixture: a hermetic tree, a hermetic config home, an in-memory store.
// ---------------------------------------------------------------------------

fn scratch(tag: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ikigai-browse-conformance-{tag}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("scratch directory");
    dir
}

/// A scratch working tree with one commit, and the scratch config home
/// `urn:repo:style` layers its `a11y.toml` within.
///
/// It is a real git repository because `urn:repo:demo:state` is a `git` oracle and
/// a walk that fires it against a non-repository proves only that the error path
/// works. The identity is fixed so nothing here depends on the machine's `.gitconfig`.
struct Scratch {
    tree: PathBuf,
    home: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let tree = scratch("tree");
        std::fs::write(tree.join("README.md"), "# demo\n\nA fixture tree.\n").expect("README.md");
        std::fs::create_dir_all(tree.join("src")).expect("src/");
        // TWO anchorable lines, because the stub answer carries TWO findings:
        // the `finding` entry's Source and Sink fixtures must bind DIFFERENT
        // findings (a decided one is decided), and the queue must still have a
        // PENDING row left after the Sink probe fires — a face over an empty
        // store passes SKOLEM-RDF and VOCABULARY without seeing a triple.
        std::fs::write(
            tree.join("src/lib.rs"),
            "pub fn demo() {}\npub fn other() {}\n",
        )
        .expect("src/lib.rs");
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .args(["-C", tree.to_str().expect("UTF-8 path")])
                .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
                .args(args)
                .output()
                .expect("git is on PATH");
            assert!(out.status.success(), "git {args:?}: {out:?}");
        };
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "conformance"]);
        Scratch {
            tree,
            home: scratch("home"),
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.tree).ok();
        std::fs::remove_dir_all(&self.home).ok();
    }
}

/// A deterministic stand-in for `urn:llm:*:ask`.
///
/// Its one answer is in the review pass's `QUOTE:` / `SEVERITY:` / `NOTE:` grammar,
/// so the same stub drives both derivations: an explanation is whatever text came
/// back, and a review of `src/lib.rs` mints exactly two PENDING FINDINGS from it —
/// never an annotation, which is the point of the family (ledger #444). It declares
/// the same net capability the real module declares, so `ENFORCED` sees the same
/// floor the real composition would.
const STUB_ANSWER: &str = "QUOTE: pub fn demo() {}\nSEVERITY: minor\nNOTE: the fixture \
     model's one note.\nQUOTE: pub fn other() {}\nSEVERITY: info\nNOTE: the fixture model's \
     other note.\n";

fn stub_llm() -> EndpointSpace {
    let mut space = EndpointSpace::new();
    for provider in PROVIDERS {
        space = space.bind(
            Exact::new(provider),
            FnEndpoint::new("stub-llm", |_| {
                Ok(Representation::new(
                    ReprType::new("text/plain").with_param("charset", "utf-8"),
                    STUB_ANSWER.as_bytes().to_vec(),
                ))
            })
            .with_description(
                Description::new("stub-llm")
                    .verb(Verb::Source)
                    .requires("urn:cap:net:*")
                    .output("text/plain;charset=utf-8"),
            ),
        );
    }
    space
}

/// The head commit the stub `pr:view` reports: the archive key of the PR layers.
const STUB_OID: &str = "0123456789abcdef0123456789abcdef01234567";

/// A deterministic stand-in for `ikigai-repo`'s pull-request facades, each
/// answering canned `gh` output in the shape `ikigai-browse` reads (ledger #189):
/// `pr:list` (tab-separated, or `gh`'s JSON with `as=application/json`),
/// `pr:view` (JSON with `headRefOid` and an `author` OBJECT), `pr:diff` (a
/// unified diff that ADDS the line the stub model quotes, so a PR review mints
/// findings on the diff), `pr:files` (one path per line) and `log` (JSON).
///
/// ★ Nothing here spawns a process or opens a socket: the five facades are
/// bound IN the fixture, so the walk fires the pull-request family against them
/// instead of against `gh`. Each declares the grant the real module (ikigai-repo >=
/// 0.6.0) does — `urn:cap:exec:read:gh` for the pr facades, `urn:cap:exec:read:git`
/// for `urn:repo:log` — so the capability that reaches them is the real composition's.
fn stub_repo() -> EndpointSpace {
    const LIST: &str = "1\tAdd demo\tfeature/demo\t2026-10-01T12:00:00Z\n";
    const LIST_JSON: &str = r#"[{"number":1,"title":"Add demo","state":"OPEN","headRefName":"feature/demo","updatedAt":"2026-10-01T12:00:00Z"}]"#;
    const DIFF: &str = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n\
                        @@ -1 +1,2 @@\n+pub fn demo() {}\n pub fn other() {}\n";
    const LOG_JSON: &str = r#"[{"hash":"89abcdef0123456789abcdef0123456789abcdef","author":"Test","date":"2026-09-30T12:00:00Z","subject":"Add other (#1)"}]"#;
    let view = serde_json::json!({
        "number": 1,
        "title": "Add demo",
        "state": "OPEN",
        "isDraft": false,
        "headRefName": "feature/demo",
        "headRefOid": STUB_OID,
        "baseRefName": "main",
        "author": {"login": "fixture", "name": "Fixture", "is_bot": false},
        "updatedAt": "2026-10-01T12:00:00Z",
        "url": "https://example.com/demo/pull/1",
        "body": "Adds demo.",
    })
    .to_string();
    let text = |body: &str| {
        Representation::new(
            ReprType::new("text/plain").with_param("charset", "utf-8"),
            body.as_bytes().to_vec(),
        )
    };
    let json = |body: &str| {
        Representation::new(ReprType::new("application/json"), body.as_bytes().to_vec())
    };
    let mut space = EndpointSpace::new();
    for facade in [
        "urn:repo:pr:list",
        "urn:repo:pr:view",
        "urn:repo:pr:diff",
        "urn:repo:pr:files",
        "urn:repo:log",
    ] {
        let view = view.clone();
        space = space.bind(
            Exact::new(facade),
            FnEndpoint::new("stub-repo", move |inv| {
                let want_json = inv
                    .inline_str("as")
                    .is_ok_and(|a| a.starts_with("application/json"));
                Ok(match facade {
                    "urn:repo:pr:list" if want_json => json(LIST_JSON),
                    "urn:repo:pr:list" => text(LIST),
                    "urn:repo:pr:view" => json(&view),
                    "urn:repo:pr:diff" => text(DIFF),
                    "urn:repo:pr:files" => text("src/lib.rs\n"),
                    _ => json(LOG_JSON),
                })
            })
            .with_description(
                Description::new("stub-repo")
                    .verb(Verb::Source)
                    .requires(if facade == "urn:repo:log" {
                        "urn:cap:exec:read:git"
                    } else {
                        "urn:cap:exec:read:gh"
                    })
                    .output("text/plain;charset=utf-8")
                    .output("application/json"),
            ),
        );
    }
    space
}

/// The kernel the walk runs over, plus the watch `urn:repo:style`'s threads promise.
fn kernel_over(scratch: &Scratch) -> (Kernel, StyleWatch) {
    let (kernel, watch, _space) = mounted(scratch);
    (kernel, watch)
}

/// [`kernel_over`], plus the module's own space by the `Arc` the kernel holds, so
/// `SPACE-NAME` is told about the instance the walk actually ran over.
fn mounted(scratch: &Scratch) -> (Kernel, StyleWatch, Arc<EndpointSpace>) {
    let store = Arc::new(Store::new().expect("in-memory store"));
    // Every model label is pinned: unset, the version tag resolves
    // `urn:llm:{provider}:model` through the kernel, and the stub is an `:ask`.
    let config = ExplainConfig::new(store)
        .file_model_label("fixture")
        .dir_model_label("fixture")
        .review_model_label("fixture")
        .pr_model_label("fixture");
    let (space, watch) = Mount::new([(ROOT.to_string(), scratch.tree.clone())])
        .app("conformance")
        .config_home(Some(scratch.home.clone()))
        .explain(config)
        .space_watched();
    let space = Arc::new(space);
    let kernel = Kernel::new(Arc::new(Fallback::new(vec![
        space.clone(),
        Arc::new(stub_llm()),
        Arc::new(stub_repo()),
    ])));
    (kernel, watch, space)
}

/// The kernel with the two annotations seeded — the state every RDF face reads.
fn seeded(scratch: &Scratch) -> (Kernel, StyleWatch) {
    let (kernel, watch) = kernel_over(scratch);
    seed(&kernel);
    (kernel, watch)
}

/// Seed the two annotations into a kernel built by [`mounted`] or [`kernel_over`].
fn seed(kernel: &Kernel) {
    for id in [SEED_ID, WALK_ID] {
        issue(
            kernel,
            request(
                Verb::Sink,
                &format!("urn:iki:annotation:{id}"),
                &[
                    ("target", TARGET),
                    ("body", "a seeded note"),
                    ("exact", QUOTE),
                ],
            ),
            &Capability::root(),
        )
        .unwrap_or_else(|e| panic!("seeding `{id}`: {e}"));
    }
}

// ---------------------------------------------------------------------------
// The suite
// ---------------------------------------------------------------------------

/// The pending findings the review fixture's pass produced, by id.
///
/// ⚠ The `finding` entry cannot be seeded the way the annotation entry is:
/// **nothing but a review pass mints a finding, deliberately** (there is no
/// creating Sink), and the ids are derived from the pass, the anchor and the
/// quote rather than chosen. So the fixture fires the pass first and reads its
/// own ids back off the queue — which is also a small proof that the queue face
/// serves what the pass wrote.
fn pending_findings(kernel: &Kernel) -> Vec<String> {
    issue(
        kernel,
        request(Verb::Source, "urn:repo:demo:review:src/lib.rs", &[]),
        &Capability::root(),
    )
    .expect("the review pass over the stub model");
    let rows = issue(
        kernel,
        request(
            Verb::Source,
            "urn:repo:demo:findings",
            &[("as", "application/json")],
        ),
        &Capability::root(),
    )
    .expect("the queue face");
    let rows: serde_json::Value =
        serde_json::from_slice(&rows.bytes).expect("the queue's json face parses");
    let ids: Vec<String> = rows
        .as_array()
        .expect("an array of rows")
        .iter()
        .map(|r| r["id"].as_str().expect("every row has an id").to_string())
        .collect();
    assert_eq!(
        ids.len(),
        2,
        "the stub pass mints two findings, so the Source and Sink fixtures differ: {ids:?}"
    );
    ids
}

fn suite(findings: &[String]) -> Suite {
    let suite = Suite::new()
        // Bindings are per ENTRY and the verb on a binding-only fixture is
        // ignored (conformance PENDING #2): one binding per template variable.
        .fixture(Fixture::new("browse-tree", Verb::Source).binding("path", "src"))
        .fixture(Fixture::new("browse-file", Verb::Source).binding("path", "README.md"))
        .fixture(Fixture::new("browse-hash", Verb::Source).binding("path", "README.md"))
        .fixture(Fixture::new("browse-explain", Verb::Source).binding("path", "README.md"))
        .fixture(Fixture::new("browse-explain-versions", Verb::Source).binding("path", "README.md"))
        // The status resources read the path's hash and content, so they need a
        // path that exists — the same files their actions are probed on.
        .fixture(Fixture::new("browse-explain-status", Verb::Source).binding("path", "README.md"))
        .fixture(Fixture::new("browse-review-status", Verb::Source).binding("path", "src/lib.rs"))
        .fixture(Fixture::new("browse-annotations", Verb::Source).binding("path", "README.md"))
        // The review's quote is in `src/lib.rs`, so the pass mints a finding
        // rather than reporting an unanchorable one.
        .fixture(Fixture::new("browse-review", Verb::Source).binding("path", "src/lib.rs"))
        // The menu resource reads neither the tree nor the archive, so any
        // path answers — named anyway, so the walk fires the face this crate
        // means rather than whatever sample the suite would invent.
        .fixture(Fixture::new("browse-review-options", Verb::Source).binding("path", "src/lib.rs"))
        // The judge's quote is in `src/lib.rs`; the stub's answer carries no
        // judge lines, so the verdict is `unsure` — the face is what is probed.
        .fixture(
            Fixture::new("browse-judge", Verb::Source)
                .binding("path", "src/lib.rs")
                .arg("quote", "pub fn demo() {}")
                .arg("claim", "the fixture's claim"),
        )
        // Judging ONE queued finding: the pass above minted it, the stub's
        // answer carries no judge lines (an `unsure` verdict, archived on the
        // finding), and the Exists probe then answers from that archive. The
        // binding is per entry, so both verbs name the same finding.
        .fixture(Fixture::new("browse-judge-finding", Verb::Source).binding("id", &findings[0]))
        // The annotation entry: the Source probe reads `walk`, and the pipeline
        // probe rewrites it (`content` is the body's piped form). `target` and
        // `exact` are per (id, verb), so the Sink gets a call that anchors —
        // the suite's own sample for an `ik:File` input is `urn:example:conformance`,
        // which is not a browse target.
        .fixture(Fixture::new("annotation", Verb::Source).binding("id", WALK_ID))
        .fixture(
            Fixture::new("annotation", Verb::Sink)
                .arg("target", TARGET)
                .arg("exact", QUOTE),
        )
        // The `finding` entry: the Source probe reads one pending finding, and
        // the pipeline probe DECIDES one (its `content` is the human's
        // reason). ⚠ They bind DIFFERENT findings on purpose — a decided
        // finding is decided, and a probe that read one the other had just
        // answered would be walking a state nobody meant to test.
        // The pull-request family (ledger #189), fired against the stub facades:
        // PR 1 is the one the stub lists, views and diffs, and `src` is a path
        // its changed files touch.
        .fixture(Fixture::new("browse-pr", Verb::Source).binding("n", "1"))
        .fixture(Fixture::new("browse-pr-explain", Verb::Source).binding("n", "1"))
        .fixture(Fixture::new("browse-pr-review", Verb::Source).binding("n", "1"))
        .fixture(Fixture::new("browse-prs-scoped", Verb::Source).binding("path", "src"))
        .fixture(Fixture::new("finding", Verb::Source).binding("id", &findings[0]))
        .fixture(
            Fixture::new("finding", Verb::Sink)
                .binding("id", findings.last().expect("two findings"))
                .arg("decision", "decline"),
        )
        // ★ REQUIRED reaches the WRITES too. Every mutating action here lands in
        // the fixture's in-memory store (an annotation, a finding's decision), and
        // the only model the kernel can reach is the stub, so a drop that were
        // wrongly accepted would mutate scratch state and nothing else. That is the
        // condition `Suite::required_on_mutating` asks for, and without it the
        // three required write inputs (`annotation`'s `target` and `exact`,
        // `finding`'s `decision`) are never dropped.
        .required_on_mutating()
        .cacheable("browse-style")
        .cacheable("browse-layout")
        // ★ The layout sheet is a BUILD CONSTANT — no configuration, no
        // derivation, nothing in a running process can change it — so cacheable
        // with an empty thread set is correct rather than a promise nothing
        // keeps. `pure` is the declaration that says so; the theme sheet beside
        // it is the opposite case and carries a thread per candidate config file.
        .pure("browse-layout")
        // ★ ONE check, on ONE endpoint. `opt_out` would have been the wrong lever
        // here and this crate already knows why: it cost `browse-review` ENFORCED,
        // CACHEABLE and SKOLEM-RDF for a release cycle over a single legitimately
        // red VOCABULARY. `browse-file` keeps every other check.
        .opt_out_check("browse-file", Check::Outputs, RAW_FACE_IS_A_PASS_THROUGH)
        // ★ FAILURES (conformance 0.10.0, the default since 0.11; ledger #1546): the six
        // actions that ask a model declare the classes they can fail with
        // (`explain::MODEL_FAILURES`), and every failure the walk observes from them
        // must be one the declaration admits. `conforms` reads the evidence back:
        // a declaration that reached nothing would read as clean too.
        .check_failures();
    suite
}

/// The actions that ask a model, each declaring [`MODEL_FAILURES`] (ikigai-llm 0.16's
/// origin failures, passed through with their types kept).
const ASKS_A_MODEL: [&str; 6] = [
    "browse-explain",
    "browse-judge",
    "browse-judge-finding",
    "browse-pr-explain",
    "browse-pr-review",
    "browse-review",
];

/// What each of [`ASKS_A_MODEL`] declares: the five classes beside the implied
/// `permanent` and `denied`.
const MODEL_FAILURES: [FailureClass; 5] = [
    FailureClass::Transient,
    FailureClass::RetryAfter,
    FailureClass::OverBudget,
    FailureClass::Refused,
    FailureClass::Unknown,
];

/// What the file action declares (ledger #2281, when its raw face became a file-backed
/// body): over-budget past the per-file bound or the run's byte budget, unknown for an I/O
/// error, beside the implied `permanent` (a file changed while read is a `Conflict`) and
/// `denied`.
const FILE_FAILURES: [FailureClass; 2] = [FailureClass::OverBudget, FailureClass::Unknown];

/// The labels the five space constructors are declared under, in declaration order.
const SPACES: [&str; 5] = [
    "Mount::new(roots).explain(config).space_watched()",
    "ikigai_browse::space(roots)",
    "ikigai_browse::space_with_annotations(roots, store)",
    "ikigai_browse::space_with_explain(roots, config)",
    "Mount::new(roots).space()",
];

/// ★ `SPACE-NAME`: every exported space constructor, declared HOST-named.
///
/// None is configuration-free — each takes the roots it serves, and the `Mount`
/// path resolves a config home — so by ledger #987's rule none may name itself,
/// and naming one would be a new public behavior (a cache claim shared by every
/// host that mounts different roots under the same name). The suite holds each to
/// claiming nothing. `walked` is the `Arc` the kernel runs over.
fn declare_spaces(suite: Suite, scratch: &Scratch, walked: Arc<EndpointSpace>) -> Suite {
    let roots = || [(ROOT.to_string(), scratch.tree.clone())];
    let store = || Arc::new(Store::new().expect("in-memory store"));
    let home = Some(scratch.home.clone());
    suite
        .body_space(walked.clone())
        .host_named_space(SPACES[0], walked)
        .host_named_space(SPACES[1], ikigai_browse::space(roots()))
        .host_named_space(
            SPACES[2],
            ikigai_browse::space_with_annotations(roots(), store()),
        )
        .host_named_space(
            SPACES[3],
            ikigai_browse::space_with_explain(roots(), ExplainConfig::new(store())),
        )
        .host_named_space(SPACES[4], Mount::new(roots()).config_home(home).space())
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn iri(s: &str) -> Iri {
    Iri::parse(s.to_string()).unwrap_or_else(|e| panic!("`{s}` is a valid IRI: {e}"))
}

fn request(verb: Verb, target: &str, args: &[(&str, &str)]) -> Request {
    let mut request = Request::new(verb, iri(target));
    for (name, value) in args {
        request = request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec()));
    }
    request
}

fn issue(
    kernel: &Kernel,
    request: Request,
    capability: &Capability,
) -> Result<Representation, Error> {
    futures::executor::block_on(kernel.issue(request, capability))
}

// ---------------------------------------------------------------------------
// The tests
// ---------------------------------------------------------------------------

/// The walk, clean, with the shape it walked pinned.
#[test]
fn conforms() {
    let scratch = Scratch::new();
    let (kernel, _watch, space) = mounted(&scratch);
    seed(&kernel);
    let findings = pending_findings(&kernel);
    let report = declare_spaces(suite(&findings), &scratch, space).run_blocking(&kernel);
    // Printed even when clean (`--nocapture`): the report is the record.
    eprintln!("{report}");
    assert!(report.is_clean(), "{report}");
    // Live working-tree/store reads cannot be compared across independent calls.
    // Everything else must be probed, including both deterministic body readers;
    // losing body_space must fail even when the report has no findings.
    for unprobed in report.unprobed.iter() {
        // This notification Sink has no content input, so the suite cannot fire
        // it. Probe its actual output here instead of leaving OUTPUTS unchecked.
        if unprobed.endpoint == "browse-findings-written" {
            assert_eq!(unprobed.verb, Verb::Sink);
            assert_eq!(unprobed.check, Check::Outputs);
            let listing = issue(
                &kernel,
                request(Verb::Source, "urn:repo:demo:findings", &[]),
                &Capability::root(),
            )
            .unwrap();
            let thread = listing
                .threads()
                .iter()
                .find(|t| {
                    t.as_str()
                        .starts_with("urn:ikigai:browse:findings-written:")
                })
                .expect("the findings notification thread")
                .as_str();
            let ack = issue(
                &kernel,
                request(Verb::Sink, thread, &[]),
                &Capability::root(),
            )
            .unwrap();
            assert_eq!(
                declared_outputs(&kernel, thread),
                BTreeSet::from([bare(&ack.repr_type.media_type)])
            );
            continue;
        }
        let volatile_body = unprobed.check == Check::Bodies
            && !["browse-style", "browse-layout"].contains(&unprobed.endpoint.as_str())
            && unprobed.reason == "uncacheable, time-varying, or volatile answer: independent calls cannot establish method agreement (Suite::live, expiry or CACHEABLE's byte comparison)";
        // Conformance 0.16 rewords this diagnostic for the same unprobed action.
        let unfired_delete = unprobed.endpoint == "annotation"
            && unprobed.verb == Verb::Delete
            && unprobed.check == Check::Outputs
            && unprobed.reason
                == "not probed: mutating action (no content= for the pipeline probe to fire)";
        assert!(
            volatile_body || unfired_delete,
            "unexpected unprobed check: {unprobed:?}\n{report}"
        );
    }

    // The stubs are walked as module endpoints (conformance PENDING #17): this
    // crate's, plus the fixture's two (the model and the pull-request facades).
    assert_eq!(
        report.endpoints,
        ENDPOINTS.len() + 2,
        "the catalog changed; add the id to ENDPOINTS: {report}"
    );
    assert_eq!(
        report.checks.skipped().count(),
        0,
        "every check runs: {report}"
    );
    // ★ Nothing is opted out whole (ledger #189): the pull-request family is
    // walked against the stub facades like every other endpoint.
    assert!(
        report.declared.opted_out.is_empty(),
        "an endpoint is opted out of the walk: {report}"
    );
    // ★ The waiver is EXACTLY one rule on exactly one endpoint — the only thing
    // standing between this report and a whole-suite pass. A second entry appearing
    // here without a line in this test is a rule somebody silenced quietly.
    assert_eq!(
        report
            .declared
            .opted_out_checks
            .iter()
            .map(|o| (o.endpoint.as_str(), o.check))
            .collect::<Vec<_>>(),
        vec![("browse-file", Check::Outputs)],
        "the per-check waiver list changed: {report}"
    );
    // ★ FAILURES compared something: each model-asking action reached the walk
    // declaring exactly `MODEL_FAILURES`, was resolved at least once, the file action
    // declares `FILE_FAILURES`, and nothing else in the catalog states classes yet (an
    // eighth declarer gets a line here). The check's own judgment (every observed
    // failure admitted) is in `is_clean` above.
    let declared: BTreeSet<(String, Option<Vec<FailureClass>>)> = report
        .failures_seen()
        .iter()
        .filter(|seen| seen.verb == Verb::Source)
        .map(|seen| (seen.endpoint.clone(), seen.declared.clone()))
        .collect();
    let expected: BTreeSet<(String, Option<Vec<FailureClass>>)> = report
        .failures_seen()
        .iter()
        .filter(|seen| seen.verb == Verb::Source)
        .map(|seen| {
            let declared = if seen.endpoint == "browse-file" {
                Some(FILE_FAILURES.to_vec())
            } else {
                ASKS_A_MODEL
                    .contains(&seen.endpoint.as_str())
                    .then(|| MODEL_FAILURES.to_vec())
            };
            (seen.endpoint.clone(), declared)
        })
        .collect();
    assert_eq!(
        declared, expected,
        "the declared failure classes changed: {report}"
    );
    for id in ASKS_A_MODEL {
        let seen = report
            .failures_seen()
            .iter()
            .find(|seen| seen.endpoint == id && seen.verb == Verb::Source)
            .unwrap_or_else(|| panic!("`{id}` was not walked under FAILURES: {report}"));
        assert!(
            seen.resolutions > 0,
            "`{id}` declared its classes and was never resolved: {report}"
        );
    }
    // ★ Every exported constructor reached SPACE-NAME, each as host-named. A new
    // constructor without a line in `SPACES` is a space nothing holds to its name.
    assert_eq!(
        report
            .declared
            .spaces
            .iter()
            .map(|s| (s.label.as_str(), s.naming))
            .collect::<Vec<_>>(),
        SPACES
            .iter()
            .map(|label| (*label, SpaceNaming::HostNamed))
            .collect::<Vec<_>>(),
        "the declared spaces changed: {report}"
    );

    // ★ **The walk REACHED the faces the waiver is about.** A clean report and a
    // report over nothing that resolved read identically, and the waiver added here
    // is exactly the kind of change that could hide more than intended — so the
    // 0.2.0 `probed:` lines are read, not merely printed. `browse-file`'s raw face
    // is among them (as `text/markdown`, the very type OUTPUTS reported), which is
    // what makes the waiver a subtraction of one rule rather than of the endpoint.
    let probed: BTreeSet<String> = report
        .probed
        .iter()
        .map(|p| {
            // `Verb` implements neither `Display` nor a public spelling helper —
            // the report's own `verb_name` is `pub(crate)`, so an adopter reading
            // `Probed.verb` re-derives it. `Debug` is the only public handle.
            let verb = format!("{:?}", p.verb).to_ascii_lowercase();
            format!("{} {verb} {}", p.endpoint, p.face)
        })
        .collect();
    assert_eq!(
        probed,
        [
            "annotation sink text/plain",
            "annotation source text/plain",
            "annotation source text/turtle",
            "browse-annotations source application/json",
            "browse-annotations source text/turtle",
            "browse-explain source text/plain",
            "browse-explain source text/turtle",
            "browse-explain-status source text/plain",
            "browse-explain-versions source text/plain",
            // ★ The waived endpoint IS reached, under the very type OUTPUTS
            // reported — so the waiver subtracts one rule, not the endpoint.
            "browse-file source text/markdown",
            "browse-findings source application/json",
            "browse-findings source text/turtle",
            "browse-hash source text/plain",
            "browse-judge source application/json",
            "browse-judge-finding exists text/plain",
            "browse-judge-finding source application/json",
            "browse-judge-tag source application/json",
            "browse-layout source text/css",
            // ★ The pull-request family, walked (ledger #189).
            "browse-pr source text/plain",
            "browse-pr-explain source text/plain",
            "browse-pr-explain source text/turtle",
            "browse-pr-review source text/plain",
            "browse-pr-review source text/turtle",
            "browse-prs source text/plain",
            "browse-prs-scoped source text/plain",
            "browse-review source text/plain",
            "browse-review source text/turtle",
            "browse-review-options source text/plain",
            "browse-review-status source text/plain",
            "browse-state source text/plain",
            "browse-style source text/css",
            "browse-tree source text/plain",
            "browse-tree source text/turtle",
            "finding sink text/plain",
            "finding source text/plain",
            "finding source text/turtle",
            "stub-llm source text/plain",
            "stub-repo source application/json",
            "stub-repo source text/plain",
        ]
        .into_iter()
        .map(str::to_string)
        .collect::<BTreeSet<String>>(),
        "the faces the walk reached changed: {report}"
    );
}

/// Every id in [`ENDPOINTS`] is bound, and nothing else is.
#[test]
fn the_catalog_is_exactly_the_endpoints_this_crate_documents() {
    let scratch = Scratch::new();
    let (kernel, _watch) = kernel_over(&scratch);
    let ids: BTreeSet<String> = kernel
        .entries()
        .expect("an enumerable root")
        .iter()
        .filter(|e| !e.pattern.starts_with("urn:kernel:"))
        .map(|e| {
            kernel
                .describe_pattern(&e.pattern)
                .unwrap_or_else(|| panic!("`{}` describes itself", e.pattern))
                .id
        })
        .filter(|id| id != "stub-llm" && id != "stub-repo")
        .collect();
    let expected: BTreeSet<String> = ENDPOINTS.iter().map(|s| s.to_string()).collect();
    assert_eq!(ids, expected);
}

/// Under a capability holding no grants every pull-request facade refuses with a
/// typed, PERMANENT `Denied`, at the kernel's own floor, before anything is
/// resolved through it.
///
/// This was the one check kept by hand while the family was opted out of the walk
/// (conformance PENDING #21/#46), because `Suite::opt_out` drops ENFORCED. The walk
/// now fires the family against the stub facades and ENFORCED runs on it (ledger
/// #189); this stays for the half ENFORCED does not assert, that the refusal is not
/// transient.
#[test]
fn the_pull_request_family_is_denied_under_no_grants() {
    let scratch = Scratch::new();
    let (kernel, _watch) = kernel_over(&scratch);
    let none = Capability::scoped(Vec::<String>::new());
    for (id, target) in PR_FACADES {
        let err = issue(&kernel, request(Verb::Source, target, &[]), &none)
            .err()
            .unwrap_or_else(|| panic!("`{id}` resolved under no grants"));
        assert!(matches!(err, Error::Denied(_)), "{id}: {err:?}");
        assert!(!err.is_transient(), "{id}: {err:?}");
    }
}

/// ★ The PR page's DIFF is an annotation surface, now reachable in this fixture
/// (ledger #189): an annotation on `urn:repo:demo:pr:1` anchors on a line of the
/// stub diff, reads back on the PR's annotation listing, and the PR page's HTML
/// face draws it.
#[test]
fn the_pull_request_diff_is_an_annotation_surface() {
    let scratch = Scratch::new();
    let (kernel, _watch) = kernel_over(&scratch);
    let root = Capability::root();
    issue(
        &kernel,
        request(
            Verb::Sink,
            "urn:iki:annotation:on-the-diff",
            &[
                ("target", "urn:repo:demo:pr:1"),
                ("body", "a note on the diff"),
                ("exact", "pub fn demo() {}"),
            ],
        ),
        &root,
    )
    .expect("an annotation anchors on the stub diff");
    let note: serde_json::Value = serde_json::from_slice(
        &issue(
            &kernel,
            request(
                Verb::Source,
                "urn:iki:annotation:on-the-diff",
                &[("as", "application/json")],
            ),
            &root,
        )
        .expect("the annotation reads back")
        .bytes,
    )
    .expect("json");
    assert_eq!(note["annotates"], "urn:repo:demo:pr:1", "{note}");
    assert_eq!(note["pr"], 1, "{note}");
    assert_eq!(note["orphaned"], false, "{note}");
    let page = issue(
        &kernel,
        request(
            Verb::Source,
            "urn:repo:demo:pr:1",
            &[("as", "text/html"), ("annotations", "include")],
        ),
        &root,
    )
    .expect("the PR page");
    let page = String::from_utf8(page.bytes).expect("UTF-8");
    assert!(page.contains("a note on the diff"), "{page}");
}

/// ★ **`urn:repo:style` is the one representation here that carries a thread, and
/// since 0.3.2 something cuts it.**
///
/// `CACHEABLE` checks a thread set is non-empty, not that anything cuts it — "a
/// declared thread is a promise a host must keep", and the suite cannot see the
/// host (conformance PENDING #9). This crate is now both halves: [`Mount::space_watched`]
/// hands back the watch over the same config home the endpoint layers within, from
/// ONE resolution of it. So the promise is checkable here, and this pins it:
/// the declared threads and the watch's threads are the same list, by name.
///
/// The other faces probed below are `Expiry::Always`. That is a decision, not
/// an omission: a working-tree read could only be cached under a thread naming a
/// file the HOST watches with a root only the host knows (core PENDING §18), so a
/// thread minted here would be a promise no host keeps.
#[test]
fn the_style_sheet_is_the_only_threaded_representation_and_the_watch_names_its_threads() {
    let scratch = Scratch::new();
    let (kernel, watch) = seeded(&scratch);
    let root = Capability::root();
    let probes = [
        "urn:repo:demo:tree",
        "urn:repo:demo:tree:src",
        "urn:repo:demo:file:README.md",
        "urn:repo:demo:state",
        "urn:repo:demo:hash",
        "urn:repo:demo:hash:README.md",
        "urn:repo:demo:annotations",
        "urn:repo:demo:annotations:README.md",
        "urn:repo:demo:explain-versions",
        "urn:iki:annotation:seed",
        "urn:repo:style",
        "urn:repo:style:layout",
    ];
    let mut threaded: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut cached_without_a_thread: Vec<&str> = Vec::new();
    for target in probes {
        let repr = issue(&kernel, request(Verb::Source, target, &[]), &root)
            .unwrap_or_else(|e| panic!("`{target}` resolves in the scratch mount: {e}"));
        // ⚠ The DECLARED threads: every one but the thread `ikigai-core`
        // 0.1.73+ hangs on each cacheable answer's own canonical target, which
        // is the kernel's and would make every cacheable face look threaded.
        let threads: Vec<String> = repr
            .threads()
            .iter()
            .map(|t| t.to_string())
            .filter(|t| t != target)
            .collect();
        if !threads.is_empty() {
            threaded.insert(target, threads);
        } else if repr.expiry != Expiry::Always && target != LAYOUT_IRI {
            // ★ `urn:repo:style:layout` is the deliberate exception and the
            // ONLY one: a build constant is cacheable with nothing to cut
            // because nothing in a running process can change it. The suite is
            // told the same thing by `Suite::pure("browse-layout")`; naming it
            // here rather than dropping it from the probe list keeps the fact
            // checked instead of merely unobserved.
            cached_without_a_thread.push(target);
        }
    }
    assert_eq!(
        threaded.keys().copied().collect::<Vec<_>>(),
        vec!["urn:repo:style"],
        "the set of threaded representations changed"
    );
    assert!(
        cached_without_a_thread.is_empty(),
        "cacheable with nothing to cut: {cached_without_a_thread:?}"
    );
    assert_eq!(
        threaded["urn:repo:style"],
        watch.threads(),
        "the sheet's declared threads and the watch's are one list, or the promise \
         the thread makes is kept by nothing"
    );
}

/// What `ikigai-conformance`'s `OUTPUTS` check still does not reach, now that it
/// is published and running here: it compares only the MINIMAL resolution (no
/// `as=`) against the declared list, in one direction.
///
/// Read by hand for every face the module announces: each `as=` value serves a
/// media type the description declares, and — the converse direction, which no
/// check does — every declared output is served by some call. The pull-request
/// family is included since ledger #189: its faces are served from the stub
/// facades, so its JSON and HTML faces are checked here as well as walked.
#[test]
fn declared_outputs_are_the_media_types_served() {
    let scratch = Scratch::new();
    let (kernel, _watch) = seeded(&scratch);
    let root = Capability::root();
    let calls: [(&str, &[(&str, &str)]); 51] = [
        ("urn:repo:demo:tree", &[]),
        ("urn:repo:demo:tree", &[("as", "text/html")]),
        ("urn:repo:demo:tree", &[("as", "text/turtle")]),
        ("urn:repo:demo:file:src/lib.rs", &[("as", "text/html")]),
        ("urn:repo:demo:review:src/lib.rs", &[]),
        (
            "urn:repo:demo:review:src/lib.rs",
            &[("as", "application/json")],
        ),
        ("urn:repo:demo:review:src/lib.rs", &[("as", "text/html")]),
        ("urn:repo:demo:review:src/lib.rs", &[("as", "text/turtle")]),
        ("urn:repo:demo:state", &[]),
        ("urn:repo:demo:state", &[("as", "application/json")]),
        ("urn:repo:demo:hash", &[]),
        ("urn:repo:demo:hash", &[("as", "application/json")]),
        ("urn:repo:style", &[]),
        ("urn:repo:style:layout", &[]),
        ("urn:repo:demo:annotations", &[]),
        ("urn:repo:demo:annotations", &[("as", "text/html")]),
        ("urn:repo:demo:annotations", &[("as", "text/turtle")]),
        ("urn:iki:annotation:seed", &[]),
        ("urn:iki:annotation:seed", &[("as", "application/json")]),
        ("urn:iki:annotation:seed", &[("as", "text/turtle")]),
        ("urn:iki:annotation:seed", &[("as", "text/html")]),
        ("urn:repo:demo:explain-versions", &[]),
        (
            "urn:repo:demo:explain-versions",
            &[("as", "application/json")],
        ),
        ("urn:repo:demo:explain-versions", &[("as", "text/html")]),
        ("urn:repo:demo:explain:README.md", &[]),
        (
            "urn:repo:demo:explain:README.md",
            &[("as", "application/json")],
        ),
        ("urn:repo:demo:explain:README.md", &[("as", "text/html")]),
        ("urn:repo:demo:explain:README.md", &[("as", "text/turtle")]),
        ("urn:repo:demo:explain-status:README.md", &[]),
        (
            "urn:repo:demo:explain-status:README.md",
            &[("as", "application/json")],
        ),
        (
            "urn:repo:demo:explain-status:README.md",
            &[("as", "text/html")],
        ),
        ("urn:repo:demo:review-status:src/lib.rs", &[]),
        (
            "urn:repo:demo:review-status:src/lib.rs",
            &[("as", "application/json")],
        ),
        (
            "urn:repo:demo:review-status:src/lib.rs",
            &[("as", "text/html")],
        ),
        // ★ The pull-request family, against the stub facades (ledger #189):
        // every face each one declares, the JSON and HTML ones included.
        ("urn:repo:demo:prs", &[]),
        ("urn:repo:demo:prs", &[("as", "application/json")]),
        ("urn:repo:demo:prs", &[("as", "text/html")]),
        ("urn:repo:demo:prs:src", &[]),
        ("urn:repo:demo:prs:src", &[("as", "application/json")]),
        ("urn:repo:demo:prs:src", &[("as", "text/html")]),
        ("urn:repo:demo:pr:1", &[]),
        ("urn:repo:demo:pr:1", &[("as", "application/json")]),
        ("urn:repo:demo:pr:1", &[("as", "text/html")]),
        ("urn:repo:demo:pr:1:explain", &[]),
        ("urn:repo:demo:pr:1:explain", &[("as", "application/json")]),
        ("urn:repo:demo:pr:1:explain", &[("as", "text/html")]),
        ("urn:repo:demo:pr:1:explain", &[("as", "text/turtle")]),
        ("urn:repo:demo:pr:1:review", &[]),
        ("urn:repo:demo:pr:1:review", &[("as", "application/json")]),
        ("urn:repo:demo:pr:1:review", &[("as", "text/html")]),
        ("urn:repo:demo:pr:1:review", &[("as", "text/turtle")]),
    ];
    let mut served: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (target, args) in calls {
        let repr = issue(&kernel, request(Verb::Source, target, args), &root)
            .unwrap_or_else(|e| panic!("`{target}` {args:?}: {e}"));
        let got = bare(&repr.repr_type.media_type);
        let declared = declared_outputs(&kernel, target);
        assert!(
            declared.contains(&got),
            "`{target}` {args:?} served `{got}`, declared only {declared:?}"
        );
        served.entry(target).or_default().insert(got);
    }
    for (target, got) in served {
        // The raw file face is the pass-through exception: two of its three
        // declared outputs are reached only through the extension map, which
        // `the_raw_file_face_serves_the_extension_mapped_type` covers.
        if target.starts_with("urn:repo:demo:file:") {
            continue;
        }
        for face in declared_outputs(&kernel, target) {
            assert!(
                got.contains(&face),
                "`{target}` declares `{face}` but no call above served it"
            );
        }
    }
}

/// ★ **`browse-file`'s raw face is a PASS-THROUGH output, and core has no spelling
/// for one** — so its `outputs` cannot be the whole truth and
/// [`declared_outputs_are_the_media_types_served`] deliberately does not cover it.
///
/// With no `as=`, the endpoint serves the file's EXTENSION-MAPPED media type: a
/// `.md` is `text/markdown`, a `.png` is `image/png`. That set is closed and
/// enumerable (unlike `urn:http:get`'s, conformance PENDING #48, which is the other
/// module to hit this), so declaring it is mechanically possible — and it would be
/// WRONG under this suite, because three of those types are RDF faces
/// (`text/turtle`, `application/n-triples`, `application/ld+json`) and declaring
/// them makes `SKOLEM-RDF` / `VOCABULARY` resolve the file resource with
/// `as=text/turtle` and try to parse whatever file the fixture bound as a graph.
/// The face is real — `source urn:repo:{repo}:file:vocabulary.ttl` really does
/// serve Turtle — but it is a property of the PATH, not of the endpoint, and
/// `Description::outputs` is a closed list with no way to say so.
///
/// So the declaration stays the three faces the endpoint chooses for itself, and
/// the contract the pass-through actually keeps is pinned here instead: the served
/// type is the extension's, and `charset=utf-8` rides on the textual ones.
///
/// ★ **That prediction came true, and this test is now what stands in the waiver's
/// place.** `ikigai-conformance` 0.2.0's `OUTPUTS` reported exactly this endpoint
/// (`served text/markdown … declares only application/octet-stream, text/html,
/// text/plain`), and [`suite`] subtracts it with
/// [`Suite::opt_out_check`](ikigai_conformance::Suite::opt_out_check) — ONE rule,
/// leaving the other nine on the endpoint. Nothing mechanical looks at this
/// endpoint's minimal resolution any more, so everything the waiver gives up is
/// asserted below by hand: the full media type INCLUDING the charset parameter,
/// both no-extension outcomes, and that each of the three declared faces is
/// reachable.
#[test]
fn the_raw_file_face_serves_the_extension_mapped_type() {
    let scratch = Scratch::new();
    for (name, bytes) in [
        ("a.md", &b"# demo\n"[..]),
        ("a.ttl", &b"<urn:a> <urn:b> <urn:c> .\n"[..]),
        ("a.png", &[0x89, b'P', b'N', b'G'][..]),
        ("a.txt", &b"plain\n"[..]),
        ("a.unknown", &[0xff, 0xfe, 0x00][..]),
        ("a.unknown-text", &b"still words\n"[..]),
        ("noextension", &b"words, no dot\n"[..]),
    ] {
        std::fs::write(scratch.tree.join(name), bytes).expect("fixture file");
    }
    let (kernel, _watch) = kernel_over(&scratch);
    let root = Capability::root();
    // The served type follows the EXTENSION, and `charset=utf-8` rides on the
    // textual ones. The charset half is asserted, not merely documented: it is a
    // claim about bytes leaving the process, and the waiver above means the suite
    // no longer looks at this endpoint's minimal resolution at all.
    for (name, expected) in [
        ("a.md", "text/markdown;charset=utf-8"),
        ("a.ttl", "text/turtle;charset=utf-8"),
        ("a.png", "image/png"),
        ("a.txt", "text/plain;charset=utf-8"),
        // ★ Both halves of "the extension says nothing": binary falls back to
        // `application/octet-stream`, valid UTF-8 is sniffed to `text/plain`. Two
        // of the three DECLARED outputs are exactly these, so a test that reached
        // only one of them left a declared face unpinned.
        ("a.unknown", "application/octet-stream"),
        ("a.unknown-text", "text/plain;charset=utf-8"),
        ("noextension", "text/plain;charset=utf-8"),
    ] {
        let target = format!("urn:repo:demo:file:{name}");
        let repr = issue(&kernel, request(Verb::Source, &target, &[]), &root)
            .unwrap_or_else(|e| panic!("`{target}`: {e}"));
        // `canonical()`, not `media_type`: the charset is a PARAMETER, and the
        // bare field would silently pass an endpoint that stopped emitting it.
        assert_eq!(repr.repr_type.canonical(), expected, "{target}");
    }
    // And the three the endpoint chooses for itself are what it declares — the
    // list the waiver leaves nothing else checking.
    assert_eq!(
        declared_outputs(&kernel, "urn:repo:demo:file:README.md"),
        ["application/octet-stream", "text/html", "text/plain"]
            .into_iter()
            .map(str::to_string)
            .collect::<BTreeSet<String>>()
    );
    // Each of those three is reachable: `text/html` by `as=`, and the other two by
    // the two no-extension outcomes above. A declared face nothing can serve is the
    // same over-offer the OUTPUTS check exists to report.
    let html = issue(
        &kernel,
        request(
            Verb::Source,
            "urn:repo:demo:file:a.md",
            &[("as", "text/html")],
        ),
        &root,
    )
    .expect("the html face resolves");
    assert_eq!(bare(&html.repr_type.media_type), "text/html");
}

/// ★ **The review graph introduces no undefined term — and the graph the walk
/// checks that over is not empty, and is live.**
///
/// Until `ikigai-vocab` 0.1.69 this face used four `ik:` terms nothing defined —
/// `ik:Review`, `ik:orphanedItems`, `ik:reviewedBytes`, `ik:totalBytes` — and
/// `browse-review` was the one endpoint here opted out of the INVOKING checks
/// solely because of them. They are published now (`ikigai-core` #107), the
/// `opt_out` in [`suite()`] is gone, and ENFORCED / CACHEABLE / SKOLEM-RDF /
/// VOCABULARY reach the review pass for the first time. The hand-written
/// ENFORCED (`Denied` under no grants) and SKOLEM-RDF (no blank nodes) this test
/// used to carry went with the opt-out: the walk does exactly those, over exactly
/// this face.
///
/// What the walk still cannot say, and this does:
///
/// * **`OWED` is EMPTY, pinned.** VOCABULARY says the same thing across every face
///   at once and names the term in a report; this says it about THIS face, and it
///   is the guard for the next term the review pass invents — the failure arrives
///   with the instruction ("define it in `ikigai-vocab` first") attached.
/// * **The graph is NON-EMPTY.** A face over an empty store passes SKOLEM-RDF and
///   VOCABULARY without ever seeing a triple (conformance PENDING #26/#142). What
///   makes those two non-vacuous here is that the stub model's one `QUOTE:`
///   anchors in `src/lib.rs` and the pass mints a finding; nothing in the suite
///   asserts that it did.
/// * **The result is LIVE.** `CACHEABLE` reports an endpoint DECLARED cacheable
///   that is not; it is silent about one that is neither declared nor cacheable.
///   "A derivation over a working tree is `Expiry::Always`" is a decision of this
///   module (the same one [`the_style_sheet_is_the_only_threaded_representation_and_the_watch_names_its_threads`]
///   pins for every other face, and whose probe list this target cannot join —
///   it needs a model), so it is pinned by hand.
#[test]
fn the_review_graph_introduces_no_undefined_term() {
    const OWED: [&str; 0] = [];
    let scratch = Scratch::new();
    let (kernel, _watch) = seeded(&scratch);
    let target = "urn:repo:demo:review:src/lib.rs";

    // A derivation over a working tree is live: nothing here watches the tree.
    let root = Capability::root();
    let turtle = issue(
        &kernel,
        request(Verb::Source, target, &[("as", "text/turtle")]),
        &root,
    )
    .expect("the review pass over the stub model");
    assert_eq!(turtle.expiry, Expiry::Always);
    assert!(turtle.threads().is_empty());

    let triples = ikigai_conformance::rdf::parse("text/turtle", &turtle.bytes)
        .expect("the review face parses");
    assert!(!triples.is_empty(), "the pass minted a graph to check");
    let undefined: BTreeSet<String> = ikigai_conformance::rdf::terms(&triples)
        .into_iter()
        // `oa:` is well known since conformance 0.8.0, so no module namespace.
        .filter(|t| !ikigai_conformance::rdf::is_defined(t, &[]))
        .collect();
    assert_eq!(
        undefined,
        OWED.into_iter()
            .map(str::to_string)
            .collect::<BTreeSet<_>>(),
        "the review face invented a term: define it in `ikigai-vocab` (a core arc) \
         before it ships, or the whole walk goes red on VOCABULARY with it"
    );
}

fn bare(media: &str) -> String {
    media
        .split(';')
        .next()
        .unwrap_or(media)
        .trim()
        .to_ascii_lowercase()
}

/// The outputs a description announces for its `Source`.
///
/// ⚠ Two places, not one: a SINGLE-verb description authors flat (`Description::
/// outputs`), and a MULTI-verb one declares per-verb `ActionSpec`s carrying their
/// own. `annotation` is the multi-verb case here, and its flat `outputs` is EMPTY —
/// a hand-written outputs check that reads only `description.outputs` (as
/// `ikigai-repo`'s does, correctly, because every endpoint there is flat) reports
/// "declared only {}" on it. Worth knowing before 0.1.1's `OUTPUTS` check arrives.
fn declared_outputs(kernel: &Kernel, target: &str) -> BTreeSet<String> {
    let description = kernel
        .describe_pattern(target)
        .or_else(|| kernel.describe(&iri(target)))
        .unwrap_or_else(|| panic!("`{target}` describes itself"));
    let mut declared: BTreeSet<String> = description.outputs.iter().map(|o| bare(o)).collect();
    for spec in description.action_specs() {
        if spec.verb == Verb::Source {
            declared.extend(spec.outputs.iter().map(|o| bare(o)));
        }
    }
    declared
}

/// The capability contract the manifold announces, read back from the descriptions.
///
/// `ENFORCED` proves the kernel's wildcard floor under NO grants; what it cannot
/// reach is this module's own per-root rule, which only fires under a capability
/// holding a grant for a DIFFERENT root (conformance PENDING #46). Pinned here.
#[test]
fn a_grant_for_another_root_is_still_denied() {
    let scratch = Scratch::new();
    let (kernel, _watch) = kernel_over(&scratch);
    let elsewhere = Capability::scoped(["urn:cap:browse:read:other", CAP_ANNOTATE]);
    for target in [
        "urn:repo:demo:tree",
        "urn:repo:demo:file:README.md",
        "urn:repo:demo:state",
        "urn:repo:demo:hash",
        "urn:repo:demo:annotations",
    ] {
        let err = issue(&kernel, request(Verb::Source, target, &[]), &elsewhere)
            .err()
            .unwrap_or_else(|| panic!("`{target}` resolved under a grant for another root"));
        assert!(matches!(err, Error::Denied(_)), "{target}: {err:?}");
    }
    // And the declared wildcard is what the manifold offers.
    let description = kernel
        .describe_pattern("urn:repo:demo:tree")
        .expect("browse-tree describes itself");
    assert!(description
        .action_specs()
        .iter()
        .all(|spec| spec.requires.iter().any(|r| r == CAP_WILDCARD)));
}

/// The pipeline half of the annotation Sink: `content` is declared **and read**.
///
/// `PIPELINE`'s invoking half asserts the probe's `content` was not rejected; what
/// it cannot assert is that the bytes LANDED (conformance PENDING #13). Read back
/// out of the store here, which is also the assertion that `… | sink
/// urn:iki:annotation:{id}` is the write path the manifold now advertises.
#[test]
fn a_piped_body_lands_as_the_annotation_body() {
    let scratch = Scratch::new();
    let (kernel, _watch) = seeded(&scratch);
    let root = Capability::root();
    issue(
        &kernel,
        request(
            Verb::Sink,
            "urn:iki:annotation:piped",
            &[
                ("target", TARGET),
                ("exact", QUOTE),
                ("content", "a piped note"),
            ],
        ),
        &root,
    )
    .expect("the piped write path");
    let body = issue(
        &kernel,
        request(Verb::Source, "urn:iki:annotation:piped", &[]),
        &root,
    )
    .expect("reading it back");
    assert_eq!(String::from_utf8(body.bytes).unwrap(), "a piped note");
}

/// The bare minting IRI is bound and deliberately not enumerated, so no walk sees
/// the annotation family's mint-a-fresh-id path. Pinned because a host's `mount`
/// line is written against this fact (it carries no trailing colon).
#[test]
fn the_bare_minting_iri_is_bound_but_not_enumerated() {
    let scratch = Scratch::new();
    let (kernel, _watch) = kernel_over(&scratch);
    let listed = kernel
        .entries()
        .expect("an enumerable root")
        .iter()
        .any(|e| e.pattern == "urn:iki:annotation");
    assert!(!listed, "the bare minting IRI is not an enumerated entry");
    let description = kernel
        .describe(&iri("urn:iki:annotation"))
        .expect("but it is bound");
    assert_eq!(description.id, "annotation");
}

/// A last cheap guard: the scratch tree really is what the fixtures assume.
#[test]
fn the_scratch_tree_is_a_repository_with_the_files_the_fixtures_name() {
    let scratch = Scratch::new();
    assert!(Path::new(&scratch.tree).join(".git").is_dir());
    let (kernel, _watch) = kernel_over(&scratch);
    let state = issue(
        &kernel,
        request(Verb::Source, "urn:repo:demo:state", &[]),
        &Capability::root(),
    )
    .expect("the git oracle over the scratch repository");
    let line = String::from_utf8(state.bytes).unwrap();
    assert!(
        !line.contains("not a git repository"),
        "the state oracle read a real repository: {line}"
    );
}
