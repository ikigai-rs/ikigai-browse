//! `urn:repo:style:layout` — the **layout stylesheet** for the `browse-*`
//! classes this crate's HTML faces emit.
//!
//! ## Why it is a resource and not a host's business
//!
//! Every face here emits markup (`browse-crumbs`, `browse-entries`,
//! `browse-review-menu`, `browse-annotate`, …) and, until this resource
//! existed, defined none of it. The rules lived as a `const &str` inside one
//! particular server's binary (`ikigai-web/src/serve.rs`), which made the
//! family's premise false:
//! *browse emits the affordance, any host with a `/k/` route serves it* — but
//! the affordance arrived unstyled everywhere except that one binary, and that
//! binary is scheduled for retirement. A tree page on a second door rendered as
//! a cascade of unstyled blobs, which is exactly what happened the hour gonk's
//! browse door went live (ledger #441).
//!
//! The shape was already in the crate: [`crate::STYLE_IRI`] proves a stylesheet
//! is a legitimate resource here. This is its sibling.
//!
//! ## Sibling, not an extension of `urn:repo:style`
//!
//! They answer different questions and change on different clocks.
//! `urn:repo:style` is the **syntax theme**: generated per read from syntect's
//! theme set, layered `a11y.toml` configuration, a contrast-floor repair pass,
//! and a golden thread per candidate config file. This sheet is **page
//! furniture**: a build constant with no configuration, no derivation and
//! nothing to cut. Folding them into one IRI would have made every existing
//! consumer of `urn:repo:style` — including `ikigai-dev-server`, which pins an
//! older browse — start receiving layout rules it never asked for, and would
//! have put a static sheet behind a config-threaded one. A host that wants only
//! highlighting (it renders its own chrome around a `<pre>`) can still take only
//! that; a host serving the browse faces links both.
//!
//! ## What it deliberately does NOT style
//!
//! ★ **Only what this crate emits.** No bare `body`, `button`, `pre`, `code`,
//! `ul` or `h*` rules — `ikigai-web`'s const string had them because it *was*
//! the page, and importing them here would have this crate restyling the door's
//! own chrome. A door hosting browse's faces inside its own layout (gonk's
//! header, nav and ledger chips) must be able to link this sheet without it
//! reaching outside the fragments browse produced. Element selectors appear only
//! below a `browse-*` class.
//!
//! The one door-level footprint is the `--browse-*` custom properties on
//! `:root`. Custom properties paint nothing on their own; they exist so the
//! palette is overridable by a door that wants its own, and they are namespaced
//! so they cannot collide with the door's.
//!
//! ## Light and dark: media queries, not `light-dark()`
//!
//! `light-dark()` resolves to its LIGHT argument unless `color-scheme` is set
//! on the element or an ancestor — and `color-scheme` is the door's declaration
//! to make, not ours. A sheet that assumed it would paint dark-theme link colors
//! on a light page for any door that had not opted in. The palette is therefore
//! a top-level block plus a `@media (prefers-color-scheme: dark)` override,
//! which is also how [`crate::STYLE_IRI`] confines its themes.
//!
//! ## Posture: the door states the FACT, this sheet decides the presentation
//!
//! ⚠ `ikigai-web` computed one rule per request from the caller's posture —
//! `Posture::ReadOnly => ".browse-annotate{display:none}"` — so a read-only
//! caller was not offered a create form the annotation Sink would refuse. That
//! is behaviour, not decoration, and a static sheet cannot compute it.
//!
//! It is not dropped, and it does not stay a CSS string in every door either.
//! The sheet carries the rule keyed on an attribute the door sets:
//!
//! ```html
//! <html data-browse-posture="read-only">
//! ```
//!
//! The selector is unanchored (`[data-browse-posture="read-only"] .browse-annotate`),
//! so the attribute may sit on `<html>`, `<body>` or the element the faces are
//! swapped into — whichever the door can reach. The door now states a fact it
//! knows (this caller is read-only) instead of a class name it should not have
//! to know, and the presentation rule lives beside the markup it hides.
//!
//! ⚠ **A door that sets nothing shows the form**, which is the pre-existing
//! behaviour on every door but `ikigai-web` and is SAFE: `urn:iki:annotation`'s
//! Sink is capability-gated regardless (`urn:cap:annotate`), so the worst case
//! is a visible button whose submission is refused — rude, not permissive. The
//! hiding was only ever honesty of presentation; it has never been the
//! boundary.

use ikigai_core::{Bindings, Description, FnEndpoint, Grammar, Invocation, Iri, Verb};

use crate::{repr_utf8, CAP_WILDCARD};

/// The layout stylesheet resource — one concrete, root-independent row, beside
/// [`crate::STYLE_IRI`]. It cannot collide with a root named `style`: a root's
/// rows always carry one of this crate's family segments
/// (`urn:repo:style:tree`, `urn:repo:style:file:{path}`, …), and `layout` is
/// not one of them.
pub const LAYOUT_IRI: &str = "urn:repo:style:layout";

