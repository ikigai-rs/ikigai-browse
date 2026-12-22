//! `urn:repo:{repo}:prs` + `urn:repo:{repo}:pr:{n}` (+ `:explain`, `:review`)
//! — the **pull-request family**: browse's archive + annotation machinery
//! extended to PRs.
//!
//! ## Data through the kernel, never the network
//!
//! Browse does NOT depend on the `ikigai-repo` crate. It resolves that
//! module's data facades THROUGH THE KERNEL at runtime — `urn:repo:pr:list`,
//! `urn:repo:pr:view` (`as=application/json` carries `headRefOid`), and
//! `urn:repo:pr:diff` — passing `dir=` (the configured root's directory) so
//! the facades run in the right repo. The composition decides whether those
//! facades exist; when they are not mounted, PR resources answer a typed
//! `NotFound` naming the gap (never a panic), and the rest of browse is
//! untouched.
//!
//! ## The PR page is an annotation surface
//!
//! `urn:repo:{repo}:pr:{n}` renders metadata + the unified diff, and the DIFF
//! TEXT is the anchor surface: annotations target the PR IRI itself and quote
//! diff lines, re-anchoring or orphaning as the diff drifts (a force-push
//! changes the text) exactly like file annotations. Human notes and the
//! machine review pass land in the same `urn:iki:annotation:` family.
//!
//! ## Archives key on the head commit
//!
//! `urn:repo:{repo}:pr:{n}:explain` archives by `(repo, pr, headRefOid,
//! version-tag)` — a PR explanation is *of a commit*, not of a mutable branch
//! tip: new commits = fresh derivation, prior entries stay addressable
//! (`version=` for older tags). `urn:repo:{repo}:pr:{n}:review` mints its
//! findings as machine annotations anchored in the diff and archives the pass
//! under the same `(oid, tag)` construction — re-sourcing an unchanged head
//! mints nothing.
//!
//! ## Capabilities
//!
//! The family declares the browse read wildcard (per-root grant enforced
//! here), plus net (explain/review call a model) and annotate (review writes
//! annotations). The pr facades additionally enforce their own capability
//! (`urn:cap:exec:read:gh` in ikigai-repo ≥ 0.6.0, and `urn:cap:exec:read:git`
//! for the `urn:repo:log` the contextual listing mines) when the sub-request
//! dispatches — the composition's concern, surfaced honestly by attenuation.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use ikigai_core::{
    ArgRef, ArgSpec, Bindings, Description, Endpoint, EndpointSpace, Error, Grammar, Invocation,
    Iri, Representation, Request, Result, UriTemplate, Verb,
};
use ikigai_fn::html::{attr, html_text};

use crate::annotate::{self, Included};
use crate::archive::Archive;
use crate::explain::{
    asks_a_model, entry_iri, explain_turtle, iso8601, load_entry, parse_iri, provider_label,
    resolve_model, store_entry, truncate, truncated_len, ArchiveEntry, CAP_NET, SYSTEM_PROMPT,
};
use crate::pr_diff::{readable_diff, ReadableDiff};
use crate::review::{
    answer_excerpt, body_ends, load_pass, parse_findings, pass_iri, pass_turtle, store_pass,
    Answer, Ending, PassEntry,
};
use crate::{
    bind_family, granted, highlight_html, repo_root, repr, repr_utf8, ExplainConfig, Roots,
    CAP_WILDCARD,
};

// --- the facade contract (ikigai-repo ≥ 0.6.0) ------------------------------------
// The shapes date from 0.1.3 (the scoped listing from 0.1.5). 0.6.0 is the true
// minimum because of the exec split (ledger #3818): the pr facades enforce
// `urn:cap:exec:read:gh` and `urn:repo:log` enforces `urn:cap:exec:read:git`, and
// they refuse the old `urn:cap:exec:gh` / `urn:cap:exec:git` spellings. Older
// releases enforce only the old spellings, so a grant made for 0.6.0 cannot
// reach them.

/// `number⇥title⇥branch⇥updated` per line; empty body + success = no open PRs.
const FACADE_LIST: &str = "urn:repo:pr:list";
/// `as=application/json` carries `headRefOid` (the archive key) and `author`
/// as an OBJECT (`login`/`name`/`is_bot`).
const FACADE_VIEW: &str = "urn:repo:pr:view";
/// The byte-pure unified diff.
const FACADE_DIFF: &str = "urn:repo:pr:diff";
/// The commit log; `path=` scopes it to path-touching commits (0.1.5) and
/// `as=application/json` yields `[{hash, author, date, subject}]`.
const FACADE_LOG: &str = "urn:repo:log";
/// One PR's changed paths, one per line (0.1.5).
const FACADE_FILES: &str = "urn:repo:pr:files";

/// Initial visible size of the full repository HTML listing.
const PR_PAGE_SIZE: usize = 30;
/// The facade sorts by updated time using GitHub search, which exposes at most
/// 1,000 results for one query. Its text face supplies no total count.
const PR_SEARCH_WINDOW: usize = 1_000;

// --- fan-out bounds (the scoped listing's cost ceiling) -----------------------

/// At most this many open PRs (the facade's recency order — the most recently
/// updated ones) are probed for their changed files by the path-scoped
/// listing: one `pr:files` sub-request each is the fan-out being bounded.
const OPEN_PROBE: u32 = 20;
/// At most this many path-touching commits are scanned for squash-merge
/// `(#N)` subjects — one `log` call regardless, this only caps its depth.
const LOG_WINDOW: u32 = 100;

// --- prompts (each constant is versioned; edit ⇒ bump its version) ------------

/// Version of [`PR_PROMPT`], folded into the explain archive key.
const PR_PROMPT_VERSION: &str = "pr-v1";
/// The PR-explain prompt — review-shaped by design (the classroom
/// centerpiece: "what does this change do, what would a reviewer look at").
const PR_PROMPT: &str = "Explain this pull request from its diff: what does this change do, and \
     what would a careful reviewer look at? Name the intent of the change, \
     the areas it touches, any behavior changes or risks the diff implies, \
     and what deserves the closest review attention.";

/// Version of the PR review prompt pair, folded into the pass archive key.
/// v2: the QUOTE must include the line's leading diff marker (+/-/space) —
/// v1 quotes routinely dropped it and nothing anchored (the diff-aware
/// anchoring in [`crate::annotate`] is the other half of that fix).
/// v3: the format contract is RESTATED after the diff — on a big diff
/// (16 KiB fed), qwen3-coder answered the v2 prompt with label-free
/// quote-and-commentary prose: zero `QUOTE:`/`NOTE:` lines, nothing
/// parseable, deterministically at temperature 0.2. The contract stated only
/// above the diff loses to the diff; restated below it, 6/6 findings parse.
/// v4: every finding carries a `SEVERITY:` line (the file pass's set,
/// verbatim — one vocabulary for both surfaces), and the findings are PENDING
/// rather than minted annotations (ledger #444).
const PR_REVIEW_PROMPT_VERSION: &str = "pr-review-v4";
/// The PR reviewer persona (the file pass's, retargeted at a diff).
const PR_REVIEW_SYSTEM_PROMPT: &str =
    "You are an experienced engineer reviewing a colleague's pull request. \
     You write the kind of margin notes a thoughtful human reviewer leaves on \
     a diff: you name the change's intent and its tradeoffs, point at subtle \
     risks and edge cases the diff introduces, question misleading names or \
     comments, and call out one genuine strength when you see it. You never \
     restate what the diff plainly does, never nitpick formatting, and never \
     invent problems to fill space.";

/// The per-PR instruction: the finding format is the machine contract (each
/// finding anchors by its verbatim quote from the DIFF).
const PR_REVIEW_PROMPT: &str = "Review this pull request's diff and give your 3 to 6 most useful \
     findings. Format each finding as exactly three lines and nothing else:\n\
     QUOTE: <one line copied character-for-character from the diff, INCLUDING \
     its leading '+', '-', or space column - under 80 characters, distinctive \
     enough to occur only once>\n\
     SEVERITY: <exactly one of: critical, major, minor, info, praise>\n\
     NOTE: <one or two sentences of review commentary on that region>\n\
     Use critical for something that will bite in production (data loss, a \
     security hole, corruption), major for a real defect or design risk that \
     should be fixed, minor for a small improvement where correctness is not \
     at stake, info for an observation or a question, and praise for a genuine \
     strength. Use no other word for SEVERITY.\n\
     Do not number the findings. Do not add headings, preamble, or closing \
     remarks. The QUOTE must appear verbatim in the diff, leading diff marker \
     and all, or the finding is discarded.";

/// The format contract again, appended AFTER the diff — the last words the
/// model reads must be the format (see the v3 note on
/// [`PR_REVIEW_PROMPT_VERSION`]).
const PR_REVIEW_REMINDER: &str =
    "Now give the findings. Remember the format contract: each finding is \
     exactly three lines - the first starts `QUOTE: ` followed by one line \
     copied character-for-character from the diff above (leading '+', '-', \
     or space column included, under 80 characters), the second starts \
     `SEVERITY: ` followed by exactly one of critical, major, minor, info or \
     praise, the third starts `NOTE: ` with your commentary. No headings, no \
     numbering, nothing else.";

// --- IRIs ---------------------------------------------------------------------

pub(crate) fn prs_iri(repo: &str) -> String {
    format!("urn:repo:{repo}:prs")
}

/// The request every way to "the pull requests" makes (the `prs` crumb, the root tree's
/// "pull requests" button): every state, most recently updated first. That is the listing the
/// root tree's recent-PRs block shows the top ten of, so following the crumb back from a PR
/// reached there lands on the same list. The bare IRI answers its declared default,
/// `state=open`, which is one or two rows on a quiet repo and reads as a lost list.
pub(crate) fn prs_listing_target(repo: &str) -> String {
    format!("{} state=all", prs_iri(repo))
}

/// The path-scoped listing's IRI for a root-relative path.
pub(crate) fn prs_scoped_iri(repo: &str, rel: &str) -> String {
    format!("urn:repo:{repo}:prs:{}", crate::iri_encode(rel))
}

pub(crate) fn pr_iri(repo: &str, n: u64) -> String {
    format!("urn:repo:{repo}:pr:{n}")
}

fn pr_explain_iri(repo: &str, n: u64) -> String {
    format!("urn:repo:{repo}:pr:{n}:explain")
}

/// The archive `ik:path`-style discriminator for PR-scoped entries
/// (`pr:{n}`): stable, URN-clean, and never a real filesystem path (the
/// entry's `ik:about` names the PR IRI either way).
fn pr_rel(n: u64) -> String {
    format!("pr:{n}")
}

/// The PR family's breadcrumb trail — repo → prs → #n [→ layer] — built
/// explicitly because a PR is not a directory path: every ancestor is a live
/// crumb (the repo to its root tree, `prs` to the listing, `#n` to the PR
/// page when a deeper layer is current), and the current segment is inert.
fn pr_crumbs(repo: &str, n: Option<u64>, layer: Option<&str>) -> String {
    let mut items = vec![
        (repo.to_string(), Some(crate::tree_iri(repo, ""))),
        ("prs".to_string(), Some(prs_listing_target(repo))),
    ];
    if let Some(n) = n {
        items.push((format!("#{n}"), layer.is_some().then(|| pr_iri(repo, n))));
    }
    if let Some(layer) = layer {
        items.push((layer.to_string(), None));
    }
    // The trail's last entry must be inert: with no PR number, `prs` itself
    // is current.
    if n.is_none() {
        items.last_mut().expect("non-empty").1 = None;
    }
    crate::crumb_trail(&items)
}

// --- through the kernel -------------------------------------------------------

/// Issue one facade Source. An `Unresolved` miss becomes a typed `NotFound`
/// naming the composition gap: OUR row resolved — the data facade behind it
/// is simply not mounted.
async fn facade(
    inv: &Invocation<'_>,
    iri: &str,
    args: &[(&str, String)],
) -> Result<Representation> {
    let mut request = Request::new(Verb::Source, parse_iri(iri)?);
    for (name, value) in args {
        request = request.with_arg(*name, ArgRef::Inline(value.clone().into_bytes()));
    }
    match inv.issue(request).await {
        Err(Error::Unresolved(_)) => Err(Error::NotFound(format!(
            "browse: `{iri}` did not resolve — PR resources need ikigai-repo's pr facades \
             mounted in the composition"
        ))),
        other => other,
    }
}

fn dir_arg(root: &Path) -> (&'static str, String) {
    ("dir", root.to_string_lossy().into_owned())
}

/// The PR's unified diff, through the kernel — also the annotation layer's
/// drift fetch ([`crate::annotate`] calls it to reconcile PR annotations).
pub(crate) async fn diff_text(inv: &Invocation<'_>, root: &Path, n: u64) -> Result<String> {
    Ok(pr_diff(inv, root, n).await?.text)
}

/// The PR's diff made readable ([`readable_diff`], ledger #5208): a file of
/// binary bytes no longer refuses the whole pull request. It is named, its
/// content left out and its name listed in `withheld`; no raw control byte but
/// tab, newline and a CRLF line ending survives. A diff without other control
/// bytes is returned unchanged.
async fn pr_diff(inv: &Invocation<'_>, root: &Path, n: u64) -> Result<ReadableDiff> {
    let repr = facade(inv, FACADE_DIFF, &[("pr", n.to_string()), dir_arg(root)]).await?;
    Ok(readable_diff(&repr.bytes))
}

/// What a prompt says about the files whose binary content was left out of
/// the diff it carries: nothing when there are none.
fn withheld_note(withheld: &[String]) -> String {
    if withheld.is_empty() {
        return String::new();
    }
    format!(
        "\n\nLeft out: these files hold binary content, which was not sent; only their \
         names are in the diff: {}.",
        withheld.join(", ")
    )
}

/// The metadata the structured view face carries — the fields the pages and
/// archives read. `head_oid` is required (it is the archive key); everything
/// else degrades to empty.
struct PrView {
    number: u64,
    title: String,
    state: String,
    draft: bool,
    head_ref: String,
    base_ref: String,
    head_oid: String,
    /// The author OBJECT, passed through verbatim (`login`/`name`/`is_bot`).
    author: serde_json::Value,
    updated_at: String,
    url: String,
    body: String,
}

impl PrView {
    /// The author's display label: `login`, else `name`, else `unknown`.
    fn author_label(&self) -> String {
        for key in ["login", "name"] {
            if let Some(label) = self.author.get(key).and_then(|v| v.as_str()) {
                if !label.is_empty() {
                    return label.to_string();
                }
            }
        }
        "unknown".to_string()
    }

    /// The one-line metadata summary the plain and html faces share.
    fn summary_line(&self) -> String {
        let state = if self.draft {
            format!("{} (draft)", self.state.to_lowercase())
        } else {
            self.state.to_lowercase()
        };
        format!(
            "{state} · {} · {} → {} · updated {}",
            self.author_label(),
            self.head_ref,
            self.base_ref,
            self.updated_at
        )
    }
}