/// The layout rules for every `browse-*` class the HTML faces emit.
///
/// ⚠ **Every class the faces emit appears here** — pinned by
/// `every_emitted_class_is_styled`, which reads the faces' own source. A class
/// with no rule is invisible in exactly the way this whole resource exists to
/// fix, and the gap is silent: the markup is well-formed, the page just reads
/// as a blob.
pub(crate) const LAYOUT_CSS: &str = "\
/* ikigai-browse layout — the browse-* classes the HTML faces emit.\n\
   Palette only; a door may override any of these. Nothing here paints.\n\
   Secondary text is --browse-muted, never opacity: a color the contrast test\n\
   can measure (ledger #1653). It is the host's ikigai-ui --muted token when\n\
   the host defines one, so it follows the host's theme, else the same value.\n\
   The two tints are #rrggbbaa so urn:repo:style can read them. */\n\
:root{\
--browse-link:#0b57d0;\
--browse-rule:#d0d7de;\
--browse-flag:#8a6100;\
--browse-machine:#6639ba;\
--browse-praise:#1a7f37;\
--browse-muted:var(--muted,#545d68);\
--browse-mark:#ffd40038;\
--browse-propose:#6639ba1a\
}\n\
@media (prefers-color-scheme:dark){:root{\
--browse-link:#8ab4f8;\
--browse-rule:#3d444d;\
--browse-flag:#d4a72c;\
--browse-machine:#b78af8;\
--browse-praise:#57ab5a;\
--browse-muted:var(--muted,#9ea8b3);\
--browse-mark:#ffd40024;\
--browse-propose:#b78af81f\
}}\n\
\
/* Navigation is buttons (every move is an hx-get), so the buttons must read as\n\
   links. Scoped to this crate's classes: a door's own buttons are its own.\n\
   The reset is deliberately WIDE (min-height, border-radius) because a door's\n\
   bare `button {}` rule reaches these too and is only ONE specificity point\n\
   below: gonk's is `min-height:2.5rem; border-radius:.375rem; background:accent`,\n\
   which turned every tree entry into a chip. Anything that rule sets and this\n\
   one does not, a door still decides. */\n\
.browse-home-link,\
.browse-crumb,\
.browse-dir,\
.browse-file,\
.browse-link,\
.browse-view-link,\
.browse-explain-link,\
.browse-review-link,\
.browse-prs-link,\
.browse-pr,\
.browse-annotation-line{\
background:none;border:0;border-radius:0;padding:0;margin:0;min-height:0;\
font:inherit;text-align:left;color:var(--browse-link);cursor:pointer;\
text-decoration:none\
}\n\
.browse-home-link:hover,\
.browse-crumb:hover,\
.browse-dir:hover,\
.browse-file:hover,\
.browse-link:hover,\
.browse-view-link:hover,\
.browse-explain-link:hover,\
.browse-review-link:hover,\
.browse-prs-link:hover,\
.browse-pr:hover,\
.browse-annotation-line:hover{text-decoration:underline}\n\
\
/* The compact tree-row ? is a control, too (SC 2.5.8, ledger #2929). Keep\n\
   the link-like reset above, but give every explain button a 24px target\n\
   independent of the host's font size or button rules. */\n\
.browse-explain-link{min-width:24px;min-height:24px;text-align:center}\n\
\
/* Crumbs. */\n\
.browse-crumbs{display:flex;flex-wrap:wrap;align-items:baseline;gap:.1rem;\
margin-bottom:.75rem}\n\
.browse-here{font-weight:600}\n\
.browse-sep{color:var(--browse-muted);margin:0 .15rem}\n\
\
/* The header action strip, and the disclosure menus under it. */\n\
.browse-actions{display:flex;flex-wrap:wrap;gap:.9rem;margin-bottom:.75rem}\n\
.browse-explain-menu,.browse-review-menu{margin:0 0 .75rem}\n\
.browse-explain-menu>summary,.browse-review-menu>summary{\
cursor:pointer;color:var(--browse-link);width:fit-content}\n\
.browse-explain-menu-panel,.browse-review-menu-panel{\
border:1px solid var(--browse-rule);border-radius:6px;padding:.5rem .75rem;\
margin-top:.4rem}\n\
.browse-explain-menu-heading,.browse-review-menu-heading{\
margin:0 0 .4rem;font-weight:600}\n\
.browse-explain-menu-empty,.browse-review-menu-empty{margin:.2rem 0;color:var(--browse-muted)}\n\
.browse-explain-menu-note,.browse-review-menu-note{margin:.5rem 0 0}\n\
.browse-explain-menu-body,.browse-review-menu-body{display:block}\n\
.browse-explain-choices,.browse-review-choices,.browse-explain-archived{margin:0}\n\
.browse-explain-inert,.browse-review-inert{color:var(--browse-muted);cursor:not-allowed}\n\
\
/* What a model-backed click will cost, and its wait (crate::progress). The\n\
   cost line keeps the door's own text color at full opacity, so its contrast\n\
   is the page's body-text contrast; it is information, not decoration. The\n\
   note is hidden until htmx marks its region in flight with `htmx-request` —\n\
   stated HERE because gonk turns htmx's own indicator styles off. The region\n\
   itself is never hidden: a live region that exists before its note appears\n\
   is what makes the appearance an announcement. */\n\
.browse-status{margin:0 0 .75rem}\n\
.browse-cost{margin:.15rem 0;font-size:.9em;max-width:46rem}\n\
.browse-cost:empty{display:none}\n\
.browse-busy{margin:0}\n\
.browse-busy-note{display:none}\n\
.browse-busy.htmx-request>.browse-busy-note{display:block;margin:.4rem 0;\
padding:.35rem .6rem;border-left:3px solid var(--browse-link);max-width:46rem}\n\
.browse-entries li.htmx-request>.browse-busy-note{display:inline;font-size:.9em}\n\
\
/* Tree entries. */\n\
.browse-entries{list-style:none;padding-left:0;margin:0}\n\
.browse-entries li{padding:.1rem 0}\n\
.browse-dir{font-weight:600}\n\
/* browse-size is the generic muted detail, not only a byte count: a menu
   heading nests one, so it states its weight rather than inheriting 600. */\n\
.browse-size{color:var(--browse-muted);font-size:.85em;font-weight:400;margin-left:.5rem}\n\
\
/* The explanation face: prose, then its provenance line. */\n\
.browse-explain p{margin:.6rem 0;max-width:46rem}\n\
.browse-provenance{margin-top:1.25rem;color:var(--browse-muted);font-size:.85em}\n\
\
/* The file face. `.browse-line` stays INLINE: LinesWithEndings keeps each\n\
   line's own newline inside the span, so a block would double-space the file. */\n\
.browse-code{padding:.6rem .8rem;border-radius:6px;overflow-x:auto;\
font:13px/1.45 ui-monospace,SFMono-Regular,Menlo,monospace}\n\
.browse-code code{font:inherit}\n\
.browse-ln{display:inline-block;width:4ch;margin-right:1ch;text-align:right;\
color:inherit;text-decoration:none;user-select:none;\
-webkit-user-select:none}\n\
.browse-ln:hover{text-decoration:underline}\n\
.browse-line-annotated,.browse-line:target{background:var(--browse-mark)}\n\
/* The line marks and the L{n} links in a card sit inside running text, so\n\
   they are underlined, not told apart by color alone (SC 1.4.1, ledger #1653). */\n\
.browse-annotation-marker{margin-right:.35ch;color:inherit;\
text-decoration:underline;text-underline-offset:.2em}\n\
.browse-annotation-line{text-decoration:underline}\n\
.browse-annotation-marker-machine{color:var(--browse-machine)}\n\
/* Proposals (ledger #496): a PENDING finding drawn beside its line under\n\
   `proposals=`. A different tint than an annotated line and a different glyph\n\
   than either annotation marker, because nothing here is published and the\n\
   page must not read as if it were. The severity classes colour the mark and\n\
   the badge; every colour is a palette property above and sits over the\n\
   contrast floor (`the_palette_clears_the_contrast_floor`). */\n\
.browse-line-proposed{background:var(--browse-propose)}\n\
.browse-proposal-marker{margin-right:.35ch;color:inherit;text-decoration:underline;\
text-underline-offset:.2em}\n\
.browse-proposal-marker-critical,.browse-proposal-marker-major,\
.browse-proposal-severity-critical,.browse-proposal-severity-major{\
color:var(--browse-flag)}\n\
.browse-proposal-marker-minor,.browse-proposal-marker-info,\
.browse-proposal-severity-minor,.browse-proposal-severity-info{\
color:var(--browse-machine)}\n\
.browse-proposal-marker-praise,.browse-proposal-severity-praise{\
color:var(--browse-praise)}\n\
.browse-proposals{display:grid;gap:.75rem;margin-top:1.25rem}\n\
.browse-proposals-note{font-size:.85em;color:var(--browse-muted);margin:0}\n\
.browse-proposal{border-left:3px dotted var(--browse-machine);padding-left:.6rem}\n\
.browse-proposal-critical,.browse-proposal-major{border-left-color:var(--browse-flag)}\n\
.browse-proposal-minor,.browse-proposal-info{border-left-color:var(--browse-machine)}\n\
.browse-proposal-praise{border-left-color:var(--browse-praise)}\n\
.browse-proposal-orphaned{color:var(--browse-muted)}\n\
.browse-proposal-line{background:none;border:0;padding:0;margin:0;font:inherit;\
color:var(--browse-link);text-decoration:underline}\n\
.browse-proposal-severity{font-size:.72em;white-space:nowrap;margin-right:.35rem;\
padding:.05em .5em;border:1px solid currentColor;border-radius:999px}\n\
.browse-proposal-label{font-size:.72em;text-transform:uppercase;letter-spacing:.06em;\
color:var(--browse-muted);margin-right:.35rem}\n\
.browse-proposal-model{color:var(--browse-muted);font-size:.85em}\n\
.browse-proposal-quote{margin:.15rem 0;padding-left:.5rem;\
border-left:2px solid var(--browse-rule);font-style:italic;color:var(--browse-muted)}\n\
.browse-proposal-body{margin:.25rem 0}\n\
.browse-proposal-flag{font-size:.72em;white-space:nowrap;margin-left:.35rem;\
padding:.05em .5em;border:1px solid var(--browse-flag);border-radius:999px;\
color:var(--browse-flag)}\n\
.browse-proposal-link{font-size:.85em;color:var(--browse-link);text-decoration:none;\
word-break:break-all}\n\
.browse-proposal-link:hover{text-decoration:underline}\n\
.browse-binary{color:var(--browse-muted);font-style:italic}\n\
\
/* A review pass that found nothing: the statement IS the page body, so it\n\
   carries the page's weight rather than the provenance line's whisper — an\n\
   empty page is what a broken pass looks like. */\n\