async fn view(inv: &Invocation<'_>, root: &Path, n: u64) -> Result<PrView> {
    let repr = facade(
        inv,
        FACADE_VIEW,
        &[
            ("pr", n.to_string()),
            ("as", "application/json".to_string()),
            dir_arg(root),
        ],
    )
    .await?;
    let parsed: serde_json::Value = serde_json::from_slice(&repr.bytes).map_err(|e| {
        Error::Endpoint(format!(
            "browse: `{FACADE_VIEW}` did not return JSON for pr {n}: {e}"
        ))
    })?;
    let text = |key: &str| {
        parsed
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let head_oid = text("headRefOid");
    if head_oid.is_empty() {
        return Err(Error::Endpoint(format!(
            "browse: `{FACADE_VIEW}` carried no headRefOid for pr {n} — the archive key is \
             missing (ikigai-repo ≥ 0.1.3 exposes it on the json face)"
        )));
    }
    Ok(PrView {
        number: parsed.get("number").and_then(|v| v.as_u64()).unwrap_or(n),
        title: text("title"),
        state: text("state"),
        draft: parsed
            .get("isDraft")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        head_ref: text("headRefName"),
        base_ref: text("baseRefName"),
        head_oid,
        author: parsed
            .get("author")
            .cloned()
            .unwrap_or(serde_json::Value::Null),
        updated_at: text("updatedAt"),
        url: text("url"),
        body: text("body"),
    })
}

/// One ask through the kernel — system + prompt + temperature + the mandatory
/// `max_tokens` ceiling; an empty answer errors and archives nothing — and how
/// the answer ended at `max_tokens` ([`Answer::ending`]). With `envelope`, it asks for ikigai-llm's `as=application/json` face, so
/// the answer says WHY it stopped (`finish_reason`, `usage`); a backend
/// without that face answers text, and [`Answer::of`] takes either. The
/// ending is read from the answer as it came back, before the text is trimmed.
async fn ask_ending(
    inv: &Invocation<'_>,
    config: &ExplainConfig,
    provider: &str,
    system: &str,
    prompt: &str,
    max_tokens: u32,
    envelope: bool,
) -> Result<(String, Ending)> {
    let mut request = Request::new(Verb::Source, parse_iri(provider)?)
        .with_arg("prompt", ArgRef::Inline(prompt.as_bytes().to_vec()))
        .with_arg("system", ArgRef::Inline(system.as_bytes().to_vec()))
        .with_arg(
            "temperature",
            ArgRef::Inline(config.temperature.clone().into_bytes()),
        )
        .with_arg(
            "max_tokens",
            ArgRef::Inline(max_tokens.to_string().into_bytes()),
        );
    if envelope {
        request = request.with_arg("as", ArgRef::Inline(b"application/json".to_vec()));
    }
    let answer = Answer::of(&inv.issue(request).await?);
    let ending = answer.ending(max_tokens);
    let text = answer.text.trim().to_string();
    if text.is_empty() {
        return Err(Error::Endpoint(format!(
            "browse: `{provider}` returned an empty answer (max_tokens {max_tokens} — thinking \
             models may need a higher ceiling); nothing archived"
        )));
    }
    Ok((text, ending))
}

/// The model identity for a PR-family tag: the explicit config label (the
/// operator's override) → the provider's resolved `:model` identity → the
/// provider-IRI heuristic. Infallible by design, like the explain tiers.
async fn model_label(inv: &Invocation<'_>, provider: &str, explicit: &Option<String>) -> String {
    if let Some(label) = explicit {
        return label.clone();
    }
    match resolve_model(inv, provider).await {
        Some(model) => model,
        None => provider_label(provider),
    }
}

// --- binding ------------------------------------------------------------------

/// One PR-page row for one configured root: `urn:repo:{name}:pr:{n}` where
/// `{n}` must not span a `:` — otherwise the trailing-variable template would
/// swallow the `…:pr:{n}:explain` / `…:pr:{n}:review` rows (a trailing `{var}`
/// captures to the end of the IRI, and resolution is first-match-wins). The
/// probe placeholder (`probe`) carries no `:`, so the row still survives the
/// manifold's probe-expansion.
struct PrPageRow {
    repo: String,
    template: UriTemplate,
}

impl PrPageRow {
    fn new(repo: &str) -> Self {
        PrPageRow {
            repo: repo.to_string(),
            template: UriTemplate::parse(format!("urn:repo:{repo}:pr:{{n}}"))
                .expect("the pr template is valid"),
        }
    }
}

impl Grammar for PrPageRow {
    fn match_iri(&self, iri: &Iri) -> Option<Bindings> {
        let mut bindings = self.template.match_iri(iri)?;
        if bindings.get("n")?.contains(':') {
            return None;
        }
        bindings.insert("repo", self.repo.as_str());
        Some(bindings)
    }

    fn pattern(&self) -> String {
        self.template.source().to_string()
    }
}

/// Bind the data pages (`prs` + `pr:{n}`) for every root — every space
/// variant carries them: they need no store and no LLM, only the runtime
/// facades. `store` (when mounted) gives the PR page its annotations overlay;
/// `explain` gates the explain affordance exactly like the file faces.
pub(crate) fn bind_pages(
    space: EndpointSpace,
    roots: &Roots,
    archive: Option<&Arc<Archive>>,
    config: Option<&Arc<ExplainConfig>>,
) -> EndpointSpace {
    let prs: Arc<dyn Endpoint> = Arc::new(PrsEndpoint {
        roots: Arc::clone(roots),
    });
    let space = bind_family(space, roots, prs, Some("prs"), None);
    // The contextual listing is its own row AND endpoint: its argument
    // surface (state has no `closed`, limit caps a synthesized merge) and its
    // description differ from the repo-wide passthrough above, and one
    // describe() cannot honestly cover both.
    let scoped: Arc<dyn Endpoint> = Arc::new(PrsScopedEndpoint {
        roots: Arc::clone(roots),
    });
    let mut space = bind_family(space, roots, scoped, None, Some("prs:{path}"));
    let page: Arc<dyn Endpoint> = Arc::new(PrEndpoint {
        roots: Arc::clone(roots),
        archive: archive.map(Arc::clone),
        explain: config.is_some(),
        config: config.map(Arc::clone),
    });
    for name in roots.keys() {
        space = space.bind_arc(PrPageRow::new(name), Arc::clone(&page));
    }
    space
}

/// Bind the derived layers (`pr:{n}:explain` + `pr:{n}:review`) — they ride
/// with the explanation family: same LLM seam, same store.
pub(crate) fn bind_explain(
    space: EndpointSpace,
    roots: &Roots,
    config: &Arc<ExplainConfig>,
) -> EndpointSpace {
    let explain: Arc<dyn Endpoint> = Arc::new(PrExplainEndpoint {
        roots: Arc::clone(roots),
        config: Arc::clone(config),
    });
    let space = bind_family(space, roots, explain, None, Some("pr:{n}:explain"));
    let review: Arc<dyn Endpoint> = Arc::new(PrReviewEndpoint {
        roots: Arc::clone(roots),
        config: Arc::clone(config),
    });
    bind_family(space, roots, review, None, Some("pr:{n}:review"))
}

/// The `n` binding as a PR number.
fn pr_binding(inv: &Invocation<'_>) -> Result<u64> {
    let n = inv
        .bindings
        .get("n")
        .ok_or_else(|| Error::MissingArgument("n (the pull-request number)".to_string()))?;
    n.parse().map_err(|_| Error::InvalidArgument {
        name: "n".to_string(),
        detail: format!("`{n}` is not a pull-request number"),
    })
}

// --- the listing endpoint -----------------------------------------------------

struct PrsEndpoint {
    roots: Roots,
}

#[async_trait]
impl Endpoint for PrsEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "browse-prs does not support the {:?} verb",
                inv.request.verb
            )));
        }
        let (repo, root) = repo_root(inv, &self.roots)?;
        granted(inv, repo)?;
        // The 0.1.4 facade args, forwarded when the invocation carries them. Since
        // core 0.1.105 the kernel injects a DECLARED default into the invocation,
        // so `state` always arrives (`open` when the caller named none, the same
        // default the facade declares for itself) and is always forwarded.
        // Raw faces and embedded previews still forward limit= only if supplied.
        let embed = inv.optional_str("chrome")?.is_some_and(|c| c == "embed");
        let mut args = vec![dir_arg(root)];
        for name in ["state", "limit"] {
            if let Some(value) = inv.optional_str(name)? {
                args.push((name, value.to_string()));
            }
        }
        match inv.optional_str("as")?.unwrap_or("text/plain") {
            // The structured face is the facade's own `--json` export, passed
            // through verbatim (number/title/headRefName/updatedAt/state rows).
            t if t.starts_with("application/json") => {
                let mut args = args;
                args.push(("as", "application/json".to_string()));
                facade(inv, FACADE_LIST, &args).await
            }
            t if t.starts_with("text/html") => {
                let limit = if embed {
                    // The root tree's recent-PRs preview is still rows-only.
                    None
                } else {
                    let limit = match inv.optional_str("limit")? {
                        Some(value) => {
                            value
                                .parse::<u32>()
                                .ok()
                                .filter(|&n| n > 0)
                                .ok_or_else(|| Error::InvalidArgument {
                                    name: "limit".to_string(),
                                    detail: "must be a positive PR count".to_string(),
                                })? as usize
                        }
                        None => PR_PAGE_SIZE,
                    }
                    .min(PR_SEARCH_WINDOW);
                    // Ask for one extra row so even an exactly full final page
                    // won't offer a continuation. Never probe past the search cap.
                    args.retain(|(name, _)| *name != "limit");
                    args.push(("limit", (limit + 1).min(PR_SEARCH_WINDOW).to_string()));
                    Some(limit)
                };
                let listing = facade(inv, FACADE_LIST, &args).await?;
                let text = String::from_utf8_lossy(&listing.bytes);
                let state = inv.optional_str("state")?.unwrap_or("open");
                Ok(repr_utf8("text/html", prs_html(repo, &text, state, limit)))
            }
            // The default face is the facade's text contract, untouched:
            // number⇥title⇥state⇥branch⇥updated per line, empty = no PRs.
            _ => facade(inv, FACADE_LIST, &args).await,
        }
    }

    fn name(&self) -> &str {
        "browse-prs"
    }

    fn describe(&self) -> Description {
        prs_description()
    }
}

/// `repo` is not an ArgSpec: every advertised row fixes the root in its
/// pattern (see `crate::bind_family`); the binding is grammar-injected.
fn prs_description() -> Description {
    Description::new("browse-prs")
        .title("Pull requests of a browse root")
        .summary(
            "The pull requests of a configured browse root — urn:repo:{repo}:prs, \
             resolved through the kernel from ikigai-repo's urn:repo:pr:list facade run \
             in the root's directory (the facades must be mounted in the composition and \
             enforce their own exec capability; unmounted, this answers a typed NotFound \
             naming the gap). state= defaults to open. For text, JSON and embedded HTML, \
             limit= is forwarded when supplied (the facade defaults to 30). Full HTML \
             shows 30 rows by default and can request more up to GitHub's search window. \
             text/plain (default) is one number<TAB>title<TAB>state<TAB>branch<TAB>updated \
             line per PR — an empty \
             body means no matching PRs, not an error; as=application/json passes the \
             facade's structured rows through; as=text/html renders the listing with \
             each PR linking its page (urn:repo:{repo}:pr:{n}) — chrome=embed serves \
             the rows-only fragment for embedding (the root tree's lazy recent-PRs \
             block). urn:repo:{repo}:prs:{path} scopes the listing to the PRs that \
             touched that path. Live and uncacheable.",
        )
        .verb(Verb::Source)
        .verb(Verb::Meta)
        .requires(CAP_WILDCARD)
        .input(
            ArgSpec::new("state")
                .optional()
                .class(crate::XSD_STRING)
                .summary("filter by state, forwarded to the facade")
                .one_of(["open", "closed", "merged", "all"])
                .default_value("open"),
        )
        .input(
            ArgSpec::new("limit")
                .optional()
                .class("http://www.w3.org/2001/XMLSchema#integer")
                .summary("at most this many PRs, most recently updated first"),
        )
        .input(
            ArgSpec::new("chrome")
                .optional()
                .class(crate::XSD_STRING)
                .summary("embed renders the html rows only (no crumbs/wrapper)")
                .one_of(["full", "embed"])
                .default_value("full"),
        )
        .input(
            ArgSpec::new("as")
                .optional()
                .class(crate::XSD_STRING)
                .summary("the face to render")
                .one_of(["text/plain", "application/json", "text/html"])
                .default_value("text/plain"),
        )
        .output("text/plain;charset=utf-8")
        .output("application/json")
        .output("text/html;charset=utf-8")
}

/// One listing `<li>`: the PR page link, the state badge (uppercase keyword,
/// empty = none), branch, updated. Shared by the repo-wide and path-scoped
/// listings so the two render identically.
fn pr_row_li(repo: &str, n: u64, title: &str, state: &str, branch: &str, updated: &str) -> String {
    let state_span = if state.is_empty() {
        String::new()
    } else {
        format!(
            " <span class=\"browse-pr-state\">{}</span>",
            html_text(state)
        )
    };
    format!(
        "<li><button class=\"browse-pr\" hx-get=\"/k/source {iri} as=text/html\" \
         hx-target=\"#browse\" hx-swap=\"innerHTML\">#{n} {title}</button>{state_span} \
         <span class=\"browse-pr-branch\">{branch}</span> \
         <span class=\"browse-pr-updated\">{updated}</span></li>",
        iri = attr(&pr_iri(repo, n)),
        title = html_text(title),
        branch = html_text(branch),
        updated = html_text(updated),
    )
}

/// Wrap rendered rows in the listing `<ul>` (or the friendly empty state).
fn prs_list_body(rows: String) -> String {
    if rows.is_empty() {
        "<p class=\"browse-prs-empty\">no pull requests</p>".to_string()
    } else {
        format!("<ul class=\"browse-prs\">{rows}</ul>")
    }
}

/// The listing page's scope line: which states it shows, in words, and a button to each other
/// state. Without it the open-only default looks like a list that lost most of its rows.
/// `state` is the invocation's, the facade's `open` when the caller named none.
fn prs_state_line(repo: &str, state: &str) -> String {
    const STATES: [(&str, &str); 4] = [
        ("all", "all pull requests, most recently updated first"),
        ("open", "open pull requests"),
        ("merged", "merged pull requests"),
        ("closed", "closed pull requests"),
    ];
    let shown = STATES
        .iter()
        .find(|(s, _)| *s == state)
        .map_or("pull requests", |(_, words)| words);
    let mut out = format!("<p class=\"browse-prs-scope\">{shown}");
    for (other, _) in STATES.iter().filter(|(s, _)| *s != state) {
        out.push_str(&format!(
            " &#183; <button class=\"browse-crumb\" hx-get=\"/k/source {} as=text/html\" \
             hx-target=\"#browse\" hx-swap=\"innerHTML\">{other}</button>",
            attr(&format!("{} state={other}", prs_iri(repo))),
        ));
    }
    out.push_str("</p>");
    out
}

fn prs_html(repo: &str, listing: &str, state: &str, limit: Option<usize>) -> String {
    let mut rows = String::new();
    let mut shown = 0;
    let mut more = false;
    for line in listing.lines() {
        let mut cols = line.split('\t');
        let (Some(number), Some(title)) = (cols.next(), cols.next()) else {
            continue;
        };
        let Ok(n) = number.parse::<u64>() else {
            continue;
        };
        // The 0.1.4 text contract inserts state THIRD (number⇥title⇥state⇥
        // branch⇥updated); gh's uppercase keywords are the discriminator, so
        // a 0.1.3 four-column line (a branch name here) parses as stateless
        // with its remaining columns intact.
        let third = cols.next().unwrap_or("");
        let (state, branch) = if matches!(third, "OPEN" | "CLOSED" | "MERGED") {
            (third, cols.next().unwrap_or(""))
        } else {
            ("", third)
        };
        let updated = cols.next().unwrap_or("");
        if limit == Some(shown) {
            more = true;
            break;
        }
        rows.push_str(&pr_row_li(repo, n, title, state, branch, updated));
        shown += 1;
    }
    let body = prs_list_body(rows);
    let Some(limit) = limit else {
        return body;
    };
    let mut out = String::from("<div class=\"browse\">");
    out.push_str(&pr_crumbs(repo, None, None));
    out.push_str(&prs_state_line(repo, state));
    out.push_str(&body);
    out.push_str(&prs_summary(repo, state, limit, shown, more));
    out.push_str("</div>");
    out
}

/// htmx restores focus by ID after replacing the fragment. Keep that ID on the
/// next button or, if there is no next request, on the final count. The explicit
/// focus-scroll keeps the restored focus in view as the list gets longer.
fn prs_summary(repo: &str, state: &str, limit: usize, shown: usize, more: bool) -> String {
    let noun = if shown == 1 {
        "pull request"
    } else {
        "pull requests"
    };
    if more && limit < PR_SEARCH_WINDOW {
        let next = (limit * 2).min(PR_SEARCH_WINDOW);
        let target = attr(&format!("{} state={state} limit={next}", prs_iri(repo)));
        format!(
            "<p id=\"browse-prs-count\">Showing {shown} {noun}. More are available.</p>\
             <button type=\"button\" id=\"browse-prs-more\" class=\"browse-prs-more\" \
             aria-describedby=\"browse-prs-count\" \
             hx-get=\"/k/source {target} as=text/html\" hx-target=\"#browse\" \
             hx-swap=\"innerHTML focus-scroll:true\">Show more pull requests</button>"
        )
    } else {
        let note = if shown == PR_SEARCH_WINDOW {
            " GitHub search only exposes the first 1,000 results. Older pull requests may exist."
        } else {
            ""
        };
        format!("<p id=\"browse-prs-more\" tabindex=\"-1\">Showing {shown} {noun}.{note}</p>")
    }
}

// --- the path-scoped listing --------------------------------------------------

/// One synthesized row of the contextual listing — the shape both text and
/// json faces serve. `branch` is empty for merged-from-log rows (the log
/// knows the subject and date, not the branch — and a per-row `pr:view`
/// round-trip is exactly the fan-out this listing refuses).
struct ScopedRow {
    number: u64,
    title: String,
    state: String,
    branch: String,
    updated: String,
}

/// Extract the squash-merge convention from a commit subject: a trailing
/// `(#N)` names the PR the commit merged. Returns the number and the subject
/// with the suffix stripped (the row's title). A subject without the suffix
/// (a merge-commit repo, a hand-written message) is simply not a PR row —
/// fewer rows, never wrong ones.
fn merged_pr_subject(subject: &str) -> Option<(u64, String)> {
    let open = subject.rfind("(#")?;
    let digits = subject[open + 2..].strip_suffix(')')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = digits.parse().ok()?;
    Some((n, subject[..open].trim_end().to_string()))
}

/// Does `file` sit at or under the scope path?
fn under_scope(file: &str, scope: &str) -> bool {
    file == scope
        || file
            .strip_prefix(scope)
            .is_some_and(|rest| rest.starts_with('/'))
}

struct PrsScopedEndpoint {
    roots: Roots,
}

#[async_trait]
impl Endpoint for PrsScopedEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "browse-prs-scoped does not support the {:?} verb",
                inv.request.verb
            )));
        }
        let (repo, root) = repo_root(inv, &self.roots)?;
        granted(inv, repo)?;
        // The scope is a HISTORY filter, never a filesystem lookup: `..` and
        // absolute segments are rejected lexically, but the path is not
        // required to exist — a deleted directory's PR history is still real.
        let rel = crate::path_binding(inv)?;
        if rel.is_empty() {
            return Err(Error::MissingArgument("path".to_string()));
        }
        crate::lexical_jail(&rel)?;
        let scope = rel.trim_end_matches('/').to_string();

        let embed = inv.optional_str("chrome")?.is_some_and(|c| c == "embed");
        let state = match inv.optional_str("state")?.unwrap_or("all") {
            s @ ("open" | "merged" | "all") => s.to_string(),
            other => {
                return Err(Error::InvalidArgument {
                    name: "state".to_string(),
                    detail: format!(
                        "`{other}` is not open, merged, or all (a closed-unmerged PR leaves \
                         no merge commit to find, so `closed` is not offered here)"
                    ),
                })
            }
        };
        let limit: Option<usize> = match inv.optional_str("limit")? {
            Some(value) => Some(value.parse().map_err(|_| Error::InvalidArgument {
                name: "limit".to_string(),
                detail: format!("`{value}` is not a number"),
            })?),
            None => None,
        };

        let mut rows: Vec<ScopedRow> = Vec::new();
        let mut seen: BTreeSet<u64> = BTreeSet::new();

        // Open PRs: list (recency order), then intersect each PR's changed
        // files with the scope. The fan-out is bounded at OPEN_PROBE probes —
        // the facade's limit= keeps the listing itself that short.
        if state != "merged" {
            let listing = facade(
                inv,
                FACADE_LIST,
                &[
                    ("state", "open".to_string()),
                    ("limit", OPEN_PROBE.to_string()),
                    ("as", "application/json".to_string()),
                    dir_arg(root),
                ],
            )
            .await?;
            let parsed: serde_json::Value =
                serde_json::from_slice(&listing.bytes).map_err(|e| {
                    Error::Endpoint(format!("browse: `{FACADE_LIST}` did not return JSON: {e}"))
                })?;
            for pr in parsed.as_array().map(Vec::as_slice).unwrap_or_default() {
                let Some(n) = pr.get("number").and_then(|v| v.as_u64()) else {
                    continue;
                };
                let files =
                    facade(inv, FACADE_FILES, &[("pr", n.to_string()), dir_arg(root)]).await?;
                let files = String::from_utf8_lossy(&files.bytes).into_owned();
                // Leading and trailing whitespace belong to the path, not the framing.
                if !files.lines().any(|f| under_scope(f, &scope)) {
                    continue;
                }
                let text = |key: &str| {
                    pr.get(key)
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                };
                seen.insert(n);
                rows.push(ScopedRow {
                    number: n,
                    title: text("title"),
                    state: {
                        let s = text("state");
                        if s.is_empty() {
                            "OPEN".to_string()
                        } else {
                            s
                        }
                    },
                    branch: text("headRefName"),
                    updated: text("updatedAt"),
                });
            }
        }

        // Merged PRs: one path-scoped log call, subjects mined for the
        // squash-merge `(#N)` convention, deduped in log order (= recency).
        if state != "open" {
            let log = facade(
                inv,
                FACADE_LOG,
                &[
                    ("path", scope.clone()),
                    ("limit", LOG_WINDOW.to_string()),
                    ("as", "application/json".to_string()),
                    dir_arg(root),
                ],
            )
            .await?;
            let parsed: serde_json::Value = serde_json::from_slice(&log.bytes).map_err(|e| {
                Error::Endpoint(format!("browse: `{FACADE_LOG}` did not return JSON: {e}"))
            })?;
            for entry in parsed.as_array().map(Vec::as_slice).unwrap_or_default() {
                let subject = entry.get("subject").and_then(|v| v.as_str()).unwrap_or("");
                let Some((n, title)) = merged_pr_subject(subject) else {
                    continue;
                };
                if !seen.insert(n) {
                    continue;
                }
                rows.push(ScopedRow {
                    number: n,
                    title,
                    state: "MERGED".to_string(),
                    branch: String::new(),
                    updated: entry
                        .get("date")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                });
            }
        }

        let truncated = limit.is_some_and(|limit| rows.len() > limit);
        if let Some(limit) = limit {
            rows.truncate(limit);
        }

        match inv.optional_str("as")?.unwrap_or("text/plain") {
            t if t.starts_with("application/json") => {
                let rows: Vec<serde_json::Value> = rows
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "number": r.number,
                            "title": r.title,
                            "state": r.state,
                            "branch": r.branch,
                            "updated": r.updated,
                        })
                    })
                    .collect();
                Ok(repr(
                    "application/json",
                    serde_json::Value::Array(rows).to_string(),
                ))
            }
            t if t.starts_with("text/html") => {
                let lis: String = rows
                    .iter()
                    .map(|r| pr_row_li(repo, r.number, &r.title, &r.state, &r.branch, &r.updated))
                    .collect();
                let body = prs_list_body(lis);
                if embed {
                    // The rows-only fragment: the embedding page (a tree
                    // page's lazy block) already carries crumbs and a
                    // scope-naming heading.
                    return Ok(repr_utf8("text/html", body));
                }
                let mut out = String::from("<div class=\"browse\">");
                out.push_str(&crate::crumb_trail(&[
                    (repo.to_string(), Some(crate::tree_iri(repo, ""))),
                    ("prs".to_string(), Some(prs_listing_target(repo))),
                    (scope.clone(), None),
                ]));
                out.push_str(&format!(
                    "<p class=\"browse-prs-scope\">pull requests touching {}/&#8230;</p>",
                    html_text(&scope)
                ));
                let window = match state.as_str() {
                    "open" => format!("Checks the {OPEN_PROBE} most recently updated open pull requests."),
                    "merged" => format!("Scans the last {LOG_WINDOW} commits touching this path for squash merges."),
                    _ => format!(
                        "Scans the last {LOG_WINDOW} commits touching this path for squash merges and \
                         checks the {OPEN_PROBE} most recently updated open pull requests."
                    ),
                };
                out.push_str(&format!("<p>{window}</p>"));
                out.push_str(&body);
                if truncated {
                    out.push_str(&format!(
                        "<p>Showing {} of the pull requests found within this window.</p>",
                        rows.len()
                    ));
                }
                out.push_str("</div>");
                Ok(repr_utf8("text/html", out))
            }
            _ => {
                let text: String = rows
                    .iter()
                    .map(|r| {
                        format!(
                            "{}\t{}\t{}\t{}\t{}\n",
                            r.number, r.title, r.state, r.branch, r.updated
                        )
                    })
                    .collect();
                Ok(repr_utf8("text/plain", text))
            }
        }
    }

    fn name(&self) -> &str {
        "browse-prs-scoped"
    }

    fn describe(&self) -> Description {
        prs_scoped_description()
    }
}