.browse-review-clean{border-left:3px solid var(--browse-machine);\
padding-left:.6rem;margin-top:1.25rem}\n\
\
/* Annotations: cards in reading order, then the create form. */\n\
.browse-annotations{display:grid;gap:.75rem;margin-top:1.25rem}\n\
/* Long quotes and paths must not set the minimum width of the grid. */\n\
.browse-annotation{border-left:3px solid var(--browse-rule);padding-left:.6rem;\
overflow-wrap:anywhere}\n\
.browse-annotation-machine{border-left-color:var(--browse-machine)}\n\
.browse-annotation-orphaned{color:var(--browse-muted)}\n\
.browse-annotation-model,.browse-annotation-path{color:var(--browse-muted);font-size:.85em}\n\
.browse-annotation-quote{margin:.15rem 0;padding-left:.5rem;\
border-left:2px solid var(--browse-rule);font-style:italic;color:var(--browse-muted)}\n\
.browse-annotation-body{margin:.25rem 0}\n\
.browse-annotation-flag{display:inline-block;font-size:.72em;white-space:normal;margin-left:.35rem;\
padding:.05em .5em;border:1px solid var(--browse-flag);border-radius:.7em;\
color:var(--browse-flag)}\n\
/* A successful annotate (ledger #658): the note shown while the target's view\n\
   loads back, and the new card in that view, marked and focused. */\n\
.browse-annotated-note{font-size:.85em;color:var(--browse-muted)}\n\
.browse-annotated-back{color:var(--browse-link)}\n\
.browse-annotation-new{border-left-color:var(--browse-link);background:var(--browse-mark)}\n\
.browse-annotation-new:focus{outline:2px solid var(--browse-link);outline-offset:2px}\n\
/* One annotation opened on its own (ledger #1948): its card and the way to its target. */\n\
.browse-annotation-view-open{font-size:.85em}\n\
.browse-annotation-view-open a{color:var(--browse-link)}\n\
\
/* The pending review queue (ledger #444). A finding is a MACHINE CLAIM
   AWAITING A HUMAN, and it must never read as a published note: the dashed
   rule and the state class carry that at a glance. */\n\
.browse-finding{border-left-style:dashed}\n\
.browse-finding-pending{border-left-color:var(--browse-flag)}\n\
.browse-finding-published{border-left-style:solid}\n\
.browse-finding-declined{color:var(--browse-muted)}\n\
/* Superseded (ledger #504): undecided, but the file's current review does not
   carry it — still answerable, so dimmed rather than hidden, and the note says
   why before anyone spends a decision on it. */\n\
.browse-finding-superseded{color:var(--browse-muted)}\n\
.browse-finding-superseded-note{font-style:italic}\n\
.browse-findings-superseded{font-size:.85em;color:var(--browse-muted);margin:.5rem 0}\n\
.browse-finding-severity{font-size:.72em;white-space:nowrap;margin-right:.35rem;\
padding:.05em .5em;border:1px solid currentColor;border-radius:999px}\n\
.browse-finding-severity-critical,.browse-finding-severity-major{\
color:var(--browse-flag)}\n\
.browse-finding-severity-minor,.browse-finding-severity-info,\
.browse-finding-severity-praise,.browse-finding-severity-unrated{color:var(--browse-muted)}\n\
.browse-finding-rater{font-size:.72em;color:var(--browse-muted);margin-right:.75rem}\n\
.browse-finding-decision,.browse-finding-reason{font-size:.85em;color:var(--browse-muted);\
margin:.25rem 0}\n\
.browse-finding-minted{color:inherit}\n\
/* The decision Sink's HTML answer (ledger #1988): the answer in words, full
   strength (no opacity), above the decided card. */\n\
.browse-finding-decided{font-weight:600;margin:.5rem 0}\n\
.browse-finding-decline-reason{font-weight:600}\n\
.browse-finding-prior{font-size:.85em;color:var(--browse-muted);margin:.25rem 0;\
border-left:3px solid var(--browse-flag);padding-left:.5rem}\n\
.browse-finding-prior-link{color:inherit}\n\
.browse-findings-declined{font-size:.85em;color:var(--browse-muted);margin:.5rem 0}\n\
.browse-findings-declined ul{margin:.25rem 0 0 1rem;padding:0}\n\
.browse-finding-decide{display:grid;gap:.4rem;max-width:32rem;margin:.5rem 0}\n\
.browse-finding-decide textarea,.browse-finding-decide select{font:inherit;\
padding:.3rem}\n\
.browse-finding-decide button{justify-self:start}\n\
/* Revisions (ledger #653): an unconfirmed decline says so in the flag color, the
   revise affordance stays folded under the record, and a retraction reads as a
   record line above the form that answers the finding again. */\n\
.browse-finding-unconfirmed{color:var(--browse-flag);font-style:italic}\n\
.browse-finding-retracted{font-style:italic}\n\
.browse-finding-revise{font-size:.85em;margin:.25rem 0}\n\
.browse-finding-retract{display:grid;gap:.4rem;max-width:32rem;margin:.5rem 0}\n\
.browse-finding-retract textarea{font:inherit;padding:.3rem}\n\
.browse-finding-retract button{justify-self:start}\n\
/* The reproduced mark (ledger #696): a word in the record line, weighted like a
   decline reason, and its affordance folded under a publication's record. */\n\
.browse-finding-reproduced{font-weight:600}\n\
.browse-finding-reproduce{font-size:.85em;margin:.25rem 0}\n\
.browse-findings-unconfirmed{margin:.5rem 0}\n\
.browse-findings-unconfirmed-group{font-size:.95em;margin:.75rem 0 .25rem}\n\
.browse-finding-label{font-size:.85em;color:var(--browse-muted)}\n\
.browse-findings-note{font-size:.85em;color:var(--browse-muted);margin:.5rem 0}\n\
.browse-findings-empty{color:var(--browse-muted);font-style:italic}\n\
.browse-findings-states{display:flex;flex-wrap:wrap;gap:.4rem;margin:.5rem 0}\n\
.browse-findings-state-current{font-weight:600;text-decoration:underline}\n\
/* A page of the findings listing (ledger #1663): where it sits, and the way on. */\n\
.browse-findings-page{display:flex;flex-wrap:wrap;align-items:center;gap:.5rem;font-size:.85em;margin:.75rem 0}\n\
.browse-findings-next{font:inherit}\n\
.browse-findings-link{font:inherit}\n\
/* Finding groups (ledger #506): proposals a human decides once — a group is a
   bordered section so its members read as one batch, and the twin or the kept
   finding sits above them, set apart, because it is context, not a member. */\n\
.browse-findings-groups-note{font-size:.85em;color:var(--browse-muted);margin:.5rem 0}\n\
.browse-findings-group-kinds{display:flex;flex-wrap:wrap;gap:.4rem;margin:.5rem 0}\n\
.browse-findings-group-kind{font:inherit}\n\
.browse-findings-group-kind-current{font-weight:600;text-decoration:underline}\n\
.browse-findings-group-count{font-size:.8em;color:var(--browse-muted)}\n\
.browse-findings-group{border:1px solid var(--browse-rule);border-radius:4px;\
padding:.5rem .75rem;margin:.75rem 0}\n\
.browse-findings-group-label{font-size:1em;margin:.25rem 0}\n\
.browse-findings-group-reason{font-size:.85em;color:var(--browse-muted);margin:.25rem 0}\n\
.browse-findings-group-twin,.browse-findings-group-kept{font-size:.9em;color:var(--browse-muted);\
margin:.25rem 0 .5rem 0}\n\
\
.browse-annotate{display:grid;gap:.4rem;max-width:32rem;margin:1rem 0}\n\
/* A text field and its visible label (ledger #1653): the words above the\n\
   field, not a placeholder that goes when typing starts (SC 3.3.2). */\n\
.browse-field{display:grid;gap:.2rem}\n\
.browse-field input,.browse-field textarea,.browse-annotation select,\
.browse-annotation button,.browse-annotate button{box-sizing:border-box;min-width:0;max-width:100%}\n\
.browse-field input,.browse-field textarea{font:inherit;padding:.3rem}\n\
.browse-annotate input,.browse-annotate textarea{font:inherit;padding:.3rem}\n\
/* The submit is a real button and reads as one — only its placement is ours, so\n\
   a door that styles buttons keeps its own. */\n\
.browse-annotate button{justify-self:start}\n\
\
/* The read-only posture the DOOR states; see this module's header. The Sink is\n\
   capability-gated regardless — this is honesty, not the boundary. */\n\
[data-browse-posture=\"read-only\"] .browse-annotate{display:none}\n\
\
/* Pull requests: the listing, the lazy per-directory block, the PR page. */\n\
.browse-prs{list-style:none;padding-left:0;margin:0}\n\
.browse-prs li{padding:.15rem 0}\n\
.browse-pr-state{font-size:.72em;white-space:nowrap;padding:.05em .5em;\
border:1px solid currentColor;border-radius:999px;color:var(--browse-muted)}\n\
.browse-pr-branch,.browse-pr-updated{color:var(--browse-muted);font-size:.85em}\n\
.browse-prs-more{min-width:24px;min-height:24px}\n\
.browse-prs-empty,.browse-prs-scope{color:var(--browse-muted)}\n\
.browse-pr-meta h3{margin:.25rem 0}\n\
.browse-pr-line,.browse-pr-head{margin:.1rem 0;color:var(--browse-muted);font-size:.9em}\n\
.browse-recent-prs{margin-top:1.5rem}\n\
.browse-recent-prs h4{margin:0 0 .35rem}\n\
.browse-recent-prs-loading{color:var(--browse-muted)}\n\
";

/// One palette property's value as [`LAYOUT_CSS`] writes it, in the light
/// (`dark == false`) or the dark block: the first `:root{…}` is light, the one
/// inside the media query is dark. `urn:repo:style` reads the line tints through
/// this, so the tint the floor pass measures against is the tint this sheet
/// paints, with no second copy to drift (ledger #1653).
pub(crate) fn palette_value(dark: bool, name: &str) -> Option<&'static str> {
    LAYOUT_CSS
        .split(":root{")
        .nth(if dark { 2 } else { 1 })?
        .split('}')
        .next()?
        .split(';')
        .find_map(|declaration| {
            let (property, value) = declaration.split_once(':')?;
            (property.trim() == name).then_some(value.trim())
        })
}