/// `repo` is not an ArgSpec — see [`prs_description`]'s note.
fn prs_scoped_description() -> Description {
    Description::new("browse-prs-scoped")
        .title("Pull requests touching a path")
        .summary(
            "The pull requests of a configured browse root that touched anything at or \
             under a path — urn:repo:{repo}:prs:{path}, newest first. Open PRs come from \
             ikigai-repo's urn:repo:pr:list facade intersected per-PR with \
             urn:repo:pr:files (the changed paths; ikigai-repo >= 0.1.5), bounded to the \
             20 most recently updated open PRs; merged PRs are mined from the \
             path-scoped commit log (urn:repo:log path=, the last 100 path-touching \
             commits) by the squash-merge CONVENTION that a subject ends `(#N)` — a repo \
             that merges without squashing simply yields fewer merged rows, never wrong \
             ones. Closed-unmerged PRs leave no commit and are not probed (state= offers \
             open, merged, all; default all). The path is a history scope, not a \
             filesystem lookup — a deleted directory's PR history still lists, and a \
             path with no PR history is an empty listing, not an error. Open rows first \
             (list recency), then merged rows (log order), deduped by number; limit= \
             caps the combined listing. text/plain (default) is one \
             number<TAB>title<TAB>state<TAB>branch<TAB>updated line per PR (branch empty \
             on merged-from-log rows); as=application/json the synthesized rows \
             ({number, title, state, branch, updated}); as=text/html the listing labeled \
             with its scope, each PR linking its page — chrome=embed serves the \
             rows-only fragment (subdirectory tree pages' lazy recent-PRs block). The \
             facades must be mounted in the composition and enforce their own exec \
             capability; unmounted, this answers a typed NotFound naming the gap. Live \
             and uncacheable.",
        )
        .verb(Verb::Source)
        .verb(Verb::Meta)
        .requires(CAP_WILDCARD)
        .input(
            ArgSpec::new("path")
                .binding()
                .class(crate::XSD_STRING)
                .summary(
                    "the scope: a directory or file path within the root, percent-encoded \
                     — filters history, need not exist on disk",
                ),
        )
        .input(
            ArgSpec::new("state")
                .optional()
                .class(crate::XSD_STRING)
                .summary(
                    "open (probed via changed files), merged (mined from the path-scoped \
                     log), or all",
                )
                .one_of(["open", "merged", "all"])
                .default_value("all"),
        )
        .input(
            ArgSpec::new("limit")
                .optional()
                .class("http://www.w3.org/2001/XMLSchema#integer")
                .summary("at most this many rows after the open+merged merge"),
        )
        .input(
            ArgSpec::new("chrome")
                .optional()
                .class(crate::XSD_STRING)
                .summary("embed renders the html rows only (no crumbs/scope label)")
                .one_of(["full", "embed"])
                .default_value("full"),
        )
        .input(
            ArgSpec::new("as")
                .optional()
                .class(crate::XSD_STRING)
                .summary("the face to render")
                .one_of(["text/plain", "application/json", "text/html"])
                .default_value("text/plain"),
        )
        .output("text/plain;charset=utf-8")
        .output("application/json")
        .output("text/html;charset=utf-8")
}

// --- the PR page --------------------------------------------------------------

struct PrEndpoint {
    roots: Roots,
    archive: Option<Arc<Archive>>,
    explain: bool,
    /// The explanation config when that family is mounted: the PR page uses
    /// it to say what its explain button will cost (see [`explain_status_html`]).
    config: Option<Arc<ExplainConfig>>,
}

#[async_trait]
impl Endpoint for PrEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "browse-pr does not support the {:?} verb",
                inv.request.verb
            )));
        }
        let (repo, root) = repo_root(inv, &self.roots)?;
        granted(inv, repo)?;
        let n = pr_binding(inv)?;
        let focus = inv.optional_str("focus")?;
        let view = view(inv, root, n).await?;
        let diff = diff_text(inv, root, n).await?;
        let include = crate::include_annotations(inv)?;
        let target = pr_iri(repo, n);
        match inv.optional_str("as")?.unwrap_or("text/plain") {
            t if t.starts_with("text/html") => {
                // The overlay when the annotation store is mounted: markers on
                // annotated diff lines plus the panel with its create form
                // targeting THIS PR — the diff text is the anchor surface.
                let overlay = self
                    .archive
                    .as_deref()
                    .map(|archive| annotate::target_overlay(archive, &target, &diff, focus))
                    .transpose()?;
                let (marked, panel) = overlay.unwrap_or_default();
                let status = match &self.config {
                    Some(config) if self.explain => {
                        Some(explain_status_html(inv, config, repo, n, &view).await?)
                    }
                    _ => None,
                };
                Ok(repr_utf8(
                    "text/html",
                    pr_html(repo, n, &view, &diff, &marked, &panel, status.as_deref()),
                ))
            }
            t if t.starts_with("application/json") => {
                let mut json = serde_json::json!({
                    "number": view.number,
                    "title": view.title,
                    "state": view.state,
                    "draft": view.draft,
                    "author": view.author,
                    "head_ref": view.head_ref,
                    "base_ref": view.base_ref,
                    "head_ref_oid": view.head_oid,
                    "updated_at": view.updated_at,
                    "url": view.url,
                    "body": view.body,
                    "diff": diff,
                });
                if include {
                    json["annotations"] = self.included(&target, &diff)?.json();
                }
                Ok(repr("application/json", json.to_string()))
            }
            _ => {
                let mut out = format!("#{} {}\n{}\n", view.number, view.title, view.summary_line());
                out.push_str(&format!("head {}\n", view.head_oid));
                if !view.url.is_empty() {
                    out.push_str(&view.url);
                    out.push('\n');
                }
                if !view.body.trim().is_empty() {
                    out.push('\n');
                    out.push_str(view.body.trim());
                    out.push('\n');
                }
                out.push('\n');
                out.push_str(&diff);
                if include {
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push('\n');
                    out.push_str(&self.included(&target, &diff)?.margin_text());
                }
                Ok(repr_utf8("text/plain", out))
            }
        }
    }

    fn name(&self) -> &str {
        "browse-pr"
    }

    fn describe(&self) -> Description {
        pr_description(self.archive.is_some(), self.explain)
    }
}

impl PrEndpoint {
    /// The `annotations=include` payload: the PR's annotations reconciled
    /// against the very diff being served. Fails loud when no store is
    /// mounted — the manifold only offers the arg when one is.
    fn included(&self, target: &str, diff: &str) -> Result<Included> {
        let Some(archive) = self.archive.as_deref() else {
            return Err(Error::InvalidArgument {
                name: "annotations".to_string(),
                detail: "no annotation store is mounted (space_with_annotations / \
                         space_with_explain)"
                    .to_string(),
            });
        };
        annotate::included_for_target_text(archive, target, diff)
    }
}

/// `repo` is not an ArgSpec — see [`prs_description`]'s note.
fn pr_description(has_store: bool, explain: bool) -> Description {
    let mut summary = String::from(
        "One pull request of a configured browse root — urn:repo:{repo}:pr:{n}: \
         metadata (from ikigai-repo's urn:repo:pr:view json face, run in the root's \
         directory) plus the unified diff (urn:repo:pr:diff) — the facades must be \
         mounted in the composition and enforce their own exec capability; unmounted, \
         this answers a typed NotFound naming the gap. The DIFF TEXT is the annotation \
         surface: annotations target this PR IRI and quote diff lines, drifting exactly \
         like file annotations. text/plain (default) is the metadata header + diff; \
         as=application/json the structured record (author is an object, head_ref_oid \
         the head commit); as=text/html the page — highlighted diff with line anchors \
         and, when the annotation store is mounted, annotated-line markers and the \
         annotations panel with its create form targeting this PR. Live and uncacheable.",
    );
    if explain {
        summary.push_str(
            " The html face links the PR's explain resource (urn:repo:{repo}:pr:{n}:explain).",
        );
    }
    let mut description = Description::new("browse-pr")
        .title("Pull request page (metadata + diff)")
        .summary(summary)
        .verb(Verb::Source)
        .verb(Verb::Meta)
        .requires(CAP_WILDCARD)
        .input(
            ArgSpec::new("n")
                .binding()
                .class("http://www.w3.org/2001/XMLSchema#integer")
                .summary("the pull-request number"),
        );
    if has_store {
        description = description.input(
            ArgSpec::new("annotations")
                .optional()
                .class(crate::XSD_STRING)
                .summary(
                    "include folds the PR's annotations in, drift-reconciled against the \
                     very diff served (the html face already renders them)",
                )
                .one_of(["include", "true", "false"])
                .default_value("false"),
        );
        description = description.input(crate::focus_input());
    }
    description
        .input(
            ArgSpec::new("as")
                .optional()
                .class(crate::XSD_STRING)
                .summary("the face to render")
                .one_of(["text/plain", "application/json", "text/html"])
                .default_value("text/plain"),
        )
        .output("text/plain;charset=utf-8")
        .output("application/json")
        .output("text/html;charset=utf-8")
}

/// The PR page's explain control's progress-and-cost family name: its ids are
/// `browse-pr-explain-busy` / `browse-pr-explain-cost`.
const PR_EXPLAIN_KIND: &str = "pr-explain";

/// What the PR page's explain button will do, rendered INLINE rather than
/// loaded from a status resource as the file face's are. The archive key here
/// is the HEAD COMMIT, which this page has just read from GitHub; a separate
/// status resource would have to read it again (a second `gh` call per page
/// view) to answer the same question. The page is a live read already, so the
/// cost added here is one model-identity resolve and one store read.
///
/// The key is computed exactly as [`PrExplainEndpoint`] computes it before it
/// derives, so the line agrees with the click.
async fn explain_status_html(
    inv: &Invocation<'_>,
    config: &ExplainConfig,
    repo: &str,
    n: u64,
    view: &PrView,
) -> Result<String> {
    let model = model_label(inv, &config.pr_provider, &config.pr_model_label).await;
    let tag = format!("{PR_PROMPT_VERSION}@{model}");
    let archived = load_entry(
        &config.archive,
        &entry_iri(repo, &pr_rel(n), &view.head_oid, &tag),
    )?
    .is_some();
    let (cost, note) = match archived {
        true => (
            format!(
                "explain: already explained at this head commit by {model} — opens instantly \
                 from the archive, no model call."
            ),
            None,
        ),
        false => (
            format!(
                "explain: not yet explained at this head commit — {model} will write it from \
                 the diff, which may take a while. After that it opens instantly."
            ),
            Some(format!(
                "Explaining with {model}… writing a first explanation of this pull request at \
                 its head commit, which may take a while."
            )),
        ),
    };
    Ok(crate::progress::status_html(
        PR_EXPLAIN_KIND,
        &cost,
        note.as_deref(),
    ))
}

#[allow(clippy::too_many_arguments)]
fn pr_html(
    repo: &str,
    n: u64,
    view: &PrView,
    diff: &str,
    marked: &BTreeMap<u64, Vec<annotate::Marker>>,
    panel: &str,
    explain_status: Option<&str>,
) -> String {
    let mut out = String::from("<div class=\"browse\">");
    out.push_str(&pr_crumbs(repo, Some(n), None));
    // No "pull requests" button: the `prs` crumb above is the way back to the listing, and a
    // second link to the same place beside it read as two different places (Brian, 2026-10-24).
    let mut actions = String::new();
    if explain_status.is_some() {
        actions.push_str(&format!(
            "<button class=\"browse-explain-link\" hx-get=\"/k/source {} as=text/html\" \
             hx-target=\"#browse\" hx-swap=\"innerHTML\"{}>explain</button>",
            attr(&pr_explain_iri(repo, n)),
            crate::progress::control_attrs(PR_EXPLAIN_KIND),
        ));
    }
    if !actions.is_empty() {
        out.push_str(&format!(
            "<nav class=\"browse-actions\" aria-label=\"Actions\">{actions}</nav>"
        ));
    }
    out.push_str(explain_status.unwrap_or_default());
    out.push_str(&format!(
        "<div class=\"browse-pr-meta\"><h3>#{} {}</h3>\
         <p class=\"browse-pr-line\">{}</p>\
         <p class=\"browse-pr-head\">head {}</p></div>",
        view.number,
        html_text(&view.title),
        html_text(&view.summary_line()),
        html_text(&view.head_oid),
    ));
    // The diff through the same highlighted, line-anchored view files get —
    // the `.diff` name selects the diff syntax; markers land like a file's.
    out.push_str(&highlight_html(&format!("pr-{n}.diff"), diff, marked));
    out.push_str(panel);
    out.push_str("</div>");
    out
}

// --- the explain layer --------------------------------------------------------

struct PrExplainEndpoint {
    roots: Roots,
    config: Arc<ExplainConfig>,
}

#[async_trait]
impl Endpoint for PrExplainEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        inv.optional_str("as")?;
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "browse-pr-explain does not support the {:?} verb",
                inv.request.verb
            )));
        }
        let (repo, root) = repo_root(inv, &self.roots)?;
        granted(inv, repo)?;
        let n = pr_binding(inv)?;
        let config = &self.config;

        // The archive key's backbone: the HEAD COMMIT, not the branch tip —
        // new commits re-key, force-pushes re-key, and the old entries stay.
        let view = view(inv, root, n).await?;
        let model = model_label(inv, &config.pr_provider, &config.pr_model_label).await;
        let current_tag = format!("{PR_PROMPT_VERSION}@{model}");
        let requested = inv.optional_str("version")?.map(str::to_string);
        let tag = requested.clone().unwrap_or_else(|| current_tag.clone());

        let iri = entry_iri(repo, &pr_rel(n), &view.head_oid, &tag);
        if let Some(entry) = load_entry(&config.archive, &iri)? {
            return pr_explain_face(inv, repo, n, &entry, false);
        }
        if let Some(tag) = requested {
            return Err(Error::NotFound(format!(
                "browse: no archived explanation of pr {n} at version `{tag}` for head {}",
                view.head_oid
            )));
        }

        // Miss under the current tag: derive from the diff, archive, serve.
        let ReadableDiff {
            text: diff,
            withheld,
        } = pr_diff(inv, root, n).await?;
        let prompt = format!(
            "{PR_PROMPT}\n\nRepository: {repo}\nPull request: #{} {}\nBranch: {} -> {}{}\n\n\
             ```diff\n{}\n```",
            view.number,
            view.title,
            view.head_ref,
            view.base_ref,
            withheld_note(&withheld),
            truncate(&diff, config.max_prompt_bytes),
        );
        let (text, ending) = ask_ending(
            inv,
            config,
            &config.pr_provider,
            SYSTEM_PROMPT,
            &prompt,
            config.pr_max_tokens,
            true,
        )
        .await?;
        // ★ An explanation the output budget CUT is refused, not archived (ledger #1055): the
        // key is the head commit, so an archived fragment would be served as the whole
        // explanation of that head for as long as it is the head, and nothing would re-derive
        // it. The evidence is the review passes' (`Answer::ending`, ledger #818, #1052): the
        // backend's `finish_reason` or token count says cut, or, when nothing says why it
        // stopped and the answer is long enough to have reached the budget, it does not end.
        if ending == Ending::Cut || (ending == Ending::Unknown && !body_ends(&text)) {
            return Err(Error::Endpoint(format!(
                "browse: `{}`'s explanation of pr {n} was cut at the output budget \
                 (max_tokens {}); nothing archived. Raise `ExplainConfig::pr_max_tokens` for \
                 this provider. The answer began: \"{}\"",
                config.pr_provider,
                config.pr_max_tokens,
                answer_excerpt(&text)
            )));
        }
        let entry = ArchiveEntry {
            iri,
            repo: repo.to_string(),
            rel: pr_rel(n),
            target_iri: pr_iri(repo, n),
            hash: view.head_oid.clone(),
            tag: current_tag,
            model,
            kind: "pr".to_string(),
            text,
            derived_at: inv.now().map(|t| iso8601(t.as_millis())),
        };
        store_entry(&config.archive, &entry)?;
        pr_explain_face(inv, repo, n, &entry, true)
    }

    fn name(&self) -> &str {
        "browse-pr-explain"
    }

    fn describe(&self) -> Description {
        pr_explain_description()
    }
}

fn pr_explain_face(
    inv: &Invocation<'_>,
    repo: &str,
    n: u64,
    entry: &ArchiveEntry,
    derived: bool,
) -> Result<Representation> {
    match inv.optional_str("as")?.unwrap_or("text/plain") {
        t if t.starts_with("application/json") => Ok(repr(
            "application/json",
            serde_json::json!({
                "text": entry.text,
                "content_hash": entry.hash,
                "version_tag": entry.tag,
                "derived": derived,
                "model": entry.model,
                "prompt_kind": entry.kind,
                "about": entry.target_iri,
            })
            .to_string(),
        )),
        t if t.starts_with("text/html") => {
            let mut out = String::from("<div class=\"browse\">");
            out.push_str(&pr_crumbs(repo, Some(n), Some("explain")));
            out.push_str(&format!(
                "<nav class=\"browse-actions\" aria-label=\"Actions\"><button class=\"browse-view-link\" \
                 hx-get=\"/k/source {} as=text/html\" hx-target=\"#browse\" \
                 hx-swap=\"innerHTML\">view pull request</button></nav>",
                attr(&entry.target_iri),
            ));
            out.push_str("<div class=\"browse-explain\">");
            for paragraph in entry.text.split("\n\n").filter(|p| !p.trim().is_empty()) {
                out.push_str(&format!("<p>{}</p>", html_text(paragraph.trim())));
            }
            out.push_str("</div>");
            let oid_short: String = entry.hash.chars().take(12).collect();
            out.push_str(&format!(
                "<p class=\"browse-provenance\">explained by {} · {} · head {}… · {}</p></div>",
                html_text(&entry.model),
                html_text(&entry.tag),
                html_text(&oid_short),
                if derived {
                    "derived now"
                } else {
                    "from the archive"
                },
            ));
            Ok(repr_utf8("text/html", out))
        }
        t if t.starts_with("text/turtle") => Ok(repr("text/turtle", explain_turtle(entry))),
        _ => Ok(repr_utf8("text/plain", entry.text.clone())),
    }
}