/// The layout sheet's one concrete grammar row: the bare [`LAYOUT_IRI`], no
/// bindings — it is the same sheet whatever the roots are.
pub(crate) struct LayoutRow;

impl Grammar for LayoutRow {
    fn match_iri(&self, iri: &Iri) -> Option<Bindings> {
        (iri.as_str() == LAYOUT_IRI).then(Bindings::new)
    }

    fn pattern(&self) -> String {
        LAYOUT_IRI.to_string()
    }
}

/// `urn:repo:style:layout` — a build constant, so `.cacheable()` with **no**
/// golden thread. That is the one place this resource differs in kind from
/// [`crate::style_endpoint`], and it is deliberate: a thread is a promise that
/// something cuts it, and nothing can change this sheet inside a running
/// process. Cacheable rather than uncacheable because effective expiry
/// PROPAGATES — a door that composes this sheet into a cached page shell would
/// otherwise lose that page's cache to a constant.
///
/// There is no per-root residual to enforce, so the declared wildcard IS the
/// whole check, exactly as for the theme sheet.
pub(crate) fn layout_endpoint() -> FnEndpoint {
    FnEndpoint::new("browse-layout", |_inv: &Invocation<'_>| {
        Ok(repr_utf8("text/css", LAYOUT_CSS.to_string()).cacheable())
    })
    .with_description(layout_description())
}

fn layout_description() -> Description {
    Description::new("browse-layout")
        .title("Layout stylesheet")
        .summary(
            "The layout rules for the browse-* classes this crate's HTML faces emit — \
             urn:repo:style:layout, text/css. A door serving the browse faces links this \
             BESIDE urn:repo:style: that one is the syntax theme for the hl- classes inside \
             a file view, this one is the page furniture (crumbs, entry lists, the action \
             strip, the explain and review disclosure menus, annotation cards and the \
             create form, the pull-request listings). It styles only what this crate emits \
             — no bare body, button, pre or heading rules — so a host can link it inside \
             its own chrome without this sheet reaching the host's markup. Light and dark \
             via a top-level palette plus a prefers-color-scheme override, because \
             light-dark() needs a color-scheme declaration the door owns; the palette is \
             --browse-* custom properties a door may override. A door that knows the \
             caller cannot write annotations sets data-browse-posture=\"read-only\" on any \
             ancestor and the create form is hidden — presentation only, since the \
             annotation Sink is capability-gated regardless. A build constant: cacheable, \
             no configuration, no golden thread.",
        )
        .verb(Verb::Source)
        .verb(Verb::Meta)
        .requires(CAP_WILDCARD)
        .output("text/css;charset=utf-8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Classes the faces build by CONCATENATION rather than as a whole
    /// `class="…"` literal, so the scan below cannot see them. Each names its
    /// site; adding one here without adding a rule fails the same assertion.
    const DYNAMIC_CLASSES: &[&str] = &[
        // `lib.rs`: `class="browse-{kind}"`, kind from `Kind::label()`.
        "browse-dir",
        "browse-file",
        "browse-link",
        // `lib.rs`: the line wrapper's class is chosen before the format.
        "browse-line",
        "browse-line-annotated",
        // `annotate.rs`: appended to `browse-annotation`.
        "browse-annotation-orphaned",
        "browse-annotation-machine",
        "browse-annotation-new",
        // `annotate.rs`: `browse-finding-{state}`, state from
        // `Annotation::state()`.
        "browse-finding",
        "browse-finding-pending",
        "browse-finding-published",
        "browse-finding-declined",
        "browse-finding-superseded",
        // `finding.rs`: `browse-finding-severity-{severity}`, one per
        // `finding::SEVERITIES` plus the unrated case.
        "browse-finding-severity-critical",
        "browse-finding-severity-major",
        "browse-finding-severity-minor",
        "browse-finding-severity-info",
        "browse-finding-severity-praise",
        "browse-finding-severity-unrated",
        // `finding.rs`: the current state button in the queue's state nav.
        "browse-findings-state-current",
        // `group.rs`: the current kind button in the group view's kind nav.
        "browse-findings-group-kind-current",
        // `lib.rs` / `annotate.rs`: `proposals=` — the line wrapper's class,
        // and `browse-proposal-marker-{severity}`, `browse-proposal-{severity}`,
        // `browse-proposal-severity-{severity}`, one per `finding::SEVERITIES`
        // (an unrated finding matches no requested word and is never drawn).
        "browse-line-proposed",
        "browse-proposal-marker-critical",
        "browse-proposal-marker-major",
        "browse-proposal-marker-minor",
        "browse-proposal-marker-info",
        "browse-proposal-marker-praise",
        "browse-proposal-critical",
        "browse-proposal-major",
        "browse-proposal-minor",
        "browse-proposal-info",
        "browse-proposal-praise",
        "browse-proposal-severity-critical",
        "browse-proposal-severity-major",
        "browse-proposal-severity-minor",
        "browse-proposal-severity-info",
        "browse-proposal-severity-praise",
        "browse-proposal-orphaned",
    ];

    /// Every severity word the finding contract declares has a proposal
    /// rule for each of its three classed sites — so a NEW severity cannot
    /// ship with a mark that renders in the page's default colour. Reads the
    /// list from `finding::SEVERITIES` rather than retyping it.
    #[test]
    fn every_severity_word_has_its_proposal_rules() {
        for severity in crate::finding::SEVERITIES {
            for site in ["proposal-marker", "proposal", "proposal-severity"] {
                let class = format!(".browse-{site}-{severity}");
                assert!(
                    LAYOUT_CSS.contains(&class),
                    "{class} has no rule — a `{severity}` proposal would draw uncoloured"
                );
            }
        }
    }

    /// ★ The palette's FOREGROUND properties clear `ikigai-a11y`'s contrast
    /// floor against the page grounds a door is likeliest to use — white, and
    /// the near-black most dark schemes sit on. The sheet paints no ground of
    /// its own (a door decides), so the two grounds are an assumption stated
    /// here rather than a fact read from anywhere; what the test pins is that
    /// a severity colour added for `proposals=` does not slip under the floor
    /// a door cannot see past. The `--browse-mark` / `--browse-propose` tints
    /// are backgrounds behind inherited text and are not foregrounds.
    /// `--browse-muted` is checked at its fallback, the value a door without
    /// ikigai-ui's `--muted` token gets.
    #[test]
    fn the_palette_clears_the_contrast_floor() {
        use ikigai_a11y::{ratio, Rgba};
        const FLOOR: f64 = 4.5;
        let light = Rgba::parse("#ffffff").unwrap();
        let dark = Rgba::parse("#0d1117").unwrap();
        let mut checked = 0;
        for (scheme, ground) in [("light", light), ("dark", dark)] {
            // The first `:root{…}` block is the light palette; the one inside
            // the media query is the dark one.
            let block = LAYOUT_CSS
                .split(":root{")
                .nth(match scheme {
                    "light" => 1,
                    _ => 2,
                })
                .and_then(|rest| rest.split('}').next())
                .expect("both palette blocks are present");
            for declaration in block.split(';') {
                let Some((name, value)) = declaration.split_once(':') else {
                    continue;
                };
                // A host token with a fallback: the fallback is ours.
                let value = value
                    .strip_prefix("var(")
                    .and_then(|v| v.split_once(','))
                    .map_or(value, |(_, fallback)| fallback.trim_end_matches(')'));
                // `--browse-rule` is a hairline border, never text — a rule
                // held to a text floor would have to be near-black. The two
                // tints are grounds (`#rrggbbaa`), checked in `urn:repo:style`.
                if !value.starts_with('#')
                    || name == "--browse-rule"
                    || name == "--browse-mark"
                    || name == "--browse-propose"
                {
                    continue;
                }
                let colour = Rgba::parse(value.trim()).unwrap();
                let contrast = ratio(colour, ground);
                assert!(
                    contrast >= FLOOR,
                    "{scheme} {name}:{value} is {contrast:.2}:1 against {ground}, under the \
                     {FLOOR}:1 floor"
                );
                checked += 1;
            }
        }
        // Five foreground properties per scheme: link, flag, machine, praise, muted.
        assert_eq!(
            checked, 10,
            "the palette scan stopped seeing the properties"
        );
    }

    /// ★ No text is dimmed by `opacity` (ledger #1653). Opacity blends a
    /// color toward whatever is behind it, so a palette color that clears the
    /// floor can render under it, and no test that reads colors sees it: axe
    /// measured line numbers at 2.24:1 and the finding labels at 2.2 to 4.2:1
    /// while the palette test above was green. Secondary text says
    /// `color:var(--browse-muted)` instead, which that test measures.
    #[test]
    fn no_rule_dims_text_with_opacity() {
        let mut sheet = String::new();
        let mut rest = LAYOUT_CSS;
        while let Some(open) = rest.find("/*") {
            sheet.push_str(&rest[..open]);
            rest = rest[open..]
                .find("*/")
                .map_or("", |close| &rest[open + close + 2..]);
        }
        sheet.push_str(rest);
        let dimmed: Vec<&str> = sheet
            .split('}')
            .filter(|block| block.contains("opacity"))
            .collect();
        assert!(
            dimmed.is_empty(),
            "these rules dim with opacity, which no contrast test measures: {dimmed:?}"
        );
    }

    /// The tints `urn:repo:style` measures against are read from this sheet,
    /// so they must stay in a form it can parse: `#rrggbbaa`.
    #[test]
    fn the_line_tints_are_readable_colors_in_both_schemes() {
        for dark in [false, true] {
            for name in ["--browse-mark", "--browse-propose"] {
                let value = palette_value(dark, name)
                    .unwrap_or_else(|| panic!("{name} is missing (dark: {dark})"));
                let tint = ikigai_a11y::Rgba::parse(value)
                    .unwrap_or_else(|e| panic!("{name}:{value} is not #rrggbbaa: {e}"));
                assert!(!tint.is_opaque(), "{name} is a tint, so it is translucent");
            }
        }
    }

    /// Every `browse-*` class the faces emit has a rule in [`LAYOUT_CSS`].
    ///
    /// ★ This is the regression this whole resource exists to prevent, and it
    /// cannot be caught by rendering: unstyled markup is well-formed markup.
    /// The scan reads the faces' own source at COMPILE time (`include_str!`),
    /// so it needs no fixture, no filesystem and no git history — it holds in a
    /// shallow CI checkout.
    ///
    /// ⚠ It checks only that the class is MENTIONED. A rule that mentions a
    /// class and styles it wrongly is a human's job; a class mentioned nowhere
    /// is a blob on someone's page.
    #[test]
    fn every_emitted_class_is_styled() {
        let sources = [
            include_str!("lib.rs"),
            include_str!("annotate.rs"),
            include_str!("explain.rs"),
            include_str!("review.rs"),
            include_str!("pr.rs"),
            include_str!("finding.rs"),
            include_str!("group.rs"),
            include_str!("revision.rs"),
            include_str!("progress.rs"),
        ];
        let mut emitted: BTreeSet<&str> = DYNAMIC_CLASSES.iter().copied().collect();
        for source in sources {
            // Every `class=\"…\"` literal in the emitted markup. The escaped
            // quote is what a Rust string literal spells, so this matches the
            // markup and never a doc comment's prose.
            for attribute in source.split("class=\\\"").skip(1) {
                let Some(value) = attribute.split("\\\"").next() else {
                    continue;
                };
                for class in value.split_whitespace() {
                    // `{…}`-interpolated segments belong to DYNAMIC_CLASSES.
                    let class = class.split('{').next().unwrap_or(class);
                    if class.starts_with("browse-") && class.len() > "browse-".len() {
                        emitted.insert(class);
                    }
                }
            }
        }
        // The container class itself carries no rule on purpose: it is the
        // faces' wrapper, and a door positions it.
        emitted.remove("browse");
        let unstyled: Vec<&str> = emitted
            .iter()
            .copied()
            .filter(|class| !LAYOUT_CSS.contains(&format!(".{class}")))
            .collect();
        assert!(
            unstyled.is_empty(),
            "emitted by a face and styled nowhere: {unstyled:?} — every browse-* class \
             the markup carries needs a rule in LAYOUT_CSS, or it renders as an unstyled \
             blob on every door (ledger #441)"
        );
        // The scan itself must keep working: a refactor that stopped finding
        // classes would make the assertion above vacuously true.
        assert!(
            emitted.len() > 40,
            "the class scan found only {} classes ({emitted:?}) — it has stopped seeing \
             the markup, and this test would pass vacuously",
            emitted.len()
        );
    }

    /// ★ The sheet must not reach outside the markup this crate emits. A door
    /// links it inside its OWN page (gonk's header, nav and chrome), so a bare
    /// element selector here would restyle the door.
    ///
    /// Checked structurally: every selector in the sheet either sits below a
    /// `browse-` class, is the posture attribute, or is `:root` (custom
    /// properties, which paint nothing).
    #[test]
    fn no_selector_reaches_outside_the_browse_markup() {
        // Comments carry commas and periods of their own; strip them before
        // anything tries to read a selector out of the text.
        let mut sheet = String::new();
        let mut rest = LAYOUT_CSS;
        while let Some(open) = rest.find("/*") {
            sheet.push_str(&rest[..open]);
            rest = rest[open..]
                .find("*/")
                .map_or("", |close| &rest[open + close + 2..]);
        }
        sheet.push_str(rest);
        let mut offenders: Vec<String> = Vec::new();
        for block in sheet.split('}') {
            let Some(selectors) = block.split('{').next() else {
                continue;
            };
            for selector in selectors.split(',') {
                // Strip comments and at-rules (the media block's own line).
                let selector = selector
                    .trim()
                    .trim_start_matches("@media (prefers-color-scheme:dark)")
                    .trim();
                if selector.is_empty() || selector == ":root" {
                    continue;
                }
                let anchored =
                    selector.contains(".browse-") || selector.starts_with("[data-browse-posture");
                if !anchored {
                    offenders.push(selector.to_string());
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "these selectors reach outside the browse markup and would restyle the door's \
             own page: {offenders:?}"
        );
    }

    // tests/browser/annotation-reflow.py measures the rendered panels at 320 CSS px.
    #[test]
    fn annotation_text_and_controls_can_shrink_in_the_grid() {
        let rule = |selector: &str| {
            LAYOUT_CSS
                .split_once(&format!("{selector}{{"))
                .unwrap_or_else(|| panic!("missing rule for {selector}"))
                .1
                .split_once('}')
                .unwrap()
                .0
        };
        assert!(rule(".browse-annotation").contains("overflow-wrap:anywhere"));
        assert!(rule(".browse-annotation-flag").contains("white-space:normal"));
        let controls = rule(
            ".browse-field input,.browse-field textarea,.browse-annotation select,\
             .browse-annotation button,.browse-annotate button",
        );
        for property in ["box-sizing:border-box", "min-width:0", "max-width:100%"] {
            assert!(controls.contains(property), "missing {property}");
        }
    }

    /// The posture rule survived the move out of `ikigai-web`, keyed on the
    /// attribute a door sets rather than computed per request into a `<style>`.
    #[test]
    fn the_read_only_posture_rule_is_present_and_unanchored() {
        assert!(
            LAYOUT_CSS
                .contains("[data-browse-posture=\"read-only\"] .browse-annotate{display:none}"),
            "the read-only posture rule is the one behavioural rule in this sheet"
        );
        // Unanchored: no `:root[…]`/`html[…]` prefix, so the door may set the
        // attribute on whichever element it can reach.
        assert!(
            !LAYOUT_CSS.contains(":root[data-browse-posture")
                && !LAYOUT_CSS.contains("html[data-browse-posture"),
            "the posture selector must match the attribute on ANY ancestor"
        );
    }
}