/// `repo` is not an ArgSpec — see [`prs_description`]'s note.
fn pr_explain_description() -> Description {
    asks_a_model(Description::new("browse-pr-explain"))
        .title("Pull-request explanation (archived derivation)")
        .summary(
            "An LLM-derived, review-shaped explanation of a pull request's diff — \
             urn:repo:{repo}:pr:{n}:explain — what the change does and what a reviewer \
             would look at, ARCHIVED by (repo, pr, headRefOid, version-tag): a PR \
             explanation is of a COMMIT, so new commits derive fresh and prior entries \
             stay addressable (version= for an older tag at the same head). Data flows \
             through ikigai-repo's pr facades (urn:repo:pr:view json for the head oid, \
             urn:repo:pr:diff for the material), run in the root's directory — the \
             facades must be mounted and enforce their own exec capability. text/plain \
             (default) is the text; as=application/json adds {content_hash (the head \
             oid), version_tag, derived}; as=text/html the page face with provenance; \
             as=text/turtle the archive entry's graph.",
        )
        .verb(Verb::Source)
        .verb(Verb::Meta)
        .requires(CAP_WILDCARD)
        .requires(CAP_NET)
        .input(
            ArgSpec::new("n")
                .binding()
                .class("http://www.w3.org/2001/XMLSchema#integer")
                .summary("the pull-request number"),
        )
        .input(
            ArgSpec::new("version")
                .optional()
                .class(crate::XSD_STRING)
                .summary(
                    "an archived version tag (e.g. pr-v1@qwen3-coder:30b) instead of the \
                     current one",
                ),
        )
        .input(
            ArgSpec::new("as")
                .optional()
                .class(crate::XSD_STRING)
                .summary("the face to render")
                .one_of(["text/plain", "application/json", "text/html", "text/turtle"])
                .default_value("text/plain"),
        )
        .output("text/plain;charset=utf-8")
        .output("application/json")
        .output("text/html;charset=utf-8")
        .output("text/turtle")
}

// --- the review layer ---------------------------------------------------------

struct PrReviewEndpoint {
    roots: Roots,
    config: Arc<ExplainConfig>,
}

impl PrReviewEndpoint {
    async fn run(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "browse-pr-review does not support the {:?} verb",
                inv.request.verb
            )));
        }
        let (repo, root) = repo_root(inv, &self.roots)?;
        granted(inv, repo)?;
        let n = pr_binding(inv)?;
        let config = &self.config;

        let view = view(inv, root, n).await?;
        // The diff is needed on BOTH paths: the anchor surface on a miss, the
        // drift-reconciliation surface on a hit.
        let ReadableDiff {
            text: diff,
            withheld,
        } = pr_diff(inv, root, n).await?;
        let model = model_label(inv, &config.review_provider, &config.review_model_label).await;
        let tag = format!("{PR_REVIEW_PROMPT_VERSION}@{model}");

        // `debug=raw` is the diagnosis face: derive one fresh answer and
        // return it UNPARSED — nothing minted, nothing archived, the archive
        // neither consulted nor written (a probe must never poison a key).
        let debug_raw = match inv.optional_str("debug")? {
            Some("raw") => true,
            Some(other) => {
                return Err(Error::InvalidArgument {
                    name: "debug".to_string(),
                    detail: format!("unknown debug face `{other}` (the one face is `raw`)"),
                })
            }
            None => false,
        };

        let iri = pass_iri(repo, &pr_rel(n), &view.head_oid, &tag);
        if !debug_raw {
            if let Some(entry) = load_pass(&config.archive, &iri)? {
                // The hit path mints NOTHING; the recorded set is reconciled
                // against the diff in hand.
                let included = annotate::included_for_ids(&config.archive, &entry.minted, &diff)?;
                return pr_review_face(inv, repo, n, &entry, false, &included);
            }
        }

        // Miss: derive one pass. Ask, parse, anchor in the diff, mint, archive.
        let prompt = format!(
            "{PR_REVIEW_PROMPT}\n\nRepository: {repo}\nPull request: #{} {}{}\n\n```diff\n{}\n```\
             \n\n{PR_REVIEW_REMINDER}",
            view.number,
            view.title,
            withheld_note(&withheld),
            truncate(&diff, config.max_prompt_bytes),
        );
        let (answer, ending) = ask_ending(
            inv,
            config,
            &config.review_provider,
            PR_REVIEW_SYSTEM_PROMPT,
            &prompt,
            config.review_max_tokens,
            true,
        )
        .await?;
        if debug_raw {
            return Ok(repr_utf8("text/plain", answer));
        }
        let (mut findings, mut malformed) = parse_findings(&answer);
        // ★ A finding cut off mid-sentence is REFUSED, not minted — the file
        // pass's rule (ledger #695, #818), from the same evidence (ledger
        // #1052). Only the LAST item can be cut by the output budget, and only
        // when the answer could have reached it: refused, it is counted with
        // the malformed items. An answer that provably stopped short of the
        // budget keeps its last note however it ends.
        //
        // The file pass also withholds a cut region's MEMO. A diff pass has no
        // equivalent to withhold: it writes no memo and carries nothing to a
        // later head, which asks about its whole diff again. What remains is
        // the case where the cut finding was the only one: the pass is then
        // refused below and archives nothing, so the key stays re-derivable.
        let cut = ending != Ending::Stopped && findings.last().is_some_and(|f| !body_ends(&f.note));
        if cut {
            findings.pop();
            malformed += 1;
        }
        if findings.is_empty() && cut {
            return Err(Error::Endpoint(format!(
                "browse: `{}` answered pr {n} with one finding, cut at the output budget \
                 mid-sentence (max_tokens {}); nothing archived. The answer began: \"{}\" — \
                 re-source with debug=raw for the full unparsed answer",
                config.review_provider,
                config.review_max_tokens,
                answer_excerpt(&answer)
            )));
        }
        if findings.is_empty() {
            // The error carries the answer's opening so the collapse is
            // diagnosable from the error itself (a label-free format, a
            // refusal, a ceiling-starved reply all read differently).
            return Err(Error::Endpoint(format!(
                "browse: `{}` returned no parseable QUOTE:/NOTE: findings for pr {n} \
                 (max_tokens {}); nothing archived. The answer began: \"{}\" — re-source \
                 with debug=raw for the full unparsed answer",
                config.review_provider,
                config.review_max_tokens,
                answer_excerpt(&answer)
            )));
        }

        let target = pr_iri(repo, n);
        // The minted annotations key their drift on the DIFF TEXT's hash (the
        // anchor surface); the pass keys on the head oid (the commit).
        let diff_hash = annotate::content_hash(diff.as_bytes());
        let created = inv.now().map(|t| iso8601(t.as_millis()));
        let mut minted = Vec::new();
        let mut orphaned_items = malformed;
        let mut suppressed_items = 0u64;
        for finding in &findings {
            match annotate::mint_pending_finding(
                &config.archive,
                &target,
                repo,
                "",
                &diff,
                &diff_hash,
                &finding.quote,
                &finding.note,
                finding.severity.as_deref(),
                &model,
                &iri,
                created.clone(),
                annotate::Surface::Diff,
            )? {
                annotate::Mint::Minted(finding_iri) => minted.push(finding_iri),
                annotate::Mint::Orphaned => orphaned_items += 1,
                // The same decline check the file pass runs, keyed on the PR
                // page: a re-review at a new head that repeats a declined
                // claim on the same diff line, byte for byte, is withheld and
                // counted (ledger #475).
                annotate::Mint::Withheld(_) => suppressed_items += 1,
            }
        }
        minted.sort();
        if minted.is_empty() && suppressed_items == 0 {
            return Err(Error::Endpoint(format!(
                "browse: none of the {} finding(s) for pr {n} anchored in the diff (every \
                 quote was misquoted); nothing archived",
                findings.len()
            )));
        }
        let entry = PassEntry {
            iri,
            repo: repo.to_string(),
            rel: pr_rel(n),
            target_iri: target,
            hash: view.head_oid.clone(),
            tag,
            model,
            minted,
            // A diff pass has no regions and no memo: it is one call over a
            // (policy-truncated) diff, keyed by the head commit.
            carried: Vec::new(),
            reused_regions: Vec::new(),
            derived_regions: Vec::new(),
            memo_bytes: 0,
            orphaned_items,
            suppressed_items,
            reviewed_bytes: Some(truncated_len(&diff, config.max_prompt_bytes) as u64),
            total_bytes: Some(diff.len() as u64),
            derived_at: created,
            // PR-page findings are never superseded (ledger #504).
            superseded: 0,
        };
        store_pass(&config.archive, &entry)?;
        let included = annotate::included_for_ids(&config.archive, &entry.minted, &diff)?;
        pr_review_face(inv, repo, n, &entry, true, &included)
    }
}

#[async_trait]
impl Endpoint for PrReviewEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        inv.optional_str("as")?;
        self.config.archive.changing(inv, self.run(inv)).await
    }

    fn name(&self) -> &str {
        "browse-pr-review"
    }

    fn describe(&self) -> Description {
        pr_review_description()
    }
}

fn pr_review_face(
    inv: &Invocation<'_>,
    repo: &str,
    n: u64,
    entry: &PassEntry,
    derived: bool,
    included: &Included,
) -> Result<Representation> {
    match inv.optional_str("as")?.unwrap_or("text/plain") {
        t if t.starts_with("application/json") => Ok(repr(
            "application/json",
            serde_json::json!({
                "about": entry.target_iri,
                "content_hash": entry.hash,
                "version_tag": entry.tag,
                "model": entry.model,
                "derived": derived,
                "minted": entry.minted,
                "orphaned_items": entry.orphaned_items,
                "suppressed_items": entry.suppressed_items,
                "reviewed_bytes": entry.reviewed_bytes,
                "total_bytes": entry.total_bytes,
                "derived_at": entry.derived_at,
                "annotations": included.json(),
            })
            .to_string(),
        )),
        t if t.starts_with("text/html") => {
            let mut out = String::from("<div class=\"browse\">");
            out.push_str(&pr_crumbs(repo, Some(n), Some("review")));
            out.push_str(&format!(
                "<nav class=\"browse-actions\" aria-label=\"Actions\"><button class=\"browse-view-link\" \
                 hx-get=\"/k/source {} as=text/html\" hx-target=\"#browse\" \
                 hx-swap=\"innerHTML\">view pull request</button></nav>",
                attr(&entry.target_iri),
            ));
            out.push_str(&included.panel_html(None));
            let oid_short: String = entry.hash.chars().take(12).collect();
            let mut provenance = format!(
                "reviewed by {} · {} · head {}… · {}",
                html_text(&entry.model),
                html_text(&entry.tag),
                html_text(&oid_short),
                if derived {
                    "derived now"
                } else {
                    "from the archive"
                },
            );
            if entry.orphaned_items > 0 {
                provenance.push_str(&format!(
                    " · {} item(s) did not anchor",
                    entry.orphaned_items
                ));
            }
            if let Some(note) = entry.coverage_note() {
                provenance.push_str(&html_text(&note));
            }
            out.push_str(&format!(
                "<p class=\"browse-provenance\">{provenance}</p></div>"
            ));
            Ok(repr_utf8("text/html", out))
        }
        t if t.starts_with("text/turtle") => Ok(repr("text/turtle", pass_turtle(entry))),
        _ => {
            let mut out = format!(
                "review by {} · {} · {} finding(s)",
                entry.model,
                entry.tag,
                entry.minted.len()
            );
            if entry.orphaned_items > 0 {
                out.push_str(&format!(
                    " · {} item(s) did not anchor",
                    entry.orphaned_items
                ));
            }
            if let Some(note) = entry.coverage_note() {
                out.push_str(&note);
            }
            out.push('\n');
            out.push_str(&included.margin_text());
            Ok(repr_utf8("text/plain", out))
        }
    }
}

/// `repo` is not an ArgSpec — see [`prs_description`]'s note.
fn pr_review_description() -> Description {
    asks_a_model(Description::new("browse-pr-review"))
        .title("Machine review pass over a pull request's diff")
        .summary(
            "A region-grain machine review of one pull request — \
             urn:repo:{repo}:pr:{n}:review. Source asks the review model for findings on \
             the DIFF (each an exact quote plus a reviewer's note), mints every anchored \
             finding as a real urn:iki:annotation: targeting the PR IRI (provenance: \
             dcterms:creator = the model, oa:motivatedBy oa:assessing, \
             prov:wasGeneratedBy = this pass) and ARCHIVES the pass by (repo, pr, \
             headRefOid, review-tag) — re-sourcing an unchanged head is an archive hit \
             that mints nothing; new commits are a fresh pass and the earlier pass's \
             annotations re-anchor or orphan as the diff drifts. Quotes that do not \
             anchor are counted (orphaned_items), never fatal; an exact repeat of a \
             finding a human DECLINED on this PR's diff (same quote, severity and note) \
             is withheld and counted (suppressed_items), and any other finding on a \
             declined line is minted carrying the prior decision (prior_decision). Data \
             flows through ikigai-repo's pr facades run in the root's directory — they \
             must be mounted and enforce their own exec capability. text/plain (default) \
             is the margin-notes digest; as=application/json adds {minted, \
             orphaned_items, suppressed_items, findings}; as=text/html the card page; \
             as=text/turtle the pass's provenance graph.",
        )
        .verb(Verb::Source)
        .verb(Verb::Meta)
        .requires(CAP_WILDCARD)
        // ⚠ NO `urn:cap:annotate`: the PR pass mints PENDING FINDINGS, exactly
        // like the file pass, and cannot reach the annotation family. See
        // `crate::review`'s description for why the absence is the point.
        .requires(CAP_NET)
        .input(
            ArgSpec::new("n")
                .binding()
                .class("http://www.w3.org/2001/XMLSchema#integer")
                .summary("the pull-request number"),
        )
        .input(
            ArgSpec::new("as")
                .optional()
                .class(crate::XSD_STRING)
                .summary("the face to render")
                .one_of(["text/plain", "application/json", "text/html", "text/turtle"])
                .default_value("text/plain"),
        )
        .input(
            ArgSpec::new("debug")
                .optional()
                .class(crate::XSD_STRING)
                .summary(
                    "raw: derive and return the model's unparsed answer (text/plain) — \
                     nothing parsed, minted, or archived; the parse-failure diagnosis face",
                )
                .one_of(["raw"]),
        )
        .output("text/plain;charset=utf-8")
        .output("application/json")
        .output("text/html;charset=utf-8")
        .output("text/turtle")
}

// --- tests --------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotate::CAP_ANNOTATE;
    use futures::executor::block_on;
    use ikigai_core::{Capability, Exact, Fallback, FnEndpoint, Kernel, ReprType};
    use oxigraph::store::Store;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    fn temp_dir() -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ikigai-browse-pr-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const OID: &str = "0123456789abcdef0123456789abcdef01234567";
    const DIFF: &str = "diff --git a/src/lib.rs b/src/lib.rs\n\
         --- a/src/lib.rs\n\
         +++ b/src/lib.rs\n\
         @@ -1,3 +1,4 @@\n \
         fn alpha() {}\n\
         +fn beta() {}\n \
         fn gamma() {}\n";
    const LIST: &str =
        "3\tAdd beta\tfeature/beta\t2026-08-09T12:00:00Z\n7\tFix <gamma>\tfix/g\t2026-08-08T09:30:00Z\n";

    /// The json face of the fake `pr:list` — the fields the scoped listing
    /// reads (number, title, state, headRefName, updatedAt).
    const LIST_JSON: &str = r#"[
        {"number":3,"title":"Add beta","state":"OPEN","headRefName":"feature/beta","updatedAt":"2026-08-09T12:00:00Z"},
        {"number":7,"title":"Fix <gamma>","state":"OPEN","headRefName":"fix/g","updatedAt":"2026-08-08T09:30:00Z"}]"#;

    /// The mutable state behind the fake ikigai-repo facades, plus a log of
    /// every call's args — the kernel-resolution seam the tests stub, exactly
    /// as the explain tests stub the LLM. `log_json` and `files` stub the
    /// 0.1.5 contract (`urn:repo:log path=` / `urn:repo:pr:files`) the
    /// scoped listing codes to; the hub live-verifies after both publishes.
    struct FakeRepo {
        list: Mutex<String>,
        list_json: Mutex<String>,
        view: Mutex<serde_json::Value>,
        diff: Mutex<Vec<u8>>,
        log_json: Mutex<String>,
        files: Mutex<BTreeMap<u64, String>>,
        calls: Mutex<Vec<(String, BTreeMap<String, String>)>>,
    }

    impl FakeRepo {
        fn new() -> Arc<Self> {
            Arc::new(FakeRepo {
                list: Mutex::new(LIST.to_string()),
                list_json: Mutex::new(LIST_JSON.to_string()),
                view: Mutex::new(serde_json::json!({
                    "number": 3,
                    "title": "Add beta",
                    "state": "OPEN",
                    "isDraft": false,
                    "headRefName": "feature/beta",
                    "headRefOid": OID,
                    "baseRefName": "main",
                    "author": {"login": "alice", "name": "Alice", "is_bot": false},
                    "updatedAt": "2026-08-09T12:00:00Z",
                    "url": "https://github.com/demo/demo/pull/3",
                    "body": "Adds beta between alpha and gamma.",
                })),
                diff: Mutex::new(DIFF.as_bytes().to_vec()),
                log_json: Mutex::new("[]".to_string()),
                files: Mutex::new(BTreeMap::new()),
                calls: Mutex::new(Vec::new()),
            })
        }

        fn set_log_json(&self, json: &str) {
            *self.log_json.lock().unwrap() = json.to_string();
        }

        fn set_files(&self, pr: u64, files: &str) {
            self.files.lock().unwrap().insert(pr, files.to_string());
        }

        fn set_diff(&self, diff: &str) {
            self.set_diff_bytes(diff.as_bytes());
        }

        /// A diff as the facade's raw bytes, which need not be UTF-8: gh passes
        /// a file's content through unchanged (ledger #5208).
        fn set_diff_bytes(&self, diff: &[u8]) {
            *self.diff.lock().unwrap() = diff.to_vec();
        }

        fn set_oid(&self, oid: &str) {
            self.view.lock().unwrap()["headRefOid"] = serde_json::Value::String(oid.to_string());
        }

        fn calls_to(&self, iri: &str) -> Vec<BTreeMap<String, String>> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|(i, _)| i == iri)
                .map(|(_, args)| args.clone())
                .collect()
        }
    }

    /// Bind the pr + log facades as deterministic fakes. Each declares the
    /// grant the real ikigai-repo (>= 0.6.0) module does — `urn:cap:exec:read:gh`
    /// for the pr facades, `urn:cap:exec:read:git` for `urn:repo:log` — so
    /// attenuation is exercised under the narrow published grants.
    fn fake_repo_space(state: &Arc<FakeRepo>) -> EndpointSpace {
        let mut space = EndpointSpace::new();
        for iri in [
            FACADE_LIST,
            FACADE_VIEW,
            FACADE_DIFF,
            FACADE_LOG,
            FACADE_FILES,
        ] {
            let state = Arc::clone(state);
            space = space.bind(
                Exact::new(iri),
                FnEndpoint::new("fake-repo", move |inv: &Invocation<'_>| {
                    let mut args = BTreeMap::new();
                    for name in ["pr", "dir", "as", "repo", "state", "limit", "path"] {
                        if let Ok(value) = inv.inline_str(name) {
                            args.insert(name.to_string(), value.to_string());
                        }
                    }
                    let want_json = args
                        .get("as")
                        .is_some_and(|a| a.starts_with("application/json"));
                    let pr_arg = args.get("pr").and_then(|v| v.parse::<u64>().ok());
                    let limit = args.get("limit").and_then(|v| v.parse().ok()).unwrap_or(30);
                    state.calls.lock().unwrap().push((iri.to_string(), args));
                    match iri {
                        FACADE_LIST if want_json => Ok(repr(
                            "application/json",
                            state.list_json.lock().unwrap().clone(),
                        )),
                        FACADE_LIST => {
                            let list = state.list.lock().unwrap();
                            let limited: String = list.split_inclusive('\n').take(limit).collect();
                            Ok(repr_utf8("text/plain", limited))
                        }
                        FACADE_VIEW => Ok(repr(
                            "application/json",
                            state.view.lock().unwrap().to_string(),
                        )),
                        FACADE_LOG => Ok(repr(
                            "application/json",
                            state.log_json.lock().unwrap().clone(),
                        )),
                        FACADE_FILES => {
                            let files = state.files.lock().unwrap();
                            let body = pr_arg
                                .and_then(|n| files.get(&n).cloned())
                                .unwrap_or_default();
                            Ok(repr_utf8("text/plain", body))
                        }
                        _ => Ok(Representation::new(
                            ReprType::new("text/plain"),
                            state.diff.lock().unwrap().clone(),
                        )),
                    }
                })
                .with_description(
                    Description::new("fake-repo").verb(Verb::Source).requires(
                        if iri == FACADE_LOG {
                            "urn:cap:exec:read:git"
                        } else {
                            "urn:cap:exec:read:gh"
                        },
                    ),
                ),
            );
        }
        space
    }

    #[derive(Default)]
    struct Log {
        asks: Mutex<Vec<(String, String, String)>>, // (prompt, system, max_tokens)
        /// The `as` each ask named (empty when it named none).
        faces: Mutex<Vec<String>>,
    }

    impl Log {
        fn count(&self) -> usize {
            self.asks.lock().unwrap().len()
        }
        fn last(&self) -> (String, String, String) {
            self.asks.lock().unwrap().last().unwrap().clone()
        }
    }

    /// The coder-tier fake (both the pr explain and the review pass default
    /// to `urn:llm:coder:ask`). A reply of `JSON:` + a body answers in
    /// ikigai-llm's envelope face; any other reply is plain text.
    fn fake_llm_space(log: &Arc<Log>, reply: &str) -> EndpointSpace {
        let log = Arc::clone(log);
        let reply = reply.to_string();
        EndpointSpace::new().bind(
            Exact::new("urn:llm:coder:ask"),
            FnEndpoint::new("fake-llm", move |inv: &Invocation<'_>| {
                log.asks.lock().unwrap().push((
                    inv.inline_str("prompt").unwrap_or("").to_string(),
                    inv.inline_str("system").unwrap_or("").to_string(),
                    inv.inline_str("max_tokens").unwrap_or("").to_string(),
                ));
                log.faces
                    .lock()
                    .unwrap()
                    .push(inv.inline_str("as").unwrap_or("").to_string());
                match reply.strip_prefix("JSON:") {
                    Some(body) => Ok(repr_utf8("application/json", body.to_string())),
                    None => Ok(repr_utf8("text/plain", reply.clone())),
                }
            })
            .with_description(
                Description::new("fake-llm")
                    .verb(Verb::Source)
                    .requires(CAP_NET),
            ),
        )
    }

    /// Pages only (no LLM): space_with_annotations over the shared store,
    /// composed with the fake facades.
    fn pages_kernel(root: &Path, store: &Arc<Store>, state: &Arc<FakeRepo>) -> Kernel {
        let browse = crate::space_with_annotations(
            vec![("demo".to_string(), root.to_path_buf())],
            Arc::clone(store),
        );
        Kernel::new(Arc::new(Fallback::new(vec![
            Arc::new(browse),
            Arc::new(fake_repo_space(state)),
        ])))
    }

    /// The full stack: space_with_explain + fake facades + fake coder LLM.
    fn explain_kernel(
        root: &Path,
        store: &Arc<Store>,
        state: &Arc<FakeRepo>,
        log: &Arc<Log>,
        reply: &str,
    ) -> Kernel {
        let cfg = ExplainConfig::new(Arc::clone(store))
            .pr_model_label("p1")
            .review_model_label("r1");
        let browse = crate::space_with_explain(vec![("demo".to_string(), root.to_path_buf())], cfg);
        Kernel::new(Arc::new(Fallback::new(vec![
            Arc::new(browse),
            Arc::new(fake_repo_space(state)),
            Arc::new(fake_llm_space(log, reply)),
        ])))
    }

    fn cap() -> Capability {
        Capability::scoped([
            "urn:cap:browse:read:demo",
            "urn:cap:exec:read:gh",
            "urn:cap:exec:read:git",
            "urn:cap:net:localhost",
            CAP_ANNOTATE,
        ])
    }

    fn issue(
        kernel: &Kernel,
        verb: Verb,
        iri: &str,
        args: &[(&str, &str)],
        cap: &Capability,
    ) -> Result<Representation> {
        let mut request = Request::new(verb, Iri::parse(iri).unwrap());
        for (k, v) in args {
            request = request.with_arg(*k, ArgRef::Inline(v.as_bytes().to_vec()));
        }
        block_on(kernel.issue(request, cap))
    }

    fn source(kernel: &Kernel, iri: &str, args: &[(&str, &str)]) -> Result<Representation> {
        issue(kernel, Verb::Source, iri, args, &cap())
    }

    fn body(repr: &Representation) -> String {
        String::from_utf8_lossy(&repr.bytes).into_owned()
    }

    fn json(kernel: &Kernel, iri: &str, extra: &[(&str, &str)]) -> serde_json::Value {
        let mut args = vec![("as", "application/json")];
        args.extend_from_slice(extra);
        serde_json::from_str(&body(&source(kernel, iri, &args).unwrap())).unwrap()
    }

    #[test]
    fn optional_arguments_on_pull_request_faces() {
        use crate::optional_arg_tests::check;
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let log = Arc::new(Log::default());
        let k = explain_kernel(&root, &store, &state, &log, TWO_FINDINGS);
        for (iri, name, valid, fixed) in [
            ("urn:repo:demo:prs", "as", "application/json", vec![]),
            ("urn:repo:demo:prs", "state", "open", vec![]),
            ("urn:repo:demo:prs", "limit", "2", vec![]),
            ("urn:repo:demo:prs", "chrome", "embed", vec![]),
            (
                "urn:repo:demo:prs",
                "chrome",
                "embed",
                vec![("as", "text/html")],
            ),
            ("urn:repo:demo:prs:src", "as", "application/json", vec![]),
            ("urn:repo:demo:prs:src", "state", "open", vec![]),
            ("urn:repo:demo:prs:src", "limit", "2", vec![]),
            ("urn:repo:demo:prs:src", "chrome", "embed", vec![]),
            (
                "urn:repo:demo:prs:src",
                "chrome",
                "embed",
                vec![("as", "text/html")],
            ),
            ("urn:repo:demo:pr:3", "as", "application/json", vec![]),
            ("urn:repo:demo:pr:3", "annotations", "false", vec![]),
            ("urn:repo:demo:pr:3", "focus", "abc", vec![]),
            (
                "urn:repo:demo:pr:3",
                "focus",
                "abc",
                vec![("as", "text/html")],
            ),
            (
                "urn:repo:demo:pr:3:explain",
                "as",
                "application/json",
                vec![],
            ),
            (
                "urn:repo:demo:pr:3:review",
                "as",
                "application/json",
                vec![],
            ),
            ("urn:repo:demo:pr:3:review", "debug", "raw", vec![]),
        ] {
            check(&k, &cap(), Verb::Source, iri, &fixed, name, valid);
        }
        let tag = json(&k, "urn:repo:demo:pr:3:explain", &[])["version_tag"]
            .as_str()
            .unwrap()
            .to_string();
        check(
            &k,
            &cap(),
            Verb::Source,
            "urn:repo:demo:pr:3:explain",
            &[],
            "version",
            &tag,
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_listing_serves_the_facade_faces_and_runs_in_the_roots_directory() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let k = pages_kernel(&root, &store, &state);

        // text/plain is the facade's text contract, untouched.
        let text = source(&k, "urn:repo:demo:prs", &[]).unwrap();
        assert_eq!(body(&text), LIST);
        // The facade ran in the CONFIGURED ROOT's directory — dir= was passed.
        let calls = state.calls_to(FACADE_LIST);
        assert_eq!(
            calls[0].get("dir"),
            Some(&root.to_string_lossy().into_owned())
        );

        // json passes the facade's structured export through.
        let rows = json(&k, "urn:repo:demo:prs", &[]);
        assert_eq!(rows[0]["number"], 3);

        // The html face links each PR's page; markup is escaped.
        let html = body(&source(&k, "urn:repo:demo:prs", &[("as", "text/html")]).unwrap());
        assert!(
            html.contains("hx-get=\"/k/source urn:repo:demo:pr:3 as=text/html\""),
            "{html}"
        );
        assert!(html.contains("#7 Fix &lt;gamma&gt;"), "{html}");
        assert!(html.contains("feature/beta"), "{html}");

        // The 0.1.4 facade args: the calls above named neither, so the facade
        // saw the DECLARED default for `state` (the kernel injects it since core
        // 0.1.105; it is the facade's own default too) and no `limit`, which
        // declares none. This one carries both — and the third (state) column,
        // discriminated by gh's uppercase keyword, renders as a badge.
        assert_eq!(
            calls[0].get("state"),
            Some(&"open".to_string()),
            "{:?}",
            calls[0]
        );
        assert!(!calls[0].contains_key("limit"), "{:?}", calls[0]);
        *state.list.lock().unwrap() =
            "3\tAdd beta\tMERGED\tfeature/beta\t2026-08-09T12:00:00Z\n".to_string();
        let html = body(
            &source(
                &k,
                "urn:repo:demo:prs",
                &[("as", "text/html"), ("state", "all"), ("limit", "10")],
            )
            .unwrap(),
        );
        assert!(
            html.contains("<span class=\"browse-pr-state\">MERGED</span>"),
            "{html}"
        );
        // The page says which states it shows, and offers each other state.
        assert!(
            html.contains(
                "<p class=\"browse-prs-scope\">all pull requests, most recently updated first \
                 &#183; <button class=\"browse-crumb\" \
                 hx-get=\"/k/source urn:repo:demo:prs state=open as=text/html\""
            ),
            "{html}"
        );
        assert!(!html.contains("\">all</button>"), "{html}");
        let forwarded = state.calls_to(FACADE_LIST).pop().unwrap();
        assert_eq!(forwarded.get("state"), Some(&"all".to_string()));
        // Full HTML probes one more than the visible limit.
        assert_eq!(forwarded.get("limit"), Some(&"11".to_string()));
        source(&k, "urn:repo:demo:prs", &[("limit", "10")]).unwrap();
        let forwarded = state.calls_to(FACADE_LIST).pop().unwrap();
        assert_eq!(forwarded.get("limit").map(String::as_str), Some("10"));

        // chrome=embed is the rows-only fragment — no crumbs, no wrapper.
        let embedded = body(
            &source(
                &k,
                "urn:repo:demo:prs",
                &[("as", "text/html"), ("chrome", "embed")],
            )
            .unwrap(),
        );
        assert!(
            embedded.starts_with("<ul class=\"browse-prs\">"),
            "{embedded}"
        );
        assert!(!embedded.contains("browse-crumbs"), "{embedded}");

        // No PRs: empty text passthrough, a friendly html empty state.
        state.list.lock().unwrap().clear();
        assert_eq!(body(&source(&k, "urn:repo:demo:prs", &[]).unwrap()), "");
        let html = body(&source(&k, "urn:repo:demo:prs", &[("as", "text/html")]).unwrap());
        assert!(html.contains("no pull requests"), "{html}");
        // The declared default is open, and the page says so: an open-only list of none is
        // not mistaken for a repository with no pull requests.
        assert!(
            html.contains("<p class=\"browse-prs-scope\">open pull requests &#183; "),
            "{html}"
        );
        assert!(
            html.contains("hx-get=\"/k/source urn:repo:demo:prs state=all as=text/html\""),
            "{html}"
        );

        // The root tree's html face links the listing AND lazy-loads the
        // recent-PRs block (hx-trigger=load, embed chrome, the 0.1.4 args) —
        // the tree itself renders without ever consulting the facades.
        let html = body(&source(&k, "urn:repo:demo:tree", &[("as", "text/html")]).unwrap());
        assert!(
            html.contains("hx-get=\"/k/source urn:repo:demo:prs state=all as=text/html\""),
            "{html}"
        );
        assert!(
            html.contains(
                "hx-get=\"/k/source urn:repo:demo:prs state=all limit=10 chrome=embed \
                 as=text/html\" hx-trigger=\"load\""
            ),
            "{html}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn repository_pr_listing_reaches_older_rows() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        *state.list.lock().unwrap() = (1..=61)
            .rev()
            .map(|n| format!("{n}\tPR {n}\tMERGED\tbranch\tdate\n"))
            .collect();
        let k = pages_kernel(&root, &store, &state);
        let iri = "urn:repo:demo:prs";
        let load = |limit: &str| {
            let mut args = vec![("as", "text/html"), ("state", "all")];
            if !limit.is_empty() {
                args.push(("limit", limit));
            }
            body(&source(&k, iri, &args).unwrap())
        };
        let mut html = load("");
        let rows = |html: &str| -> Vec<u64> {
            html.split("class=\"browse-pr\"")
                .skip(1)
                .map(|row| {
                    row.split_once(">#")
                        .unwrap()
                        .1
                        .split_once(' ')
                        .unwrap()
                        .0
                        .parse()
                        .unwrap()
                })
                .collect()
        };
        for (shown, next) in [(30, "60"), (60, "120")] {
            assert_eq!(rows(&html), (1..=61).rev().take(shown).collect::<Vec<_>>());
            assert!(html.contains(&format!(
                "Showing {shown} pull requests. More are available."
            )));
            let button = html
                .split_once("<button type=\"button\" id=\"browse-prs-more\"")
                .unwrap()
                .1;
            assert!(button.contains("aria-describedby=\"browse-prs-count\""));
            assert!(button.contains("hx-swap=\"innerHTML focus-scroll:true\""));
            assert!(button.contains(">Show more pull requests</button>"));
            let url = button
                .split_once("hx-get=\"")
                .unwrap()
                .1
                .split_once('"')
                .unwrap()
                .0;
            let limit = url
                .strip_prefix("/k/source urn:repo:demo:prs state=all limit=")
                .unwrap()
                .strip_suffix(" as=text/html")
                .unwrap();
            assert_eq!(limit, next);
            html = load(limit);
        }
        assert_eq!(rows(&html), (1..=61).rev().collect::<Vec<_>>());
        assert!(html.contains("id=\"browse-prs-more\" tabindex=\"-1\">Showing 61 pull requests."));
        assert!(!html.contains("Show more pull requests"));
        let calls = state.calls_to(FACADE_LIST);
        assert_eq!(
            calls
                .iter()
                .map(|args| args["limit"].as_str())
                .collect::<Vec<_>>(),
            ["31", "61", "121"]
        );
        assert!(calls.iter().all(|args| args["state"] == "all"));

        // Exactly the requested size is also terminal.
        let html = load("61");
        assert_eq!(rows(&html).len(), 61);
        assert!(!html.contains("Show more pull requests"));

        // At GitHub's search ceiling the facade cannot tell whether more exist.
        *state.list.lock().unwrap() = (1..=1001)
            .rev()
            .map(|n| format!("{n}\tPR {n}\tMERGED\tbranch\tdate\n"))
            .collect();
        let almost = load("960");
        assert!(almost.contains("state=all limit=1000 as=text/html"));
        let max = load("1000");
        assert_eq!(rows(&max).len(), 1000);
        assert!(max.contains("Showing 1000 pull requests."));
        assert!(max.contains("Older pull requests may exist."));
        assert!(!max.contains("Show more pull requests"));
        assert_eq!(state.calls_to(FACADE_LIST).last().unwrap()["limit"], "1000");
        std::fs::remove_dir_all(&root).ok();
    }

    /// The scoped fixture: PRs 3 (touches src/) and 7 (touches docs/) open,
    /// and a src-scoped log whose subjects carry the squash-merge convention
    /// — plus one commit without it and one duplicate `(#10)`.
    fn scoped_fixture(state: &Arc<FakeRepo>) {
        state.set_files(3, "src/lib.rs\nsrc/pr.rs\n");
        state.set_files(7, "docs/guide.md\n");
        state.set_log_json(
            r#"[
            {"hash":"a1","author":"Alice","date":"2026-08-07T10:00:00Z","subject":"Navigation UX + anchoring (#10)"},
            {"hash":"b2","author":"Alice","date":"2026-08-06T10:00:00Z","subject":"tidy comments without a pr"},
            {"hash":"c3","author":"Alice","date":"2026-08-05T10:00:00Z","subject":"Follow-up polish (#10)"},
            {"hash":"d4","author":"Alice","date":"2026-08-04T09:00:00Z","subject":"The PR family (#9)"}]"#,
        );
    }

    #[test]
    fn the_scoped_listing_filters_open_by_files_and_mines_merged_from_the_log() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        scoped_fixture(&state);
        let k = pages_kernel(&root, &store, &state);

        // Open rows first (list recency), then merged in log order; PR 7
        // (docs-only) is filtered out, the duplicate (#10) deduped, and the
        // convention-free commit contributes nothing.
        let text = body(&source(&k, "urn:repo:demo:prs:src", &[]).unwrap());
        assert_eq!(
            text,
            "3\tAdd beta\tOPEN\tfeature/beta\t2026-08-09T12:00:00Z\n\
             10\tNavigation UX + anchoring\tMERGED\t\t2026-08-07T10:00:00Z\n\
             9\tThe PR family\tMERGED\t\t2026-08-04T09:00:00Z\n"
        );

        // The fan-out bounds and the facade args: one bounded open list, one
        // files probe per open PR, one path-scoped log window.
        let list_call = state.calls_to(FACADE_LIST).pop().unwrap();
        assert_eq!(list_call.get("state"), Some(&"open".to_string()));
        assert_eq!(list_call.get("limit"), Some(&OPEN_PROBE.to_string()));
        assert_eq!(
            list_call.get("dir"),
            Some(&root.to_string_lossy().into_owned())
        );
        let file_probes: Vec<String> = state
            .calls_to(FACADE_FILES)
            .iter()
            .filter_map(|args| args.get("pr").cloned())
            .collect();
        assert_eq!(file_probes, ["3", "7"]);
        let log_call = state.calls_to(FACADE_LOG).pop().unwrap();
        assert_eq!(log_call.get("path"), Some(&"src".to_string()));
        assert_eq!(log_call.get("limit"), Some(&LOG_WINDOW.to_string()));

        // A trailing slash scopes identically (the scope is normalized).
        let slashed = body(&source(&k, "urn:repo:demo:prs:src/", &[]).unwrap());
        assert_eq!(slashed, text);

        // The json face is the synthesized rows.
        let rows = json(&k, "urn:repo:demo:prs:src", &[]);
        assert_eq!(rows.as_array().unwrap().len(), 3);
        assert_eq!(rows[0]["number"], 3);
        assert_eq!(rows[0]["branch"], "feature/beta");
        assert_eq!(rows[1]["number"], 10);
        assert_eq!(rows[1]["state"], "MERGED");
        assert_eq!(rows[1]["branch"], "");
        assert_eq!(rows[1]["updated"], "2026-08-07T10:00:00Z");

        // state= narrows to one source; limit= caps the combined listing.
        let open = body(&source(&k, "urn:repo:demo:prs:src", &[("state", "open")]).unwrap());
        assert_eq!(open.lines().count(), 1, "{open}");
        assert!(open.starts_with("3\t"), "{open}");
        let logs_before = state.calls_to(FACADE_LOG).len();
        let lists_before = state.calls_to(FACADE_LIST).len();
        let merged = body(&source(&k, "urn:repo:demo:prs:src", &[("state", "merged")]).unwrap());
        assert_eq!(merged.lines().count(), 2, "{merged}");
        assert!(merged.starts_with("10\t"), "{merged}");
        // state=open never called the log; state=merged never probed a PR.
        assert_eq!(state.calls_to(FACADE_LOG).len(), logs_before + 1);
        assert_eq!(state.calls_to(FACADE_LIST).len(), lists_before);
        let capped = body(&source(&k, "urn:repo:demo:prs:src", &[("limit", "2")]).unwrap());
        assert_eq!(capped.lines().count(), 2, "{capped}");

        // An open PR whose number ALSO appears in a log subject (a
        // hand-written reference) stays one row — the open one.
        state.set_log_json(
            r#"[{"hash":"e5","author":"A","date":"2026-08-03T00:00:00Z","subject":"Add beta (#3)"}]"#,
        );
        let text = body(&source(&k, "urn:repo:demo:prs:src", &[]).unwrap());
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.contains("OPEN"), "{text}");

        // A scope with no PR history is an EMPTY listing, not an error — and
        // the path is never resolved against the filesystem (nothing named
        // `ghost` exists under the root; a deleted directory's history would
        // list the same way).
        state.set_log_json("[]");
        assert_eq!(
            body(&source(&k, "urn:repo:demo:prs:ghost", &[]).unwrap()),
            ""
        );

        // Typed argument errors: an escape attempt, a bad state, a bad limit.
        let err = source(&k, "urn:repo:demo:prs:../etc", &[]).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
        let err = source(&k, "urn:repo:demo:prs:src", &[("state", "closed")]).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
        let err = source(&k, "urn:repo:demo:prs:src", &[("limit", "many")]).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn scoped_prs_preserve_whitespace_in_changed_paths() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let k = pages_kernel(&root, &store, &state);

        for path in [" leading/file.rs", "trailing.rs ", "sp ace/naïve.rs"] {
            state.set_files(3, &format!("{path}\n"));
            let iri = prs_scoped_iri("demo", path);
            let rows = json(&k, &iri, &[("state", "open")]);
            assert_eq!(
                rows.as_array().unwrap().len(),
                1,
                "missing {path:?}: {rows}"
            );
            assert_eq!(rows[0]["number"], 3);
        }

        // A whitespace-bearing path must not be attributed to its trimmed neighbor.
        state.set_files(3, " leading/file.rs\ntrailing.rs \n");
        for scope in ["leading", "trailing.rs"] {
            let rows = json(&k, &prs_scoped_iri("demo", scope), &[("state", "open")]);
            assert!(
                rows.as_array().unwrap().is_empty(),
                "false match for {scope:?}: {rows}"
            );
        }
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_scoped_html_labels_its_scope_and_embed_stays_rows_only() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        scoped_fixture(&state);
        let k = pages_kernel(&root, &store, &state);

        let html = body(&source(&k, "urn:repo:demo:prs:src", &[("as", "text/html")]).unwrap());
        assert!(
            html.contains("pull requests touching src/&#8230;"),
            "{html}"
        );
        assert!(html.contains("last 100 commits touching this path for squash merges"));
        assert!(html.contains("20 most recently updated open pull requests"));
        let open = body(
            &source(
                &k,
                "urn:repo:demo:prs:src",
                &[("as", "text/html"), ("state", "open")],
            )
            .unwrap(),
        );
        assert!(open.contains("20 most recently updated open pull requests"));
        assert!(!open.contains("last 100 commits"));
        let merged = body(
            &source(
                &k,
                "urn:repo:demo:prs:src",
                &[("as", "text/html"), ("state", "merged"), ("limit", "1")],
            )
            .unwrap(),
        );
        assert!(merged.contains("last 100 commits touching this path for squash merges"));
        assert!(!merged.contains("20 most recently updated open pull requests"));
        assert!(merged.contains("Showing 1 of the pull requests found within this window."));

        // Crumbs: repo and prs live, the scope inert; rows link the pages.
        assert!(
            html.contains("<span class=\"browse-here\">src</span>"),
            "{html}"
        );
        assert!(
            html.contains("hx-get=\"/k/source urn:repo:demo:pr:10 as=text/html\""),
            "{html}"
        );
        assert!(
            html.contains("<span class=\"browse-pr-state\">MERGED</span>"),
            "{html}"
        );

        // chrome=embed: rows only — no crumbs, no scope label (the embedding
        // tree page carries both).
        let embedded = body(
            &source(
                &k,
                "urn:repo:demo:prs:src",
                &[("as", "text/html"), ("chrome", "embed")],
            )
            .unwrap(),
        );
        assert!(
            embedded.starts_with("<ul class=\"browse-prs\">"),
            "{embedded}"
        );
        assert!(!embedded.contains("browse-crumbs"), "{embedded}");
        assert!(!embedded.contains("browse-prs-scope"), "{embedded}");

        // Empty scope, html face: the friendly empty state.
        state.set_log_json("[]");
        let html = body(&source(&k, "urn:repo:demo:prs:ghost", &[("as", "text/html")]).unwrap());
        assert!(html.contains("no pull requests"), "{html}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn subdirectory_trees_lazy_load_their_own_scoped_listing() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let k = pages_kernel(&root, &store, &state);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn a() {}\n").unwrap();

        // A subdirectory page's lazy block loads ITS path-scoped listing
        // (default state=all — the scoped row's own default).
        let html = body(&source(&k, "urn:repo:demo:tree:src", &[("as", "text/html")]).unwrap());
        assert!(
            html.contains(
                "hx-get=\"/k/source urn:repo:demo:prs:src limit=10 chrome=embed \
                 as=text/html\" hx-trigger=\"load\""
            ),
            "{html}"
        );
        assert!(
            html.contains("pull requests touching this directory"),
            "{html}"
        );
        // The root keeps the repo-wide block (asserted fully in the listing
        // test) — no scoped IRI there.
        let html = body(&source(&k, "urn:repo:demo:tree", &[("as", "text/html")]).unwrap());
        assert!(!html.contains("urn:repo:demo:prs:"), "{html}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn merged_pr_subjects_follow_the_squash_convention() {
        // The convention: a TRAILING `(#N)`. Anything else is not a PR row.
        assert_eq!(
            merged_pr_subject("Navigation UX (#10)"),
            Some((10, "Navigation UX".to_string()))
        );
        assert_eq!(
            merged_pr_subject("Revert \"Add beta (#3)\" (#12)"),
            Some((12, "Revert \"Add beta (#3)\"".to_string()))
        );
        assert_eq!(merged_pr_subject("(#7)"), Some((7, String::new())));
        for subject in [
            "no convention here",
            "mid (#4) sentence",
            "empty parens (#)",
            "not digits (#x1)",
            "unterminated (#5",
            "",
        ] {
            assert_eq!(merged_pr_subject(subject), None, "{subject}");
        }
    }

    #[test]
    fn absent_facades_are_a_typed_not_found_naming_the_gap() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        // No fake facade space in the composition at all.
        let k = Kernel::new(Arc::new(crate::space_with_annotations(
            vec![("demo".to_string(), root.to_path_buf())],
            Arc::clone(&store),
        )));
        for iri in [
            "urn:repo:demo:prs",
            "urn:repo:demo:pr:3",
            "urn:repo:demo:prs:src",
        ] {
            let err = source(&k, iri, &[]).unwrap_err();
            assert!(matches!(err, Error::NotFound(_)), "{iri}: {err:?}");
            assert!(format!("{err:?}").contains("ikigai-repo"), "{err:?}");
        }
        // An unconfigured repo stays a clean resolution MISS, as everywhere.
        let err = source(&k, "urn:repo:nope:prs", &[]).unwrap_err();
        assert!(matches!(err, Error::Unresolved(_)), "{err:?}");
        // A non-numeric PR segment is a typed argument error, not a panic.
        let err = source(&k, "urn:repo:demo:pr:abc", &[]).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_pr_page_renders_metadata_and_diff_across_faces() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let k = pages_kernel(&root, &store, &state);

        // Plain: the metadata header, then the diff verbatim.
        let text = body(&source(&k, "urn:repo:demo:pr:3", &[]).unwrap());
        assert!(text.starts_with("#3 Add beta\n"), "{text}");
        assert!(
            text.contains("open · alice · feature/beta → main · updated 2026-08-09T12:00:00Z"),
            "{text}"
        );
        assert!(text.contains(&format!("head {OID}")), "{text}");
        assert!(text.ends_with(DIFF), "{text}");

        // json: the structured record — author is an OBJECT, the head oid is
        // the archive key downstream layers use.
        let record = json(&k, "urn:repo:demo:pr:3", &[]);
        assert_eq!(record["number"], 3);
        assert_eq!(record["head_ref_oid"], OID);
        assert_eq!(record["author"]["login"], "alice");
        assert_eq!(record["author"]["is_bot"], false);
        assert_eq!(record["diff"], DIFF);

        // html: highlighted, line-anchored diff + the annotate form targeting
        // THIS PR + the way back to the listing.
        let html = body(&source(&k, "urn:repo:demo:pr:3", &[("as", "text/html")]).unwrap());
        assert!(html.contains("#3 Add beta"), "{html}");
        assert!(html.contains("browse-code"), "{html}");
        // The diff highlights via classes too (the urn:repo:style contract) —
        // no inline styles anywhere in the face.
        assert!(html.contains("class=\"hl-"), "{html}");
        assert!(!html.contains("style=\""), "{html}");
        // The crumb trail: home affordance, repo and prs as live crumbs,
        // the PR number inert.
        assert!(
            html.contains("<a class=\"browse-home-link\" href=\"/\""),
            "{html}"
        );
        assert!(
            html.contains("<span class=\"browse-here\">#3</span>"),
            "{html}"
        );
        assert!(html.contains("id=\"L6\""), "{html}");
        assert!(
            html.contains("name=\"target\" value=\"urn:repo:demo:pr:3\""),
            "{html}"
        );
        assert!(
            html.contains("hx-get=\"/k/source urn:repo:demo:prs state=all as=text/html\""),
            "{html}"
        );
        // ONE way back to the listing, the `prs` crumb, and it asks for every state (ledger
        // #2188). The bare IRI is the open-only default, which on a repository with no open PRs
        // reads as a list that lost all its rows; and a second link to the same place beside the
        // crumb read as two different places.
        assert!(
            !html.contains("hx-get=\"/k/source urn:repo:demo:prs as=text/html\""),
            "a link to the open-only listing: {html}"
        );
        assert_eq!(
            html.matches("urn:repo:demo:prs state=all as=text/html")
                .count(),
            1,
            "one link back to the listing: {html}"
        );
        assert!(!html.contains(">pull requests</button>"), "{html}");
        // View passed pr= and dir=; both facades were asked.
        assert_eq!(
            state.calls_to(FACADE_VIEW)[0].get("pr"),
            Some(&"3".to_string())
        );
        assert_eq!(
            state.calls_to(FACADE_DIFF)[0].get("dir"),
            Some(&root.to_string_lossy().into_owned())
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// The file `ikigai-bayes` PR 21 added: a text-looking name holding
    /// encrypted bytes, which are not UTF-8 and carry ESC and NUL-free noise.
    const BINARY_SECTION: &[u8] = b"diff --git a/fixtures/secret.json b/fixtures/secret.json\n\
          new file mode 100644\n\
          index 0000000..1111111\n\
          --- /dev/null\n\
          +++ b/fixtures/secret.json\n\
          @@ -0,0 +1,2 @@\n\
          +\xff\xfe\x1b[31m\x9c\xc3(\x80\x81\x1bZ\xf0\x28\x8c\xbc\n\
          +\x8f\xa0\x1b\x07\xfe\xff\n";

    /// One ordinary file and one binary one, as gh's diff hands them over.
    fn mixed_diff() -> Vec<u8> {
        let mut diff = DIFF.as_bytes().to_vec();
        diff.extend_from_slice(BINARY_SECTION);
        diff
    }

    /// Ledger #5208: one file of binary bytes must not refuse the whole pull
    /// request. Every face renders; the ordinary file's diff is unchanged; the
    /// binary file is named with a sentence and none of its bytes.
    #[test]
    fn a_pr_whose_diff_holds_binary_bytes_still_renders() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        state.set_diff_bytes(&mixed_diff());
        let k = pages_kernel(&root, &store, &state);

        let html = body(&source(&k, "urn:repo:demo:pr:3", &[("as", "text/html")]).unwrap());
        let text = body(&source(&k, "urn:repo:demo:pr:3", &[]).unwrap());
        let record = json(&k, "urn:repo:demo:pr:3", &[]);
        let diff = record["diff"].as_str().unwrap();

        // The ordinary file's diff, byte for byte, at the head of the diff.
        assert!(diff.starts_with(DIFF), "{diff}");
        assert!(text.contains(DIFF), "{text}");
        // The binary file, by its path and a sentence, its bytes left out.
        assert!(
            diff.ends_with(
                "+++ b/fixtures/secret.json\nBinary content, not shown: fixtures/secret.json\n"
            ),
            "{diff}"
        );
        assert!(
            text.contains("Binary content, not shown: fixtures/secret.json"),
            "{text}"
        );
        assert!(
            html.contains("Binary content, not shown: fixtures/secret.json"),
            "{html}"
        );
        assert!(html.contains("fn beta"), "{html}");
        for face in [&html, &text, &diff.to_string()] {
            assert!(
                !face.contains('\u{fffd}'),
                "a replacement character: {face}"
            );
            assert!(!face.contains("@@ -0,0 +1,2 @@"), "the binary hunk: {face}");
            assert_no_raw_controls(face);
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// Point 3 of ledger #5208: a TEXT file holding ESC still shows its diff
    /// on every face, the byte made visible, never raw.
    #[test]
    fn an_esc_byte_in_a_text_file_is_shown_escaped_on_every_face() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        state.set_diff(&format!(
            "{DIFF}diff --git a/log.txt b/log.txt\n--- a/log.txt\n+++ b/log.txt\n\
             @@ -1 +1 @@\n-plain\n+\x1b[31mred\r\x1b[0m\r\n"
        ));
        let k = pages_kernel(&root, &store, &state);
        let html = body(&source(&k, "urn:repo:demo:pr:3", &[("as", "text/html")]).unwrap());
        let text = body(&source(&k, "urn:repo:demo:pr:3", &[]).unwrap());
        let diff = json(&k, "urn:repo:demo:pr:3", &[])["diff"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(text.contains(DIFF), "{text}");
        for face in [&html, &text, &diff] {
            // ESC and the CR inside the line are made visible.
            assert!(face.contains("\\x1b[31mred\\r\\x1b[0m"), "{face}");
            assert!(!face.contains("Binary content"), "{face}");
            assert_no_raw_controls(face);
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// Point 4 of ledger #5208: neither the explanation nor the review sends
    /// binary content to a model; the prompt names the file and says its
    /// content was left out, and the ordinary file's diff still goes.
    #[test]
    fn the_explanation_and_review_never_send_binary_content() {
        for (iri, reply) in [
            ("urn:repo:demo:pr:3:explain", "This PR adds beta."),
            ("urn:repo:demo:pr:3:review", TWO_FINDINGS),
        ] {
            let root = temp_dir();
            let store = Arc::new(Store::new().unwrap());
            let state = FakeRepo::new();
            state.set_diff_bytes(&mixed_diff());
            let log = Arc::new(Log::default());
            let k = explain_kernel(&root, &store, &state, &log, reply);
            json(&k, iri, &[]);
            assert_eq!(log.count(), 1, "{iri}");
            let (prompt, _, _) = log.last();
            assert!(prompt.contains("+fn beta() {}"), "{iri}: {prompt}");
            assert!(
                prompt.contains(
                    "Left out: these files hold binary content, which was not sent; only \
                     their names are in the diff: fixtures/secret.json."
                ),
                "{iri}: {prompt}"
            );
            assert!(
                prompt.contains("Binary content, not shown: fixtures/secret.json"),
                "{iri}: {prompt}"
            );
            assert!(!prompt.contains("@@ -0,0 +1,2 @@"), "{iri}: {prompt}");
            assert!(!prompt.contains('\u{fffd}'), "{iri}: {prompt}");
            assert!(!prompt.contains("\\xff"), "{iri}: {prompt}");
            assert_no_raw_controls(&prompt);
            std::fs::remove_dir_all(&root).ok();
        }
        // A diff with no binary file: the prompt says nothing about leaving out.
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let log = Arc::new(Log::default());
        let k = explain_kernel(&root, &store, &state, &log, "This PR adds beta.");
        json(&k, "urn:repo:demo:pr:3:explain", &[]);
        assert!(!log.last().0.contains("Left out"), "{}", log.last().0);
        std::fs::remove_dir_all(&root).ok();
    }

    /// A new binary file whose path git C-quoted (`café.json`, with a quoted
    /// `"` and `\n` beside it), as gh's diff hands it over.
    const QUOTED_BINARY_SECTION: &[u8] =
        b"diff --git \"a/caf\\303\\251.json\" \"b/caf\\303\\251.json\"\n\
          new file mode 100644\n\
          --- /dev/null\n\
          +++ \"b/caf\\303\\251.json\"\n\
          @@ -0,0 +1 @@\n\
          +\xff\xfe\x1b[31m\x9c\n\
          diff --git \"a/say \\\"hi\\\"\\nnow.bin\" \"b/say \\\"hi\\\"\\nnow.bin\"\n\
          new file mode 100644\n\
          --- /dev/null\n\
          +++ \"b/say \\\"hi\\\"\\nnow.bin\"\n\
          @@ -0,0 +1 @@\n\
          +\x00\x01\xff\n";

    /// Rework of ledger #5208, points 1 and 4: the PR page names a binary
    /// file with a quoted path by its decoded name, on one line, and leaves
    /// the header lines as git wrote them.
    #[test]
    fn a_binary_file_with_a_quoted_path_is_named_decoded_on_the_page() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let mut diff = DIFF.as_bytes().to_vec();
        diff.extend_from_slice(QUOTED_BINARY_SECTION);
        state.set_diff_bytes(&diff);
        let k = pages_kernel(&root, &store, &state);
        let html = body(&source(&k, "urn:repo:demo:pr:3", &[("as", "text/html")]).unwrap());
        let text = body(&source(&k, "urn:repo:demo:pr:3", &[]).unwrap());
        let record = json(&k, "urn:repo:demo:pr:3", &[]);
        let diff = record["diff"].as_str().unwrap();
        assert!(diff.starts_with(DIFF), "{diff}");
        assert!(
            diff.contains("+++ \"b/caf\\303\\251.json\"\nBinary content, not shown: café.json\n"),
            "{diff}"
        );
        assert!(
            diff.contains("Binary content, not shown: say \"hi\"\\nnow.bin\n"),
            "{diff}"
        );
        assert!(
            text.contains("Binary content, not shown: café.json\n"),
            "{text}"
        );
        assert!(
            text.contains("Binary content, not shown: say \"hi\"\\nnow.bin\n"),
            "{text}"
        );
        assert!(
            html.contains("Binary content, not shown: café.json"),
            "{html}"
        );
        assert!(
            html.contains("Binary content, not shown: say &quot;hi&quot;\\nnow.bin\n"),
            "{html}"
        );
        assert!(!html.contains("Binary content, not shown: <"), "{html}");
        for face in [&html, &text, &diff.to_string()] {
            assert!(!face.contains("not shown: \n"), "an empty name: {face}");
            assert_no_raw_controls(face);
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// Rework of ledger #5208, point 4: the explanation and review prompts
    /// name a binary file with a quoted path by its decoded name.
    #[test]
    fn the_prompts_name_a_quoted_binary_path_decoded() {
        for (iri, reply) in [
            ("urn:repo:demo:pr:3:explain", "This PR adds beta."),
            ("urn:repo:demo:pr:3:review", TWO_FINDINGS),
        ] {
            let root = temp_dir();
            let store = Arc::new(Store::new().unwrap());
            let state = FakeRepo::new();
            let mut diff = DIFF.as_bytes().to_vec();
            diff.extend_from_slice(QUOTED_BINARY_SECTION);
            state.set_diff_bytes(&diff);
            let log = Arc::new(Log::default());
            let k = explain_kernel(&root, &store, &state, &log, reply);
            json(&k, iri, &[]);
            let (prompt, _, _) = log.last();
            assert!(
                prompt.contains(
                    "Left out: these files hold binary content, which was not sent; only \
                     their names are in the diff: café.json, say \"hi\"\\nnow.bin."
                ),
                "{iri}: {prompt}"
            );
            assert!(!prompt.contains("\\xff"), "{iri}: {prompt}");
            assert_no_raw_controls(&prompt);
            std::fs::remove_dir_all(&root).ok();
        }
    }

    /// Point 5 of ledger #5208: an annotation made on a plain diff keeps its
    /// content hash (the diff's text is unchanged, so nothing drifts), and an
    /// annotation on an ordinary file in a mixed diff anchors.
    #[test]
    fn pr_annotations_keep_their_hash_and_anchor_beside_a_binary_file() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let k = pages_kernel(&root, &store, &state);
        let annotate = |id: &str| -> serde_json::Value {
            let ack = issue(
                &k,
                Verb::Sink,
                &format!("urn:iki:annotation:{id}"),
                &[
                    ("target", "urn:repo:demo:pr:3"),
                    ("exact", "+fn beta() {}"),
                    ("body", "the new entry point"),
                    ("as", "application/json"),
                ],
                &cap(),
            )
            .unwrap();
            serde_json::from_str(&body(&ack)).unwrap()
        };

        // The plain diff: the hash is the facade bytes' own, as before the fix.
        let plain = annotate("plain-note");
        assert_eq!(
            plain["content_hash"],
            annotate::content_hash(DIFF.as_bytes())
        );
        let rows = json(&k, "urn:repo:demo:annotations", &[]);
        assert_eq!(rows[0]["reanchored"], false, "{rows}");
        assert_eq!(rows[0]["orphaned"], false, "{rows}");

        // A mixed diff: a new note on the ordinary file anchors on its line,
        // and the page marks it.
        state.set_diff_bytes(&mixed_diff());
        let mixed = annotate("mixed-note");
        assert_eq!(mixed["line"], 6, "{mixed}");
        let rows = json(&k, "urn:repo:demo:annotations", &[]);
        for row in rows.as_array().unwrap() {
            assert_eq!(row["orphaned"], false, "{rows}");
            assert_eq!(row["line"], 6, "{rows}");
        }
        let html = body(&source(&k, "urn:repo:demo:pr:3", &[("as", "text/html")]).unwrap());
        assert!(html.contains("browse-line-annotated"), "{html}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// No face carries a raw control character but tab, newline and a
    /// carriage return directly before a newline (a CRLF line ending).
    fn assert_no_raw_controls(face: &str) {
        let chars: Vec<char> = face.chars().collect();
        let bad: Vec<char> = chars
            .iter()
            .enumerate()
            .filter(|(i, c)| {
                c.is_control()
                    && **c != '\t'
                    && **c != '\n'
                    && !(**c == '\r' && chars.get(i + 1) == Some(&'\n'))
            })
            .map(|(_, c)| *c)
            .collect();
        assert!(bad.is_empty(), "raw control characters {bad:?} in: {face}");
    }

    #[test]
    fn pr_pages_refresh_closed_and_merged_states_and_keep_repository_links() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let k = pages_kernel(&root, &store, &state);
        for status in ["OPEN", "CLOSED", "MERGED"] {
            state.view.lock().unwrap()["state"] = serde_json::json!(status);
            let row = json(&k, "urn:repo:demo:pr:3", &[]);
            assert_eq!(row["state"], status);
            assert_eq!(row["number"], 3);
            assert_eq!(row["url"], "https://github.com/demo/demo/pull/3");
            let html = body(&source(&k, "urn:repo:demo:pr:3", &[("as", "text/html")]).unwrap());
            assert!(
                html.contains(&format!("{} · alice", status.to_lowercase())),
                "{html}"
            );
            let plain = body(&source(&k, "urn:repo:demo:pr:3", &[]).unwrap());
            assert!(
                plain.contains("https://github.com/demo/demo/pull/3\n"),
                "{plain}"
            );
            assert!(html.contains("urn:repo:demo:prs state=all"), "{html}");
            assert_eq!(
                state.calls_to(FACADE_VIEW).last().unwrap().get("dir"),
                Some(&root.to_string_lossy().into_owned())
            );
            assert_eq!(
                state.calls_to(FACADE_VIEW).last().unwrap().get("pr"),
                Some(&"3".to_string())
            );
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn pr_annotations_anchor_in_the_diff_and_drift_with_it() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let k = pages_kernel(&root, &store, &state);

        // A human note on the added line, targeting the PR IRI itself.
        let ack = issue(
            &k,
            Verb::Sink,
            "urn:iki:annotation:pr-note",
            &[
                ("target", "urn:repo:demo:pr:3"),
                ("exact", "+fn beta() {}"),
                ("body", "the new entry point"),
                ("as", "application/json"),
            ],
            &cap(),
        )
        .unwrap();
        let created: serde_json::Value = serde_json::from_str(&body(&ack)).unwrap();
        assert_eq!(created["annotates"], "urn:repo:demo:pr:3");
        assert_eq!(created["pr"], 3);
        assert_eq!(created["path"], "");
        assert_eq!(created["line"], 6, "the diff line the quote sits on");

        // The page html marks the annotated diff line and renders the card.
        let html = body(&source(&k, "urn:repo:demo:pr:3", &[("as", "text/html")]).unwrap());
        assert!(html.contains("browse-line-annotated"), "{html}");
        assert!(html.contains("the new entry point"), "{html}");

        // annotations=include folds the margin into the plain and json faces.
        let text = body(&source(&k, "urn:repo:demo:pr:3", &[("annotations", "include")]).unwrap());
        assert!(text.contains("--- annotations (1) ---"), "{text}");
        assert!(
            text.contains("\"+fn beta() {}\" -- the new entry point"),
            "{text}"
        );
        let record = json(&k, "urn:repo:demo:pr:3", &[("annotations", "include")]);
        assert_eq!(record["annotations"][0]["exact"], "+fn beta() {}");

        // The repo-wide listing carries it; a path-scoped listing of a file
        // does not (a PR annotation lives under no path).
        let all = json(&k, "urn:repo:demo:annotations", &[]);
        assert_eq!(all.as_array().unwrap().len(), 1);
        assert_eq!(all[0]["pr"], 3);
        std::fs::write(root.join("a.rs"), "fn a() {}\n").unwrap();
        let scoped = json(&k, "urn:repo:demo:annotations:a.rs", &[]);
        assert_eq!(scoped.as_array().unwrap().len(), 0);

        // The diff drifts (a line lands above): the annotation re-anchors.
        let drifted = format!("--- preamble line\n{DIFF}");
        state.set_diff(&drifted);
        let rows = json(&k, "urn:repo:demo:annotations", &[]);
        assert_eq!(rows[0]["reanchored"], true);
        assert_eq!(rows[0]["line"], 7);

        // A later head flips the line's marker (the addition settles into
        // context): the marker-stripped retry follows it, and the stored
        // exact becomes the NEW original diff line — drift stays honest.
        state.set_diff(&DIFF.replace("+fn beta() {}", " fn beta() {}"));
        let rows = json(&k, "urn:repo:demo:annotations", &[]);
        assert_eq!(rows[0]["exact"], " fn beta() {}");
        assert_eq!(rows[0]["reanchored"], true);
        assert_eq!(rows[0]["orphaned"], false);

        // The quote vanishes entirely: orphaned, never dropped.
        state.set_diff("diff --git a/x b/x\n+++ b/x\n+nothing left\n");
        let rows = json(&k, "urn:repo:demo:annotations", &[]);
        assert_eq!(rows[0]["orphaned"], true);

        // Facades gone (a composition without ikigai-repo): the annotation
        // still serves, AS RECORDED — "could not look" must not re-flag.
        let bare = Kernel::new(Arc::new(crate::space_with_annotations(
            vec![("demo".to_string(), root.to_path_buf())],
            Arc::clone(&store),
        )));
        let row: serde_json::Value = serde_json::from_str(&body(
            &issue(
                &bare,
                Verb::Source,
                "urn:iki:annotation:pr-note",
                &[("as", "application/json")],
                &cap(),
            )
            .unwrap(),
        ))
        .unwrap();
        assert_eq!(row["body"], "the new entry point");
        assert_eq!(row["orphaned"], true, "the recorded flag, untouched");
        assert_eq!(row["line"], serde_json::Value::Null);
        std::fs::remove_dir_all(&root).ok();
    }

    /// Ledger #658 on a pull request: the html acknowledgement sends the reader
    /// back to the PR page, which `focus=` marks and focuses the new card on.
    #[test]
    fn annotating_a_pr_returns_to_the_pr_page_with_the_new_card_focused() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let k = pages_kernel(&root, &store, &state);
        let ack = body(
            &issue(
                &k,
                Verb::Sink,
                "urn:iki:annotation:pr-note",
                &[
                    ("target", "urn:repo:demo:pr:3"),
                    ("exact", "+fn beta() {}"),
                    ("body", "the new entry point"),
                    ("as", "text/html"),
                ],
                &cap(),
            )
            .unwrap(),
        );
        assert!(
            ack.contains(
                "hx-get=\"/k/source urn:repo:demo:pr:3 as=text/html focus=pr-note\" \
                 hx-trigger=\"load\""
            ),
            "{ack}"
        );
        assert!(ack.contains("back to the pull request"), "{ack}");
        let page = body(
            &source(
                &k,
                "urn:repo:demo:pr:3",
                &[("as", "text/html"), ("focus", "pr-note")],
            )
            .unwrap(),
        );
        assert!(
            page.contains(
                "browse-annotation-new\" id=\"annotation-pr-note\" tabindex=\"-1\" autofocus>"
            ),
            "{page}"
        );
        // `focus` is declared where it is honored, so a host that refuses an
        // undeclared argument (gonk's `/k/` adapter does) lets it through.
        for iri in ["urn:repo:demo:pr:3", "urn:repo:demo:file:a.rs"] {
            let description = k
                .describe(&Iri::parse(iri.to_string()).unwrap())
                .expect("bound");
            let source = description
                .action_specs()
                .into_iter()
                .find(|spec| spec.verb == Verb::Source)
                .unwrap();
            assert!(
                source.inputs.iter().any(|input| input.name == "focus"),
                "{iri} must declare focus"
            );
        }
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_pr_explanation_archives_on_the_head_commit() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let log = Arc::new(Log::default());
        let k = explain_kernel(&root, &store, &state, &log, "This PR adds beta.");

        let first = json(&k, "urn:repo:demo:pr:3:explain", &[]);
        assert_eq!(first["text"], "This PR adds beta.");
        assert_eq!(first["derived"], true);
        assert_eq!(first["version_tag"], "pr-v1@p1");
        assert_eq!(first["content_hash"], OID, "keyed on the head commit");
        assert_eq!(first["about"], "urn:repo:demo:pr:3");
        assert_eq!(first["prompt_kind"], "pr");
        assert_eq!(log.count(), 1);

        // The prompt is review-shaped and carries the diff and the metadata.
        let (prompt, system, max_tokens) = log.last();
        assert!(
            prompt.contains("what would a careful reviewer look at"),
            "{prompt}"
        );
        assert!(prompt.contains("+fn beta() {}"), "{prompt}");
        assert!(prompt.contains("Pull request: #3 Add beta"), "{prompt}");
        assert!(system.contains("explanation layer"), "{system}");
        assert_eq!(max_tokens, "600");

        // Same head: an archive hit, no new ask.
        let hit = json(&k, "urn:repo:demo:pr:3:explain", &[]);
        assert_eq!(hit["derived"], false);
        assert_eq!(log.count(), 1, "the hit must not re-derive");

        // A new commit re-keys: fresh derivation.
        state.set_oid("fedcba9876543210fedcba9876543210fedcba98");
        state.set_diff(&format!("{DIFF}+fn delta() {{}}\n"));
        let fresh = json(&k, "urn:repo:demo:pr:3:explain", &[]);
        assert_eq!(fresh["derived"], true);
        assert_eq!(log.count(), 2);

        // An unknown version tag is a typed miss.
        let err = source(&k, "urn:repo:demo:pr:3:explain", &[("version", "pr-v9@x")]).unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{err:?}");

        // The turtle face is the archive entry's graph.
        let ttl =
            body(&source(&k, "urn:repo:demo:pr:3:explain", &[("as", "text/turtle")]).unwrap());
        assert!(ttl.contains("a ik:Explanation"), "{ttl}");
        assert!(ttl.contains("ik:about <urn:repo:demo:pr:3>"), "{ttl}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// ★ A PR explanation the output budget cut is NOT archived as complete (ledger #1055):
    /// it is refused, nothing is stored, and the key stays re-derivable. The evidence is
    /// `Answer::ending`, the review passes' (ledger #818, #1052); with nothing to say why the
    /// answer stopped, the punctuation heuristic stands in. Each row: the reply, the budget,
    /// and whether the explanation is archived.
    #[test]
    fn a_pr_explanation_cut_at_the_budget_is_not_archived() {
        const CUT: &str = "This PR adds beta, a function that nothing calls yet, and the";
        const ENDED: &str = "This PR adds beta, a function that nothing calls yet.";
        let envelope = |text: &str, reason: serde_json::Value, usage: serde_json::Value| {
            format!(
                "JSON:{}",
                serde_json::json!({"text": text, "finish_reason": reason, "usage": usage})
            )
        };
        let null = serde_json::Value::Null;
        let used = |n: u64| serde_json::json!({"completion_tokens": n});
        let rows: Vec<(&str, String, u32, bool)> = vec![
            // The backend says it was cut: refused, however the text ends.
            (
                "length",
                envelope(CUT, "length".into(), null.clone()),
                600,
                false,
            ),
            (
                "length, ended",
                envelope(ENDED, "length".into(), null.clone()),
                600,
                false,
            ),
            // The token count reached the budget.
            (
                "budget reached",
                envelope(CUT, null.clone(), used(16)),
                16,
                false,
            ),
            // A plain-text backend whose answer is long enough in bytes to have spent the
            // budget: an unended answer is refused, an ended one kept.
            ("plain, budget-sized", CUT.to_string(), 16, false),
            ("plain, budget-sized, ended", ENDED.to_string(), 16, true),
            // It provably stopped on its own: archived, ended or not.
            (
                "stop",
                envelope(CUT, "stop".into(), null.clone()),
                600,
                true,
            ),
            ("plain, under budget", CUT.to_string(), 600, true),
            (
                "under budget",
                envelope(CUT, null.clone(), used(12)),
                16,
                true,
            ),
        ];
        for (label, reply, max_tokens, archived) in rows {
            let root = temp_dir();
            let store = Arc::new(Store::new().unwrap());
            let state = FakeRepo::new();
            let log = Arc::new(Log::default());
            let cfg = ExplainConfig::new(Arc::clone(&store))
                .pr_model_label("p1")
                .pr_max_tokens(max_tokens);
            let browse = crate::space_with_explain(vec![("demo".to_string(), root.clone())], cfg);
            let k = Kernel::new(Arc::new(Fallback::new(vec![
                Arc::new(browse),
                Arc::new(fake_repo_space(&state)),
                Arc::new(fake_llm_space(&log, &reply)),
            ])));
            match source(
                &k,
                "urn:repo:demo:pr:3:explain",
                &[("as", "application/json")],
            ) {
                Ok(first) => {
                    assert!(
                        archived,
                        "{label}: a cut explanation was served: {}",
                        body(&first)
                    );
                    // Archived: the second read is a hit, no new ask.
                    let hit = json(&k, "urn:repo:demo:pr:3:explain", &[]);
                    assert_eq!(hit["derived"], false, "{label}");
                    assert_eq!(log.count(), 1, "{label}");
                }
                Err(err) => {
                    assert!(!archived, "{label}: refused: {err:?}");
                    let msg = format!("{err:?}");
                    assert!(msg.contains("cut at the output budget"), "{label}: {msg}");
                    assert!(msg.contains("nothing archived"), "{label}: {msg}");
                    // Nothing was archived: the next read asks again.
                    assert!(source(&k, "urn:repo:demo:pr:3:explain", &[]).is_err());
                    assert_eq!(log.count(), 2, "{label}");
                }
            }
            // The explain asks for the envelope face, so ikigai-llm says why it stopped.
            assert_eq!(
                log.faces.lock().unwrap().first().map(String::as_str),
                Some("application/json"),
                "{label}"
            );
            assert!(store.is_empty().unwrap() != archived, "{label}");
            std::fs::remove_dir_all(&root).ok();
        }
    }

    /// The PR page says what its explain button will do, inline, by the key
    /// the explain computes (the head commit): derive before, instant after,
    /// derive again when a new commit re-keys. Both cases pinned whole.
    #[test]
    fn the_pr_page_says_what_its_explain_will_cost() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let log = Arc::new(Log::default());
        let k = explain_kernel(&root, &store, &state, &log, "This PR adds beta.");
        let page =
            |k: &Kernel| body(&source(k, "urn:repo:demo:pr:3", &[("as", "text/html")]).unwrap());

        let before = page(&k);
        assert!(
            before.contains(
                "hx-target=\"#browse\" hx-swap=\"innerHTML\" \
                 hx-indicator=\"#browse-pr-explain-busy\" \
                 aria-describedby=\"browse-pr-explain-cost\">explain</button>"
            ),
            "{before}"
        );
        assert!(
            before.contains(
                "<div class=\"browse-status\"><p class=\"browse-cost\" \
                 id=\"browse-pr-explain-cost\">explain: not yet explained at this head commit — \
                 p1 will write it from the diff, which may take a while. After that it opens \
                 instantly.</p><p class=\"browse-busy\" id=\"browse-pr-explain-busy\" \
                 role=\"status\" aria-live=\"polite\"><span class=\"browse-busy-note\">\
                 Explaining with p1… writing a first explanation of this pull request at its \
                 head commit, which may take a while.</span></p></div>"
            ),
            "{before}"
        );
        assert_eq!(log.count(), 0, "rendering the page asked the model");

        json(&k, "urn:repo:demo:pr:3:explain", &[]);
        let after = page(&k);
        assert!(
            after.contains(
                "<div class=\"browse-status\"><p class=\"browse-cost\" \
                 id=\"browse-pr-explain-cost\">explain: already explained at this head commit \
                 by p1 — opens instantly from the archive, no model call.</p><p \
                 class=\"browse-busy\" id=\"browse-pr-explain-busy\" role=\"status\" \
                 aria-live=\"polite\"></p></div>"
            ),
            "{after}"
        );

        state.set_oid("fedcba9876543210fedcba9876543210fedcba98");
        assert!(page(&k).contains("not yet explained at this head commit"));
        assert_eq!(log.count(), 1);
        std::fs::remove_dir_all(&root).ok();
    }

    const TWO_FINDINGS: &str = "QUOTE: +fn beta() {}\nSEVERITY: major\nNOTE: The new function \
         lands without a caller - is it wired anywhere?\nQUOTE: @@ -1,3 +1,4 @@\nSEVERITY: \
         praise\nNOTE: A tight, single-hunk change - easy to review.\n";

    #[test]
    fn the_review_pass_mints_pending_findings_anchored_in_the_diff() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let log = Arc::new(Log::default());
        let k = explain_kernel(&root, &store, &state, &log, TWO_FINDINGS);

        let pass = json(&k, "urn:repo:demo:pr:3:review", &[]);
        assert_eq!(pass["derived"], true);
        assert_eq!(pass["version_tag"], "pr-review-v4@r1");
        assert_eq!(
            pass["content_hash"], OID,
            "the pass keys on the head commit"
        );
        assert_eq!(pass["about"], "urn:repo:demo:pr:3");
        assert_eq!(pass["minted"].as_array().unwrap().len(), 2);
        assert_eq!(pass["orphaned_items"], 0);
        // The whole diff fit — the honesty fields say so.
        assert_eq!(pass["reviewed_bytes"], DIFF.len());
        assert_eq!(pass["total_bytes"], DIFF.len());
        assert_eq!(log.count(), 1);
        let (prompt, system, _) = log.last();
        assert!(prompt.contains("pull request's diff"), "{prompt}");
        // The format contract is restated AFTER the diff (big diffs crowd a
        // top-only contract out of the answer — the v3 fix).
        assert!(
            prompt.rfind("format contract").unwrap() > prompt.rfind("fn gamma()").unwrap(),
            "the reminder must follow the diff: {prompt}"
        );
        assert!(system.contains("colleague's pull request"), "{system}");

        // ★ A PR pass publishes nothing either: the findings are PENDING,
        // targeting the PR IRI, machine-marked and provenance-linked — and
        // the annotation family is empty until a human answers them.
        assert_eq!(
            json(&k, "urn:repo:demo:annotations", &[])
                .as_array()
                .unwrap()
                .len(),
            0,
            "a PR review pass must not publish"
        );
        let rows = json(&k, "urn:repo:demo:findings", &[]);
        assert_eq!(rows.as_array().unwrap().len(), 2);
        // Triage order: major before praise.
        assert_eq!(rows[0]["severity"], "major");
        assert_eq!(rows[0]["state"], "pending");
        assert_eq!(rows[0]["annotates"], "urn:repo:demo:pr:3");
        assert_eq!(rows[0]["pr"], 3);
        assert_eq!(rows[0]["machine"], true);
        assert_eq!(rows[0]["creator"], "r1");
        assert!(rows[0]["generated_by"]
            .as_str()
            .unwrap()
            .starts_with("urn:ikigai:browse:review:demo:"));

        // A hit mints nothing and re-asks nothing.
        let hit = json(&k, "urn:repo:demo:pr:3:review", &[]);
        assert_eq!(hit["derived"], false);
        assert_eq!(hit["minted"], pass["minted"]);
        assert_eq!(log.count(), 1);
        assert_eq!(
            json(&k, "urn:repo:demo:findings", &[])
                .as_array()
                .unwrap()
                .len(),
            2
        );

        // Published, the machine marker appears on the diff line — and not
        // before: the PR page renders the annotation family, so a pending
        // finding is invisible there by construction.
        let html = body(&source(&k, "urn:repo:demo:pr:3", &[("as", "text/html")]).unwrap());
        assert!(!html.contains("browse-annotation-marker-machine"), "{html}");
        let pending = pass["minted"][0].as_str().unwrap();
        issue(&k, Verb::Sink, pending, &[("decision", "publish")], &cap()).unwrap();
        let html = body(&source(&k, "urn:repo:demo:pr:3", &[("as", "text/html")]).unwrap());
        assert!(html.contains("browse-annotation-marker-machine"), "{html}");
        assert!(html.contains("review by r1"), "{html}");

        // The pass's turtle records the provenance chain — onto the FINDINGS.
        let ttl = body(&source(&k, "urn:repo:demo:pr:3:review", &[("as", "text/turtle")]).unwrap());
        assert!(ttl.contains("a ik:Review"), "{ttl}");
        assert!(ttl.contains("prov:used <urn:repo:demo:pr:3>"), "{ttl}");
        assert!(ttl.contains("prov:generated <urn:iki:finding:"), "{ttl}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// A realistic diff for the anchoring fix: change lines carry `+`/`-`
    /// markers over indented code, context lines a leading space — the
    /// surface every one of the live pass's six quotes misquoted against.
    // Leading whitespace is load-bearing (context lines start with a space,
    // code carries indentation) — embedded newlines, no `\` continuations.
    const REAL_DIFF: &str = "diff --git a/src/config.rs b/src/config.rs
index 3f9c2d1..8a41b77 100644
--- a/src/config.rs
+++ b/src/config.rs
@@ -10,7 +10,9 @@ impl Config {
     pub fn load(path: &Path) -> Result<Config> {
-        let text = std::fs::read_to_string(path)?;
+        let text = std::fs::read_to_string(path)
+            .with_context(|| format!(\"reading {}\", path.display()))?;
         toml::from_str(&text).map_err(Into::into)
     }
 }
";

    #[test]
    fn model_style_quotes_anchor_in_the_marker_stripped_diff() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let log = Arc::new(Log::default());
        // Three model-style findings against REAL_DIFF:
        //   1. marker-faithful (the v2 prompt obeyed) — anchors exactly;
        //   2. a WRONG marker (`+` on what is a context line) — anchors via
        //      the marker-stripped retry, storing the original context line;
        //   3. no marker at all (the v1 live failure's shape) — a plain
        //      substring of its diff line, anchoring exactly.
        let findings = "QUOTE: -        let text = std::fs::read_to_string(path)?;\n\
             NOTE: The bare ? lost the path - good riddance.\n\
             QUOTE: +toml::from_str(&text).map_err(Into::into)\n\
             NOTE: Parse errors still lack the path context the read now carries.\n\
             QUOTE: pub fn load(path: &Path) -> Result<Config> {\n\
             NOTE: Loading stays sync - fine at config scale.\n";
        let k = explain_kernel(&root, &store, &state, &log, findings);
        state.set_diff(REAL_DIFF);

        let pass = json(&k, "urn:repo:demo:pr:3:review", &[]);
        assert_eq!(pass["derived"], true);
        assert_eq!(
            pass["minted"].as_array().unwrap().len(),
            3,
            "every model-style quote anchors: {pass}"
        );
        assert_eq!(pass["orphaned_items"], 0);

        // The stored exacts stay honest: a stripped match records the
        // ORIGINAL diff line (marker and indentation intact); exact matches
        // keep the model's own quote.
        let rows = json(&k, "urn:repo:demo:findings", &[]);
        let exacts: Vec<&str> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["exact"].as_str().unwrap())
            .collect();
        assert!(
            exacts.contains(&"pub fn load(path: &Path) -> Result<Config> {"),
            "{exacts:?}"
        );
        assert!(
            exacts.contains(&"-        let text = std::fs::read_to_string(path)?;"),
            "{exacts:?}"
        );
        assert!(
            exacts.contains(&"         toml::from_str(&text).map_err(Into::into)"),
            "{exacts:?}"
        );

        // A human Sink quoting consecutive CODE lines (no markers, the way
        // anyone reads a diff): the marker-stripped shadow carries the match
        // across the interleaved `+` columns, and the stored exact is the
        // original two diff lines.
        let ack = issue(
            &k,
            Verb::Sink,
            "urn:iki:annotation:pr-multiline",
            &[
                ("target", "urn:repo:demo:pr:3"),
                (
                    "exact",
                    "        let text = std::fs::read_to_string(path)\n            \
                     .with_context(|| format!(\"reading {}\", path.display()))?;",
                ),
                ("body", "the two-line read"),
                ("as", "application/json"),
            ],
            &cap(),
        )
        .unwrap();
        let created: serde_json::Value = serde_json::from_str(&body(&ack)).unwrap();
        assert_eq!(created["line"], 8, "anchored at the first spanned line");
        assert_eq!(
            created["exact"],
            "+        let text = std::fs::read_to_string(path)\n\
             +            .with_context(|| format!(\"reading {}\", path.display()))?;"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn pr_capabilities_are_declared_and_enforced() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let log = Arc::new(Log::default());
        let k = explain_kernel(&root, &store, &state, &log, TWO_FINDINGS);

        // No browse grant on this root: denied by the per-root check.
        let wrong_root = Capability::scoped([
            "urn:cap:browse:read:other",
            "urn:cap:exec:read:gh",
            "urn:cap:net:localhost",
            CAP_ANNOTATE,
        ]);
        for iri in ["urn:repo:demo:prs", "urn:repo:demo:pr:3"] {
            let err = issue(&k, Verb::Source, iri, &[], &wrong_root).unwrap_err();
            assert!(matches!(err, Error::Denied(_)), "{iri}: {err:?}");
        }

        // No exec grant: the FACADE's own enforcement surfaces through
        // attenuation when the sub-request dispatches.
        let no_exec = Capability::scoped(["urn:cap:browse:read:demo", "urn:cap:net:localhost"]);
        let err = issue(&k, Verb::Source, "urn:repo:demo:prs", &[], &no_exec).unwrap_err();
        assert!(matches!(err, Error::Denied(_)), "{err:?}");

        // No net grant: the explain layer is denied at the baseline before
        // any ask leaves.
        let no_net = Capability::scoped(["urn:cap:browse:read:demo", "urn:cap:exec:read:gh"]);
        let err = issue(&k, Verb::Source, "urn:repo:demo:pr:3:explain", &[], &no_net).unwrap_err();
        assert!(matches!(err, Error::Denied(_)), "{err:?}");
        assert_eq!(log.count(), 0, "no ask ever left");

        // The declared contracts: pages need the browse wildcard; explain
        // adds net; review adds net + annotate. `n` is the only binding (the
        // root is fixed per row, never an ArgSpec).
        let page = PrEndpoint {
            roots: Arc::new(std::collections::BTreeMap::from([(
                "demo".to_string(),
                root.clone(),
            )])),
            archive: None,
            explain: false,
            config: None,
        };
        let description = page.describe();
        assert_eq!(description.requires, vec![CAP_WILDCARD.to_string()]);
        let names: Vec<&str> = description.inputs.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["n", "as"]);
        let explain_desc = pr_explain_description();
        for cap in [CAP_WILDCARD, CAP_NET] {
            assert!(explain_desc.requires.contains(&cap.to_string()), "{cap}");
        }
        let review_desc = pr_review_description();
        for cap in [CAP_WILDCARD, CAP_NET] {
            assert!(review_desc.requires.contains(&cap.to_string()), "{cap}");
        }
        // ★ And NOT annotate: a PR pass produces pending findings, so the
        // authority to publish is not the authority to review (ledger #444).
        assert!(
            !review_desc.requires.contains(&CAP_ANNOTATE.to_string()),
            "a review pass must not declare the annotate capability it no longer uses"
        );
        let names: Vec<&str> = review_desc.inputs.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["n", "as", "debug"]);
        // The scoped listing: pages-tier caps only, path the sole binding.
        let scoped_desc = prs_scoped_description();
        assert_eq!(scoped_desc.requires, vec![CAP_WILDCARD.to_string()]);
        let names: Vec<&str> = scoped_desc.inputs.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["path", "state", "limit", "chrome", "as"]);
        // And the per-root grant is enforced on it like every browse row.
        let err = issue(&k, Verb::Source, "urn:repo:demo:prs:src", &[], &wrong_root).unwrap_err();
        assert!(matches!(err, Error::Denied(_)), "{err:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// ★ A PR review answer that could have been cut at the output budget
    /// does not mint its unended last finding (ledger #1052) — the file
    /// pass's rule (ledger #695, #818), from the same evidence:
    /// `Answer::ending`. Each row: the reply, the output budget, and how many
    /// of its two findings are minted. The second note never ends in
    /// punctuation; whether it is kept depends only on whether the answer
    /// could have reached the budget.
    #[test]
    fn a_pr_review_answer_cut_at_the_budget_does_not_mint_its_last_finding() {
        const CUT: &str = "QUOTE: +fn beta() {}\nSEVERITY: major\nNOTE: The new function \
             lands without a caller - is it wired anywhere?\nQUOTE: @@ -1,3 +1,4 @@\nSEVERITY: \
             praise\nNOTE: A tight, single-hunk change that is easy to";
        let envelope = |text: &str, reason: serde_json::Value, usage: serde_json::Value| {
            format!(
                "JSON:{}",
                serde_json::json!({"text": text, "finish_reason": reason, "usage": usage})
            )
        };
        let null = serde_json::Value::Null;
        let used = |n: u64| serde_json::json!({"completion_tokens": n});
        let rows: Vec<(&str, String, u32, usize)> = vec![
            // A plain-text backend (no envelope) whose answer is long enough
            // in bytes to have spent the budget: the punctuation heuristic.
            ("plain, budget-sized", CUT.to_string(), 40, 1),
            (
                "plain, budget-sized, ended",
                TWO_FINDINGS.to_string(),
                40,
                2,
            ),
            // Shorter in bytes than the budget in tokens: it cannot have been
            // cut, so the last note is kept however it ends.
            ("plain, under budget", CUT.to_string(), 800, 2),
            // The backend says it was cut: the unended last finding is refused,
            // a whole one is kept.
            (
                "length",
                envelope(CUT, "length".into(), null.clone()),
                800,
                1,
            ),
            (
                "length, ended",
                envelope(TWO_FINDINGS, "length".into(), null.clone()),
                800,
                2,
            ),
            // The token count reached the budget.
            (
                "null reason, budget reached",
                envelope(CUT, null.clone(), used(40)),
                40,
                1,
            ),
            // It provably stopped on its own: kept, ended or not.
            ("stop", envelope(CUT, "stop".into(), null.clone()), 800, 2),
            (
                "null reason, under budget",
                envelope(CUT, null.clone(), used(30)),
                40,
                2,
            ),
        ];
        for (label, reply, max_tokens, kept) in rows {
            let root = temp_dir();
            let store = Arc::new(Store::new().unwrap());
            let state = FakeRepo::new();
            let log = Arc::new(Log::default());
            let cfg = ExplainConfig::new(Arc::clone(&store))
                .review_model_label("r1")
                .review_max_tokens(max_tokens);
            let browse = crate::space_with_explain(vec![("demo".to_string(), root.clone())], cfg);
            let k = Kernel::new(Arc::new(Fallback::new(vec![
                Arc::new(browse),
                Arc::new(fake_repo_space(&state)),
                Arc::new(fake_llm_space(&log, &reply)),
            ])));
            let pass = json(&k, "urn:repo:demo:pr:3:review", &[]);
            assert_eq!(
                pass["minted"].as_array().unwrap().len(),
                kept,
                "{label}: {pass}"
            );
            // A refused finding is counted, never silently dropped.
            assert_eq!(pass["orphaned_items"], 2 - kept, "{label}: {pass}");
            let rows = json(&k, "urn:repo:demo:findings", &[]);
            assert_eq!(rows.as_array().unwrap().len(), kept, "{label}: {rows}");
            if kept == 1 {
                assert_eq!(
                    rows[0]["body"],
                    "The new function lands without a caller - is it wired anywhere?",
                    "{label}: the whole finding is the one kept"
                );
            }
            // The pass asks for the envelope face, so ikigai-llm says why the
            // answer stopped.
            assert_eq!(
                log.faces.lock().unwrap().as_slice(),
                ["application/json"],
                "{label}"
            );
            std::fs::remove_dir_all(&root).ok();
        }
    }

    /// An answer whose ONLY finding is cut mints nothing, archives nothing,
    /// and says why — the same as an answer with no parseable finding, so the
    /// key stays re-derivable. And `debug=raw` over the envelope face returns
    /// the answer's text, not the envelope.
    #[test]
    fn a_pr_review_answer_whose_only_finding_is_cut_archives_nothing() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let log = Arc::new(Log::default());
        let text = "QUOTE: +fn beta() {}\nSEVERITY: major\nNOTE: The new function lands without";
        let reply = format!(
            "JSON:{}",
            serde_json::json!({"text": text, "finish_reason": "length"})
        );
        let k = explain_kernel(&root, &store, &state, &log, &reply);
        let err = source(&k, "urn:repo:demo:pr:3:review", &[]).unwrap_err();
        let msg = format!("{err:?}");
        assert!(msg.contains("cut at the output budget"), "{msg}");
        assert!(msg.contains("nothing archived"), "{msg}");
        assert_eq!(
            json(&k, "urn:repo:demo:findings", &[])
                .as_array()
                .unwrap()
                .len(),
            0
        );
        let raw = source(&k, "urn:repo:demo:pr:3:review", &[("debug", "raw")]).unwrap();
        assert_eq!(body(&raw), text);
        // Nothing was archived: the next ask derives again.
        assert!(source(&k, "urn:repo:demo:pr:3:review", &[]).is_err());
        assert_eq!(log.count(), 3);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_collapsed_answer_errors_with_its_opening_and_debug_raw_captures_it() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let log = Arc::new(Log::default());
        // The live pr:9 failure's shape: findings, but label-free.
        let musings = "+fn beta() {}\nThe new function lands without a caller.";
        let k = explain_kernel(&root, &store, &state, &log, musings);

        let err = source(&k, "urn:repo:demo:pr:3:review", &[]).unwrap_err();
        let msg = format!("{err:?}");
        assert!(msg.contains("no parseable"), "{msg}");
        assert!(
            msg.contains("The new function lands without a caller."),
            "the raw opening must ride the error: {msg}"
        );
        assert!(msg.contains("debug=raw"), "{msg}");

        // The capture face: the answer verbatim, nothing minted or archived.
        let raw = source(&k, "urn:repo:demo:pr:3:review", &[("debug", "raw")]).unwrap();
        assert_eq!(raw.repr_type.media_type, "text/plain");
        assert_eq!(body(&raw), musings);
        let rows = json(&k, "urn:repo:demo:annotations", &[]);
        assert_eq!(rows.as_array().unwrap().len(), 0, "the probe mints nothing");
        // And the normal pass still derives fresh (nothing was archived).
        let err = source(&k, "urn:repo:demo:pr:3:review", &[]).unwrap_err();
        assert!(format!("{err:?}").contains("no parseable"), "{err:?}");
        assert_eq!(log.count(), 3);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_truncated_diff_is_reported_honestly() {
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let log = Arc::new(Log::default());
        // A prompt window smaller than the diff: the model sees a prefix,
        // quotes anchor against the WHOLE diff, and the faces say how much
        // was reviewed (the pr:9 shape — a 114 KiB diff behind a 16 KiB
        // window must not present a 14% review as the review).
        let cfg = ExplainConfig::new(Arc::clone(&store))
            .review_model_label("r1")
            .max_prompt_bytes(40);
        let browse = crate::space_with_explain(vec![("demo".to_string(), root.clone())], cfg);
        let k = Kernel::new(Arc::new(Fallback::new(vec![
            Arc::new(browse),
            Arc::new(fake_repo_space(&state)),
            Arc::new(fake_llm_space(&log, TWO_FINDINGS)),
        ])));

        let pass = json(&k, "urn:repo:demo:pr:3:review", &[]);
        assert_eq!(pass["reviewed_bytes"], 40);
        assert_eq!(pass["total_bytes"], DIFF.len());
        // `+fn beta() {}` lies past the 40-byte window yet anchors: only the
        // prompt is truncated, never the anchor surface.
        assert_eq!(pass["minted"].as_array().unwrap().len(), 2);
        let (prompt, _, _) = log.last();
        assert!(prompt.contains("… (content truncated)"), "{prompt}");

        // The archive hit serves the same numbers; the plain face names it.
        //
        // ⚠ The WORDS are the file review's now, not this face's. `PassEntry` is
        // shared, and the file review stopped truncating in review-v5 — it
        // chunks — so a short reading there means a region that did not come
        // back rather than a deliberate prefix. The diff review still truncates
        // by policy, so "coverage incomplete" understates what is known here:
        // it is the cost of one entry type serving both, and the fix is the
        // same chunking on this side, which is its own arc.
        let hit = json(&k, "urn:repo:demo:pr:3:review", &[]);
        assert_eq!(hit["derived"], false);
        assert_eq!(hit["reviewed_bytes"], 40);
        let text = body(&source(&k, "urn:repo:demo:pr:3:review", &[]).unwrap());
        assert!(
            text.contains(&format!(
                "reviewed 40 of {} bytes (coverage incomplete)",
                DIFF.len()
            )),
            "{text}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn pr_rows_are_manifold_citizens_and_derived_rows_are_not_shadowed() {
        use ikigai_core::ActionQuery;
        let root = temp_dir();
        let store = Arc::new(Store::new().unwrap());
        let state = FakeRepo::new();
        let log = Arc::new(Log::default());
        let k = explain_kernel(&root, &store, &state, &log, "text");

        // The rows survive probe-expansion: all four appear in the manifold.
        let query = ActionQuery {
            capability: Some(&cap()),
            ..Default::default()
        };
        let offered: std::collections::BTreeSet<String> = k
            .select_actions(&query)
            .into_iter()
            .map(|m| m.endpoint)
            .collect();
        for row in [
            "urn:repo:demo:prs",
            "urn:repo:demo:prs:{path}",
            "urn:repo:demo:pr:{n}",
            "urn:repo:demo:pr:{n}:explain",
            "urn:repo:demo:pr:{n}:review",
        ] {
            assert!(offered.contains(row), "missing {row}: {offered:#?}");
        }
        // And the page's trailing-{n} template does NOT swallow the derived
        // rows at resolution time (the colon guard).
        let out = json(&k, "urn:repo:demo:pr:3:explain", &[]);
        assert_eq!(out["prompt_kind"], "pr");
        std::fs::remove_dir_all(&root).ok();
    }
}
