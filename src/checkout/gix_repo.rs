//! Opening a repository in-process for a browse root (ledger #4263), behind the opt-in
//! `gix-reads` feature.
//!
//! [`Jailed::with_gix_repository`] is the ONE function in this crate that opens a repository
//! through gitoxide: no other code calls `gix::open`, `gix::discover` or `ThreadSafeRepository`,
//! or reaches another repository through the one it lends, and
//! `only_this_module_opens_a_repository` below holds the crate to that. It lends the repository
//! to a closure and never returns it: it opens, runs the caller's reads, then checks again that
//! the root's names still lead to the directories the jail opened, and returns the closure's
//! answer only if they do. The other rules are checked when the repository is opened, so a
//! caller opens once for each request.
//!
//! It is no weaker than the hardened CLI path ([`super::harden_git`]); where gitoxide cannot do
//! what the CLI does, or where following the repository would read outside it, the repository
//! is REFUSED rather than read. Each rule, what the CLI path does, what this path does and the
//! test that holds it is in `docs/research/gix-reads.md`, "Opening a repository for a browse
//! root":
//!
//! 1. Discovery starts at the jailed directory, pinned: the name must still lead to the
//!    directory the jail opened, before discovery, after opening and after the caller's reads.
//!    It walks upward, never across a filesystem, with no ceiling taken from the environment,
//!    and it stops where git stops: a `.git` that is not a directory, below the work tree
//!    found, refuses the repository.
//! 2. A discovered bare repository is refused (`safe.bareRepository=explicit`), and so is a
//!    repository whose configuration turns it bare or moves its work tree (`core.worktree` with
//!    `core.bare=false`). A linked worktree of a bare repository is served.
//! 3. No `GIT_*` variable is read. `HOME` and `XDG_CONFIG_HOME` are read, to find the user's
//!    configuration, as the CLI does.
//! 4. A repository not owned by the current user is refused unless a protected
//!    `safe.directory` (system or global configuration) names it, as the CLI refuses one.
//! 5. The CLI path's command-scope configuration (`core.fsmonitor=false`,
//!    `core.hooksPath=/dev/null`, `safe.bareRepository=explicit`) is applied here too.
//! 6. The object directory and every alternate must resolve inside the repository's common
//!    directory, with no symbolic link at the object directory, its two-character folders,
//!    `pack` or `info`, nor at `index`, `config`, `config.worktree` or `shallow`.
//! 7. A `.git` file is followed only to a linked worktree whose private git directory links
//!    back to it; a `.git` symbolic link and every other `.git` file are refused.
//! 8. `include` and `includeIf` sections in the repository's own configuration are refused,
//!    and no configuration file's includes are followed.
//! 9. A symbolic link at `HEAD`, `packed-refs` or anywhere under `refs/` is refused.
//! 10. Replace refs read as the CLI reads them; a repository with `info/grafts`, which
//!     gitoxide does not read, is refused.
//! 11. A `gitoxide` section in the repository's own configuration is refused: git has no such
//!     settings.
//! 12. A format gitoxide cannot read as git does is refused: an `extensions.*` key outside
//!     [`KNOWN_EXTENSIONS`], or a `refStorage` other than `files`.

use std::fmt::Display;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use gix::sec::Permission;
use ikigai_core::{Error, Result};

use super::{Jailed, PROTECTED_CONFIG};

/// Rule 12: the `extensions.*` keys (lowercase) gitoxide reads as git does. `refStorage` is
/// known only with the value `files`.
const KNOWN_EXTENSIONS: &[&str] = &[
    "objectformat",
    "worktreeconfig",
    "relativeworktrees",
    "preciousobjects",
    "refstorage",
];

#[cfg(test)]
thread_local! {
    /// Test seam for rule 4: the trust gitoxide would derive from a repository owned by
    /// another user, which a test cannot create without root. Set, it replaces only the
    /// initial ownership check; `safe.directory` is still judged by gitoxide as in production.
    static ASSUME_TRUST: std::cell::Cell<Option<gix::sec::Trust>> =
        const { std::cell::Cell::new(None) };
    /// Test seam for "what was opened is what was judged": called with the work tree after
    /// every rule has judged the repository and before gitoxide opens it.
    static BEFORE_OPEN: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
}

/// A refusal under one of the rules above: the repository exists, and browse will not read it.
fn refused(start: &Path, why: impl Display) -> Error {
    Error::Endpoint(format!(
        "browse: the git repository for `{}` is refused: {why}",
        start.display()
    ))
}

/// Resolve `path`, refusing the repository if it cannot be.
#[allow(clippy::disallowed_methods)] // ambient: fs: resolves a path of the repository that encloses a Jailed directory
fn canonical(start: &Path, path: &Path, what: &str) -> Result<PathBuf> {
    path.canonicalize()
        .map_err(|e| refused(start, format!("{what} cannot be resolved: {e}")))
}

/// What is at `path`, without following a final symbolic link: `None` if nothing is. A failure
/// other than absence keeps its own kind (rule 1 and "not found" below).
#[allow(clippy::disallowed_methods)] // ambient: fs: inspects one name in the repository that encloses a Jailed directory
fn entry(start: &Path, path: &Path) -> Result<Option<std::fs::Metadata>> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::Endpoint(format!(
            "browse: the git repository for `{}` cannot be judged: `{}`: {e}",
            start.display(),
            path.display()
        ))),
    }
}

/// Whether `path` is a symbolic link.
fn is_link(start: &Path, path: &Path) -> Result<bool> {
    Ok(entry(start, path)?.is_some_and(|meta| meta.is_symlink()))
}

/// What gitoxide may read from the process environment and where it may load configuration
/// from (rules 3 and 8).
fn permissions() -> gix::open::Permissions {
    let mut env = gix::open::permissions::Environment::isolated();
    // Where the user's own (global) configuration is: the CLI reads it too, and `safe.directory`
    // is honored only from there or from the system's.
    env.home = Permission::Allow;
    env.xdg_config_home = Permission::Allow;
    gix::open::Permissions {
        env,
        config: gix::open::permissions::Config {
            git_binary: false,
            system: true,
            git: true,
            user: true,
            env: false,
            includes: false,
        },
        attributes: gix::open::permissions::Attributes::all(),
    }
}

/// The discovery options (rules 1 and 3): from the pinned directory, upward, on one
/// filesystem, with no ceiling and no variable taken from the environment (`upwards_opts`,
/// never the `_with_environment_overrides` entry points or `apply_environment`).
fn discovery(start: &Path) -> gix::discover::upwards::Options<'_> {
    gix::discover::upwards::Options {
        ceiling_dirs: Vec::new(),
        match_ceiling_dir_or_error: false,
        cross_fs: false,
        dot_git_only: false,
        current_dir: Some(start),
        ..Default::default()
    }
}

// ambient: fs: gitoxide reads the repository that encloses a Jailed directory, opened only under the rules above
#[allow(clippy::disallowed_methods)]
impl Jailed {
    /// Open the repository this jailed directory is in, in-process, under the rules in the
    /// module documentation, and lend it to `read`. After `read` returns, the root's names must
    /// still lead to the directories the jail opened, or the answer is an error. A directory
    /// in no repository is `NotFound`; a repository a rule refuses is `Endpoint`, naming the
    /// rule; a failure while looking keeps its own kind.
    pub(crate) fn with_gix_repository<T>(
        &self,
        read: impl FnOnce(&gix::Repository) -> Result<T>,
    ) -> Result<T> {
        let repository = self.open_gix()?;
        let answer = read(&repository);
        drop(repository);
        self.still_pinned()?;
        answer
    }

    fn open_gix(&self) -> Result<gix::Repository> {
        let start = self.path.as_path();
        self.still_pinned()?;

        let found = match gix::discover::upwards_opts(start, discovery(start)) {
            Ok((found, _)) => found,
            Err(e) => return Err(not_there(start, &e)),
        };
        let (work, git_dir, common, linked) = match found {
            // Rule 2: what the CLI's `safe.bareRepository=explicit` refuses.
            gix::discover::repository::Path::Repository(_) => {
                return Err(refused(
                    start,
                    "discovery found a bare repository (safe.bareRepository=explicit)",
                ))
            }
            gix::discover::repository::Path::WorkTree(work) => {
                let work = canonical(start, &work, "the work tree")?;
                let dot_git = work.join(".git");
                // Rule 7: only a real `.git` directory here; a symbolic link is a `.git` that
                // points elsewhere.
                if !entry(start, &dot_git)?.is_some_and(|meta| meta.file_type().is_dir()) {
                    return Err(refused(start, "`.git` is not a directory"));
                }
                // A git directory with a `commondir` of its own shares another repository's
                // objects and refs: only a linked worktree's private directory may.
                if entry(start, &dot_git.join("commondir"))?.is_some() {
                    return Err(refused(
                        start,
                        "the git directory names a common directory but is no linked worktree",
                    ));
                }
                let git_dir = canonical(start, &dot_git, "the git directory")?;
                (work, git_dir.clone(), git_dir, false)
            }
            gix::discover::repository::Path::LinkedWorkTree { work_dir, git_dir } => {
                let work = canonical(start, &work_dir, "the work tree")?;
                let (git_dir, common) = linked_worktree(start, &work, &git_dir)?;
                (work, git_dir, common, true)
            }
        };

        stops_where_git_stops(start, Some(&work))?;
        confine(start, &git_dir, &common)?;

        let mut options = gix::open::Options::default()
            .permissions(permissions())
            // Rule 4: refuse, as git does, rather than open with reduced trust.
            .bail_if_untrusted(true)
            // Rule 5: the CLI path's command scope, verbatim.
            .config_overrides(
                PROTECTED_CONFIG
                    .iter()
                    .map(|(key, value)| format!("{key}={value}")),
            );
        #[cfg(test)]
        {
            if let Some(trust) = ASSUME_TRUST.get() {
                options = options.with(trust);
            }
            if let Some(hook) = BEFORE_OPEN.get() {
                hook(&work);
            }
        }
        #[cfg(not(test))]
        let _ = &mut options;
        let repository = gix::ThreadSafeRepository::open_opts(&work, options)
            .map_err(|e| refused(start, e))?
            .to_thread_local();

        // What was opened is what was judged: configuration may not make it bare or move
        // its work tree (rule 2), nor move its git or common directory. A linked worktree of a
        // bare repository inherits `core.bare=true` and is served, as the CLI serves it.
        if !linked && repository.is_bare() {
            return Err(refused(start, "its configuration makes it bare"));
        }
        let Some(opened_work) = repository.workdir() else {
            return Err(refused(start, "it has no work tree"));
        };
        if canonical(start, opened_work, "the work tree")? != work {
            return Err(refused(
                start,
                "its configuration moves the work tree (core.worktree)",
            ));
        }
        if canonical(start, repository.git_dir(), "the git directory")? != git_dir
            || canonical(start, repository.common_dir(), "the common directory")? != common
        {
            return Err(refused(
                start,
                "the opened git directory is not the judged one",
            ));
        }
        own_configuration(start, &repository)?;
        self.still_pinned()?;
        Ok(repository)
    }

    /// Rule 1: the jailed names still lead to the directories the jail opened, so a swap of
    /// the root (or of a directory below it) cannot point discovery at another repository.
    fn still_pinned(&self) -> Result<()> {
        let same = |handle: std::io::Result<std::fs::Metadata>, path: &Path| match (
            handle,
            std::fs::metadata(path),
        ) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        };
        if same(self.root_handle.metadata(), &self.root)
            && same(self.open().and_then(|dir| dir.metadata()), &self.path)
        {
            Ok(())
        } else {
            Err(refused(
                &self.path,
                "the directory was replaced after the jail judged it",
            ))
        }
    }
}

/// What a failed discovery is: only a repository that is not there is `NotFound`, and then only
/// if git would not have stopped earlier (rule 1). A failure while looking keeps its own kind.
fn not_there(start: &Path, e: &gix::Error) -> Error {
    let absent = matches!(
        e.downcast_any_ref::<gix::discover::upwards::Error>(),
        Some(
            gix::discover::upwards::Error::NoGitRepository { .. }
                | gix::discover::upwards::Error::NoGitRepositoryWithinFs { .. }
        )
    );
    if !absent {
        return Error::Endpoint(format!(
            "browse: looking for the git repository of `{}` failed: {e}",
            start.display()
        ));
    }
    if let Err(stopped) = stops_where_git_stops(start, None) {
        return stopped;
    }
    Error::NotFound(format!(
        "browse: `{}` is not in a git repository: {e}",
        start.display()
    ))
}

/// Rule 1: git stops at the first `.git` it meets that is not a directory (it reports an
/// invalid or dangling gitfile), where gitoxide would walk on to an enclosing repository.
/// Every directory from `start` up to, not including, `work` (or up to `/` when discovery
/// found nothing) must have no `.git`, or a `.git` directory.
fn stops_where_git_stops(start: &Path, work: Option<&Path>) -> Result<()> {
    if let Some(work) = work {
        if !start.starts_with(work) {
            return Err(refused(
                start,
                "the work tree found does not enclose the root",
            ));
        }
    }
    for dir in start.ancestors().take_while(|dir| Some(*dir) != work) {
        let dot_git = dir.join(".git");
        if entry(start, &dot_git)?.is_some_and(|meta| !meta.file_type().is_dir()) {
            return Err(refused(
                start,
                format!(
                    "`{}` is not a repository, and git stops there",
                    dot_git.display()
                ),
            ));
        }
    }
    Ok(())
}

/// Rule 7: a `.git` file is followed only to a linked worktree: its target is
/// `<common>/worktrees/<name>`, whose `commondir` names `<common>` and whose `gitdir` names
/// this `.git` file back. Returns the canonical private git directory and common directory.
#[allow(clippy::disallowed_methods)] // ambient: fs: reads a linked worktree's link files in the repository that encloses a Jailed directory
fn linked_worktree(start: &Path, work: &Path, git_dir: &Path) -> Result<(PathBuf, PathBuf)> {
    let elsewhere = || refused(start, "`.git` points elsewhere than a linked worktree");
    let dot_git = work.join(".git");
    if !entry(start, &dot_git)?.is_some_and(|meta| meta.file_type().is_file()) {
        return Err(elsewhere());
    }
    let git_dir = canonical(start, git_dir, "the git directory")?;
    let worktrees = git_dir.parent().ok_or_else(elsewhere)?;
    if worktrees.file_name() != Some(std::ffi::OsStr::new("worktrees")) {
        return Err(elsewhere());
    }
    let common = worktrees.parent().ok_or_else(elsewhere)?.to_path_buf();
    let linked = |file: &str| -> Option<PathBuf> {
        let text = std::fs::read_to_string(git_dir.join(file)).ok()?;
        git_dir
            .join(text.trim_end_matches(['\n', '\r']))
            .canonicalize()
            .ok()
    };
    if linked("commondir").as_deref() != Some(common.as_path()) {
        return Err(elsewhere());
    }
    if linked("gitdir") != dot_git.canonicalize().ok() {
        return Err(elsewhere());
    }
    Ok((git_dir, common))
}

/// Rules 6, 9 and 10, judged on disk before the repository is opened.
fn confine(start: &Path, git_dir: &Path, common: &Path) -> Result<()> {
    // Rule 6: no symbolic link where git and gitoxide would follow one out of the repository,
    // in the common directory and in a linked worktree's private one.
    for dir in [common, git_dir] {
        for name in ["index", "config", "config.worktree", "shallow"] {
            if is_link(start, &dir.join(name))? {
                return Err(refused(start, format!("`{name}` is a symbolic link")));
            }
        }
    }
    // Rule 6: the object directory, and every alternate it names (recursively), inside the
    // common directory, with no symbolic link among their folders.
    let objects = common.join("objects");
    // A linked `objects` is refused here, so the directory itself is inside.
    object_folders(start, &objects)?;
    let alternates = gix::odb::alternate::resolve(objects, common)
        .map_err(|e| refused(start, format!("its alternates cannot be read: {e}")))?;
    for alternate in alternates {
        if !canonical(start, &alternate, "an alternate")?.starts_with(common) {
            return Err(refused(start, "an alternate is outside the repository"));
        }
        object_folders(start, &alternate)?;
    }
    // Rule 10: gitoxide does not read grafts, so a repository that has them would answer
    // differently from the CLI.
    for dir in [common, git_dir] {
        if entry(start, &dir.join("info/grafts"))?.is_some() {
            return Err(refused(start, "it has grafts (info/grafts)"));
        }
    }
    // Rule 9: no symbolic link among the refs, which git and gitoxide would follow anywhere.
    for dir in [common, git_dir] {
        for name in ["HEAD", "packed-refs"] {
            if is_link(start, &dir.join(name))? {
                return Err(refused(start, format!("`{name}` is a symbolic link")));
            }
        }
        if refs_have_a_link(start, &dir.join("refs"))? {
            return Err(refused(start, "a symbolic link is among its refs"));
        }
    }
    Ok(())
}

/// Rule 6: no symbolic link at an object directory, its two-character folders, `pack` or
/// `info`. Loose objects themselves are not checked.
#[allow(clippy::disallowed_methods)] // ambient: fs: lists an object directory of the repository that encloses a Jailed directory
fn object_folders(start: &Path, objects: &Path) -> Result<()> {
    let linked = || {
        refused(
            start,
            format!(
                "a symbolic link is among the folders of `{}`",
                objects.display()
            ),
        )
    };
    if is_link(start, objects)? {
        return Err(linked());
    }
    for name in ["pack", "info"] {
        if is_link(start, &objects.join(name))? {
            return Err(linked());
        }
    }
    let listing = std::fs::read_dir(objects).map_err(|e| {
        refused(
            start,
            format!("`{}` cannot be read: {e}", objects.display()),
        )
    })?;
    for item in listing {
        let item = item.map_err(|e| {
            refused(
                start,
                format!("`{}` cannot be read: {e}", objects.display()),
            )
        })?;
        let name = item.file_name();
        let fan_out = name.len() == 2
            && name
                .to_str()
                .is_some_and(|name| name.bytes().all(|b| b.is_ascii_hexdigit()));
        if fan_out && is_link(start, &item.path())? {
            return Err(linked());
        }
    }
    Ok(())
}

/// Rules 8, 11 and 12: what the repository's own configuration (`config`, `config.worktree`)
/// may not hold.
fn own_configuration(start: &Path, repository: &gix::Repository) -> Result<()> {
    let snapshot = repository.config_snapshot();
    for section in snapshot.plumbing().sections() {
        if !matches!(
            section.meta().source,
            gix::config::Source::Local | gix::config::Source::Worktree
        ) {
            continue;
        }
        let name = section.header().name();
        // Rule 8: includes are never followed (`permissions`), and a repository whose own
        // configuration asks for one is refused, since the CLI would read it.
        if name.eq_ignore_ascii_case(b"include") || name.eq_ignore_ascii_case(b"includeIf") {
            return Err(refused(
                start,
                "its configuration has an `include` or `includeIf` section",
            ));
        }
        // Rule 11: gitoxide reads its own settings where git reads none.
        if name.eq_ignore_ascii_case(b"gitoxide") {
            return Err(refused(
                start,
                "its configuration has a `gitoxide` section, which git does not read",
            ));
        }
        // Rule 12: a format gitoxide cannot read as git does.
        if name.eq_ignore_ascii_case(b"extensions") {
            for key in section.value_names() {
                let key = key.to_ascii_lowercase();
                if !KNOWN_EXTENSIONS.contains(&key.as_str()) {
                    return Err(refused(
                        start,
                        format!("its format needs `extensions.{key}`, which gitoxide cannot read as git does"),
                    ));
                }
                if key == "refstorage"
                    && !section
                        .values(&key)
                        .last()
                        .is_some_and(|value| value.eq_ignore_ascii_case(b"files"))
                {
                    return Err(refused(
                        start,
                        "its refs are not stored as files (extensions.refStorage)",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Whether `dir` is, or holds anywhere below it, a symbolic link. A missing `refs` (a linked
/// worktree's private directory usually has none) holds none.
#[allow(clippy::disallowed_methods)] // ambient: fs: lists the refs of the repository that encloses a Jailed directory
fn refs_have_a_link(start: &Path, dir: &Path) -> Result<bool> {
    let Some(meta) = entry(start, dir)? else {
        return Ok(false);
    };
    if meta.is_symlink() {
        return Ok(true);
    }
    if meta.is_dir() {
        let unreadable =
            |e: std::io::Error| refused(start, format!("its refs cannot be read: {e}"));
        for item in std::fs::read_dir(dir).map_err(unreadable)? {
            if refs_have_a_link(start, &item.map_err(unreadable)?.path())? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    /// A fresh, canonical scratch directory, shell-plain (hooks run through a shell).
    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "browse-gix-open-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    /// `git -C dir` for fixture setup, unhardened, with a throwaway identity.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .env_remove("GIT_DIR")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// A repository at `dir` with one commit holding `a.txt`; returns the commit id.
    fn repository(dir: &Path, content: &str) -> String {
        std::fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q"]);
        std::fs::write(dir.join("a.txt"), content).unwrap();
        git(dir, &["add", "a.txt"]);
        git(dir, &["commit", "-q", "-m", content]);
        git(dir, &["rev-parse", "HEAD"])
    }

    /// A linked worktree of `main` at `worktree`, on a new branch named after its folder.
    fn worktree(main: &Path, worktree: &Path) {
        let branch = worktree.file_name().unwrap().to_str().unwrap();
        git(
            main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                branch,
                worktree.to_str().unwrap(),
            ],
        );
    }

    /// Run `read` on the repository of the browse root `dir`.
    fn read<T>(dir: &Path, read: impl FnOnce(&gix::Repository) -> T) -> Result<T> {
        Jailed::root(dir)
            .unwrap()
            .with_gix_repository(|repository| Ok(read(repository)))
    }

    fn open(dir: &Path) -> Result<()> {
        read(dir, |_| ())
    }

    fn head(repository: &gix::Repository) -> String {
        repository.head_id().unwrap().to_string()
    }

    fn work_tree(repository: &gix::Repository) -> PathBuf {
        repository.workdir().unwrap().canonicalize().unwrap()
    }

    /// The hardened CLI path's answer for `args`, run where browse runs it.
    fn cli(dir: &Path, args: &[&str]) -> std::process::Output {
        Jailed::root(dir).unwrap().git(args).unwrap()
    }

    fn cli_head(dir: &Path) -> String {
        let out = cli(dir, &["rev-parse", "HEAD"]);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[track_caller]
    fn assert_refused<T: std::fmt::Debug>(result: Result<T>, why: &str) {
        match result {
            Err(Error::Endpoint(message)) => {
                assert!(
                    message.contains(why),
                    "refused for another reason than `{why}`: {message}"
                )
            }
            Err(other) => panic!("expected a refusal ({why}), got {other:?}"),
            Ok(answer) => panic!("expected a refusal ({why}), read {answer:?}"),
        }
    }

    /// Rule 1, mirroring `git_runs_in_the_jailed_root`: discovery starts at the root and walks
    /// up to the work tree's top as the CLI does, and a root in no repository is not found.
    #[test]
    fn discovery_starts_at_the_root_and_walks_up_like_the_cli() {
        let top = scratch("walk");
        let commit = repository(&top, "top\n");
        std::fs::create_dir(top.join("pub")).unwrap();
        let (work, id) = read(&top.join("pub"), |r| (work_tree(r), head(r))).unwrap();
        assert_eq!((work, id.as_str()), (top.clone(), commit.as_str()));
        assert_eq!(cli_head(&top.join("pub")), commit);

        let lone = scratch("lone");
        assert!(matches!(open(&lone), Err(Error::NotFound(_))));
        assert!(!cli(&lone, &["rev-parse", "--is-inside-work-tree"])
            .status
            .success());
        std::fs::remove_dir_all(top).unwrap();
        std::fs::remove_dir_all(lone).unwrap();
    }

    /// Rule 1, mirroring `replacing_root_does_not_redirect_reads_lists_or_git`: a root swapped
    /// for a link to another repository after the jail judged it opens nothing.
    #[test]
    fn replacing_the_root_does_not_redirect_the_repository() {
        let base = scratch("swap");
        let (root, outside) = (base.join("root"), base.join("outside"));
        std::fs::create_dir(&root).unwrap();
        repository(&outside, "secret\n");
        let top = Jailed::root(&root).unwrap();
        std::fs::rename(&root, base.join("saved")).unwrap();
        symlink(&outside, &root).unwrap();
        assert_refused(top.with_gix_repository(|r| Ok(head(r))), "replaced");
        assert!(!top
            .git(&["rev-parse", "--is-inside-work-tree"])
            .unwrap()
            .status
            .success());
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 1: a root swapped while the caller reads makes the answer an error, though the
    /// reads themselves succeeded.
    #[test]
    fn swapping_the_root_during_the_reads_is_an_error() {
        let base = scratch("swap-during");
        let (root, outside) = (base.join("root"), base.join("outside"));
        let commit = repository(&root, "inside\n");
        repository(&outside, "outside\n");
        let top = Jailed::root(&root).unwrap();
        let mut seen = None;
        let answer = top.with_gix_repository(|repository| {
            seen = Some(head(repository));
            std::fs::rename(&root, base.join("saved")).unwrap();
            symlink(&outside, &root).unwrap();
            Ok(head(repository))
        });
        assert_eq!(seen.as_deref(), Some(commit.as_str()));
        assert_refused(answer, "replaced");
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 1: git stops at a `.git` that is not a directory ("invalid gitfile format", or a
    /// gitfile naming a missing folder), where gitoxide would walk on to the enclosing
    /// repository. Both paths refuse to read the enclosing one.
    #[test]
    fn discovery_stops_where_git_stops() {
        let top = scratch("stop");
        repository(&top, "outer\n");
        for (tag, text) in [
            ("invalid", "this is not a gitfile\n".to_string()),
            (
                "missing",
                format!("gitdir: {}\n", top.join("no-such-folder").display()),
            ),
        ] {
            let inner = top.join(tag).join("deeper");
            std::fs::create_dir_all(&inner).unwrap();
            std::fs::write(top.join(tag).join(".git"), text).unwrap();
            assert!(
                !cli(&inner, &["rev-parse", "HEAD"]).status.success(),
                "{tag}"
            );
            assert_refused(open(&inner), "git stops there");
            assert_refused(open(&top.join(tag)), "git stops there");
        }
        std::fs::remove_dir_all(top).unwrap();
    }

    /// Only a repository that is not there is `NotFound`: a permission error while looking
    /// keeps its own kind, as `path_error` does for the jail.
    #[test]
    fn a_failure_while_looking_is_not_absence() {
        use std::os::unix::fs::PermissionsExt;
        let top = scratch("looking");
        std::fs::create_dir(top.join("pub")).unwrap();
        let root = Jailed::root(&top).unwrap().child("pub").unwrap();
        // Readable, not searchable: the folder opens, `pub/.git` cannot be looked at.
        std::fs::set_permissions(top.join("pub"), std::fs::Permissions::from_mode(0o600)).unwrap();
        let result = root.with_gix_repository(|_| Ok(()));
        std::fs::set_permissions(top.join("pub"), std::fs::Permissions::from_mode(0o700)).unwrap();
        match result {
            Err(Error::Endpoint(message)) => {
                assert!(message.contains("cannot be judged"), "{message}")
            }
            other => panic!("expected the permission error, got {other:?}"),
        }
        std::fs::remove_dir_all(top).unwrap();
    }

    /// Only a repository that is not there is `NotFound`: every other discovery failure
    /// (a ceiling, untrusted, a failure to read) keeps its own kind.
    #[test]
    fn only_absence_is_not_found() {
        use gix::error::ErrorExt;
        let lone = scratch("absence");
        let absent = [
            gix::discover::upwards::Error::NoGitRepository { path: lone.clone() }.raise(),
            gix::discover::upwards::Error::NoGitRepositoryWithinFs {
                path: lone.clone(),
                limit: PathBuf::from("/"),
            }
            .raise(),
        ];
        for e in absent {
            assert!(matches!(not_there(&lone, &e), Error::NotFound(_)), "{e}");
        }
        let failed = [
            gix::discover::upwards::Error::NoGitRepositoryWithinCeiling {
                path: lone.clone(),
                ceiling_height: 1,
            }
            .raise(),
            std::io::Error::from(std::io::ErrorKind::PermissionDenied).raise(),
        ];
        for e in failed {
            assert!(matches!(not_there(&lone, &e), Error::Endpoint(_)), "{e}");
        }
        std::fs::remove_dir_all(lone).unwrap();
    }

    /// Rule 2, mirroring `an_embedded_bare_repository_in_a_root_runs_none_of_its_config`:
    /// tracked files spelling a bare repository, and a root that is one, are refused by both
    /// paths.
    #[test]
    fn a_bare_repository_is_refused_as_the_cli_refuses_it() {
        let top = scratch("bare");
        repository(&top, "top\n");
        let embedded = top.join("pub");
        for (name, content) in [
            ("HEAD", "ref: refs/heads/main\n"),
            (
                "config",
                "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tworktree = .\n",
            ),
            ("objects/.keep", ""),
            ("refs/.keep", ""),
        ] {
            let path = embedded.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        git(&top, &["add", "-A"]);
        git(&top, &["commit", "-q", "-m", "embedded"]);
        assert_refused(open(&embedded), "bare repository");
        assert!(!cli(&embedded, &["rev-parse", "HEAD"]).status.success());

        let bare = scratch("bare-root");
        git(&bare, &["init", "-q", "--bare"]);
        assert_refused(open(&bare), "bare repository");
        let out = cli(&bare, &["rev-parse", "--git-dir"]);
        assert!(!out.status.success(), "{out:?}");
        std::fs::remove_dir_all(top).unwrap();
        std::fs::remove_dir_all(bare).unwrap();
    }

    /// Rule 2: configuration that makes the repository bare, or moves its work tree with
    /// `core.worktree` and `core.bare=false`, refuses it. `core.worktree` without `core.bare`
    /// is ignored, and the folder found is used.
    #[test]
    fn configuration_may_not_make_it_bare_or_move_its_work_tree() {
        let base = scratch("moved");
        let elsewhere = base.join("elsewhere");
        repository(&elsewhere, "elsewhere\n");

        let bare = base.join("bare");
        repository(&bare, "bare\n");
        git(&bare, &["config", "core.bare", "true"]);
        assert_refused(open(&bare), "makes it bare");

        let moved = base.join("moved");
        repository(&moved, "moved\n");
        git(
            &moved,
            &["config", "core.worktree", elsewhere.to_str().unwrap()],
        );
        assert_refused(open(&moved), "moves the work tree");

        let ignored = base.join("ignored");
        let commit = repository(&ignored, "ignored\n");
        git(&ignored, &["config", "--unset", "core.bare"]);
        git(
            &ignored,
            &["config", "core.worktree", elsewhere.to_str().unwrap()],
        );
        let (work, id) = read(&ignored, |r| (work_tree(r), head(r))).unwrap();
        assert_eq!((work, id), (ignored.clone(), commit));
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 2: a linked worktree of a bare repository is served, as the CLI serves it: from
    /// `git clone --bare` with `git worktree add`, and in the layout with a `.bare` folder.
    #[test]
    fn a_linked_worktree_of_a_bare_repository_is_served() {
        let base = scratch("bare-linked");
        let source = base.join("source");
        repository(&source, "source\n");

        let bare = base.join("bare.git");
        git(
            &base,
            &[
                "clone",
                "-q",
                "--bare",
                source.to_str().unwrap(),
                "bare.git",
            ],
        );
        let linked = base.join("linked");
        worktree(&bare, &linked);
        assert_eq!(read(&linked, head).unwrap(), cli_head(&linked));
        assert_eq!(read(&linked, work_tree).unwrap(), linked);

        let project = base.join("project");
        std::fs::create_dir(&project).unwrap();
        git(
            &project,
            &["clone", "-q", "--bare", source.to_str().unwrap(), ".bare"],
        );
        std::fs::write(project.join(".git"), "gitdir: ./.bare\n").unwrap();
        let main = project.join("main-tree");
        worktree(&project, &main);
        assert_eq!(read(&main, head).unwrap(), cli_head(&main));
        assert_eq!(read(&main, work_tree).unwrap(), main);
        // The project folder itself is a `.git` file naming a bare repository: refused.
        assert_refused(open(&project), "points elsewhere");
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Set by the parent of a child-process test: which check the child runs.
    const CHILD: &str = "BROWSE_GIX_OPEN_CHILD";

    /// Run one `#[ignore]`d child test in a fresh process with `env` set, so the variables
    /// never reach the other tests in this binary.
    fn run_child(test: &str, env: &[(&str, &Path)], mode: &str) {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--ignored", "--exact", "--nocapture", "--test-threads=1"])
            .arg(format!("checkout::gix_repo::tests::{test}"))
            .env(CHILD, mode);
        for (name, value) in env {
            command.env(name, value);
        }
        let out = command.output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "child {test} ({mode}): {stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn child_path(name: &str) -> PathBuf {
        PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is unset")))
    }

    /// A scratch `HOME` whose `.gitconfig` is `config`, and an empty `XDG_CONFIG_HOME`.
    fn home(tag: &str, config: &str) -> (PathBuf, PathBuf) {
        let home = scratch(tag);
        std::fs::write(home.join(".gitconfig"), config).unwrap();
        let xdg = home.join("xdg");
        std::fs::create_dir(&xdg).unwrap();
        (home, xdg)
    }

    /// Rule 3, mirroring `tests/host_env.rs`: a host started with every repository-selecting
    /// variable pointing at another repository, a ceiling two levels above the root (below the
    /// work tree's top), inherited command-scope configuration and the object-store switches
    /// still opens the root's own repository and reads it as it is.
    #[test]
    fn the_inherited_git_environment_is_ignored() {
        let base = scratch("env");
        let (top, outside) = (base.join("top"), base.join("outside"));
        let commit = repository(&top, "inside\n");
        std::fs::create_dir_all(top.join("pub/deeper/deepest")).unwrap();
        repository(&outside, "outside\n");
        // A replace ref the root's reads must honor unless GIT_NO_REPLACE_OBJECTS is read.
        let second = {
            std::fs::write(top.join("a.txt"), "second\n").unwrap();
            git(&top, &["commit", "-q", "-am", "second"]);
            git(&top, &["rev-parse", "HEAD"])
        };
        git(&top, &["replace", &commit, &second]);
        std::fs::write(base.join("expected"), format!("{second}\n{commit}\n")).unwrap();
        let outside_git = outside.join(".git");
        run_child(
            "env_child",
            &[
                ("BROWSE_CHILD_ROOT", &top.join("pub/deeper/deepest")),
                ("BROWSE_CHILD_EXPECTED", &base.join("expected")),
                ("GIT_DIR", &outside_git),
                ("GIT_WORK_TREE", &outside),
                ("GIT_COMMON_DIR", &outside_git),
                ("GIT_INDEX_FILE", &outside_git.join("index")),
                ("GIT_OBJECT_DIRECTORY", &outside_git.join("objects")),
                (
                    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
                    &outside_git.join("objects"),
                ),
                ("GIT_NAMESPACE", Path::new("elsewhere")),
                // Two levels above the root, below the work tree's top: gitoxide would stop
                // there if it read the variable (it probes the ceiling folder itself).
                ("GIT_CEILING_DIRECTORIES", &top.join("pub")),
                ("GIT_DISCOVERY_ACROSS_FILESYSTEM", Path::new("1")),
                ("GIT_NO_REPLACE_OBJECTS", Path::new("1")),
                ("GIT_CONFIG_COUNT", Path::new("1")),
                ("GIT_CONFIG_KEY_0", Path::new("core.worktree")),
                ("GIT_CONFIG_VALUE_0", &outside),
                ("GIT_CONFIG_GLOBAL", &outside_git.join("config")),
            ],
            "env",
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    #[ignore = "a child process of the_inherited_git_environment_is_ignored"]
    fn env_child() {
        assert_eq!(std::env::var(CHILD).as_deref(), Ok("env"));
        let root = child_path("BROWSE_CHILD_ROOT");
        let expected = std::fs::read_to_string(child_path("BROWSE_CHILD_EXPECTED")).unwrap();
        let (second, first) = expected.trim().split_once('\n').unwrap();
        let top = root.ancestors().nth(3).unwrap();
        let (work, id, replaced, replacement) = read(&root, |repository| {
            let find = |hex: &str| {
                repository
                    .find_object(gix::ObjectId::from_hex(hex.as_bytes()).unwrap())
                    .unwrap()
                    .data
                    .clone()
            };
            (
                work_tree(repository),
                head(repository),
                find(first),
                find(second),
            )
        })
        .unwrap();
        assert_eq!(work, top);
        assert_eq!(id, second);
        // The replaced commit reads as its replacement, as `git cat-file` reads it.
        assert_eq!(replaced, replacement);
    }

    /// Rule 4: a repository owned by another user is refused, as the CLI refuses it ("dubious
    /// ownership"), unless a protected `safe.directory` names it; then both read it.
    /// Ownership is simulated on both paths, since a test cannot chown without root: the CLI
    /// through git's own `GIT_TEST_ASSUME_DIFFERENT_OWNER`, gitoxide through [`ASSUME_TRUST`].
    /// Every half runs in a child with a scratch `HOME`, so the machine's own `safe.directory`
    /// (`*` on GitHub's runners) decides nothing: each `.gitconfig` resets the list with an
    /// empty `directory =` after a `*`, and the `*`-only control shows the reset is what
    /// refuses.
    #[test]
    fn foreign_ownership_is_refused_unless_safe_directory_names_it() {
        let top = scratch("owner");
        repository(&top, "owned\n");
        for (tag, config, mode) in [
            (
                "reset",
                "[safe]\n\tdirectory = *\n\tdirectory =\n".to_string(),
                "refused",
            ),
            ("star", "[safe]\n\tdirectory = *\n".to_string(), "read"),
            (
                "named",
                format!(
                    "[safe]\n\tdirectory = *\n\tdirectory =\n\tdirectory = {}\n",
                    top.display()
                ),
                "read",
            ),
        ] {
            let (home, xdg) = home(&format!("owner-{tag}"), &config);
            run_child(
                "ownership_child",
                &[
                    ("BROWSE_CHILD_ROOT", &top),
                    ("HOME", &home),
                    ("XDG_CONFIG_HOME", &xdg),
                ],
                mode,
            );
            std::fs::remove_dir_all(home).unwrap();
        }
        std::fs::remove_dir_all(top).unwrap();
    }

    #[test]
    #[ignore = "a child process of foreign_ownership_is_refused_unless_safe_directory_names_it"]
    fn ownership_child() {
        let mode = std::env::var(CHILD).unwrap();
        let root = child_path("BROWSE_CHILD_ROOT");
        let mut command = Jailed::root(&root).unwrap().git_command().unwrap();
        let out = command
            .args(["rev-parse", "HEAD"])
            .env("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")
            .output()
            .unwrap();
        ASSUME_TRUST.set(Some(gix::sec::Trust::Reduced));
        let result = read(&root, head);
        ASSUME_TRUST.set(None);
        match mode.as_str() {
            "refused" => {
                assert!(!out.status.success(), "{out:?}");
                assert!(
                    String::from_utf8_lossy(&out.stderr).contains("dubious ownership"),
                    "{out:?}"
                );
                assert_refused(result, "not owned by the current user");
            }
            "read" => {
                assert!(out.status.success(), "{out:?}");
                assert_eq!(result.unwrap(), String::from_utf8_lossy(&out.stdout).trim());
            }
            other => panic!("unknown mode {other}"),
        }
    }

    /// Rule 8: no configuration file's includes are followed: the user's own `.gitconfig`
    /// including a file sets nothing here, where the CLI reads the included value.
    #[test]
    fn includes_are_not_followed() {
        let top = scratch("user-include");
        repository(&top, "include\n");
        let included = top.join("../included");
        std::fs::write(&included, "[browse]\n\tincluded = yes\n").unwrap();
        let (home, xdg) = home(
            "user-include-home",
            &format!("[include]\n\tpath = {}\n", included.display()),
        );
        run_child(
            "includes_child",
            &[
                ("BROWSE_CHILD_ROOT", &top),
                ("HOME", &home),
                ("XDG_CONFIG_HOME", &xdg),
            ],
            "includes",
        );
        std::fs::remove_file(included).unwrap();
        std::fs::remove_dir_all(home).unwrap();
        std::fs::remove_dir_all(top).unwrap();
    }

    #[test]
    #[ignore = "a child process of includes_are_not_followed"]
    fn includes_child() {
        assert_eq!(std::env::var(CHILD).as_deref(), Ok("includes"));
        let root = child_path("BROWSE_CHILD_ROOT");
        let out = cli(&root, &["config", "browse.included"]);
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "yes");
        let value = read(&root, |r| {
            r.config_snapshot()
                .string("browse.included")
                .map(|v| v.to_string())
        })
        .unwrap();
        assert_eq!(value, None);
    }

    /// Rule 5, mirroring `repository_configured_programs_do_not_run_on_reads`: opening and
    /// reading objects and refs of a repository whose own configuration names an fsmonitor
    /// and hooks runs none.
    #[test]
    fn repository_configured_programs_do_not_run_on_gix_reads() {
        let (base, root, marked) = super::super::tests::hooked_repository("gix-programs");
        super::super::tests::touch_tracked(&root);
        let data = read(&root, |repository| {
            let commit = repository.head_commit().unwrap();
            let tree = commit.tree().unwrap();
            let entry = tree.find_entry("a.txt").unwrap();
            let data = entry.object().unwrap().data.clone();
            let _ = repository.index_or_empty().unwrap();
            data
        })
        .unwrap();
        assert_eq!(data, b"one\n");
        assert!(
            super::super::tests::marks(&marked).is_empty(),
            "{:?}",
            super::super::tests::marks(&marked)
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 6: an alternate outside the repository, or one that is missing, is refused; the
    /// CLI path follows the outside one (the fixture is not vacuous).
    #[test]
    fn object_directories_outside_the_repository_are_refused() {
        let base = scratch("objects");
        let elsewhere = repository(&base.join("elsewhere"), "elsewhere\n");
        let borrower = base.join("borrower");
        repository(&borrower, "borrower\n");
        let alternates = borrower.join(".git/objects/info/alternates");
        std::fs::write(
            &alternates,
            format!("{}\n", base.join("elsewhere/.git/objects").display()),
        )
        .unwrap();
        assert!(cli(&borrower, &["cat-file", "-e", &elsewhere])
            .status
            .success());
        assert_refused(open(&borrower), "alternate is outside");
        std::fs::write(&alternates, format!("{}\n", base.join("missing").display())).unwrap();
        assert_refused(open(&borrower), "cannot be resolved");
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Move `path` to `saved` and put a symbolic link to it in its place.
    fn link_in_place(path: &Path, saved: &Path) {
        std::fs::rename(path, saved).unwrap();
        symlink(saved, path).unwrap();
    }

    /// Rule 6: a symbolic link at the object directory, `pack`, `info`, a two-character folder
    /// (in the repository and in an alternate inside it), or at `index`, `config`,
    /// `config.worktree` or `shallow`, refuses the repository. The CLI reads through them.
    #[test]
    fn symbolic_links_among_the_repository_folders_are_refused() {
        let base = scratch("folders");
        type Plant = fn(&Path, &Path);
        let plants: [(&str, &str, Plant); 9] = [
            ("objects", "among the folders", |g, saved| {
                link_in_place(&g.join("objects"), saved)
            }),
            ("pack", "among the folders", |g, saved| {
                link_in_place(&g.join("objects/pack"), saved)
            }),
            ("info", "among the folders", |g, saved| {
                link_in_place(&g.join("objects/info"), saved)
            }),
            ("fan-out", "among the folders", |g, saved| {
                let fan_out = std::fs::read_dir(g.join("objects"))
                    .unwrap()
                    .map(|e| e.unwrap().path())
                    .find(|p| p.file_name().unwrap().len() == 2)
                    .unwrap();
                link_in_place(&fan_out, saved)
            }),
            ("alternate", "among the folders", |g, saved| {
                let alternate = g.join("alternate/objects");
                std::fs::create_dir_all(alternate.join("info")).unwrap();
                std::fs::create_dir(saved).unwrap();
                symlink(saved, alternate.join("pack")).unwrap();
                std::fs::write(g.join("objects/info/alternates"), "../alternate/objects\n")
                    .unwrap();
            }),
            ("index", "`index` is a symbolic link", |g, saved| {
                link_in_place(&g.join("index"), saved)
            }),
            ("config", "`config` is a symbolic link", |g, saved| {
                link_in_place(&g.join("config"), saved)
            }),
            (
                "config-worktree",
                "`config.worktree` is a symbolic link",
                |g, saved| {
                    std::fs::write(saved, "").unwrap();
                    symlink(saved, g.join("config.worktree")).unwrap();
                },
            ),
            ("shallow", "`shallow` is a symbolic link", |g, saved| {
                std::fs::write(saved, "").unwrap();
                symlink(saved, g.join("shallow")).unwrap();
            }),
        ];
        for (tag, why, plant) in plants {
            let dir = base.join(tag);
            repository(&dir, tag);
            plant(&dir.join(".git"), &base.join(format!("{tag}-saved")));
            assert_refused(open(&dir), why);
            if tag == "objects" {
                assert!(cli(&dir, &["rev-parse", "HEAD^{tree}"]).status.success());
            }
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 7: a linked worktree opens and reads as the CLI reads it; a `.git` file or link
    /// pointing at another repository's git directory is refused, though the CLI follows it,
    /// and so is a `.git` folder that names a common directory of its own.
    #[test]
    fn a_git_file_is_followed_only_to_a_linked_worktree() {
        let base = scratch("gitfile");
        let main = base.join("main");
        repository(&main, "main\n");
        let linked = base.join("linked");
        worktree(&main, &linked);
        std::fs::write(main.join("a.txt"), "main two\n").unwrap();
        git(&main, &["commit", "-q", "-am", "two"]);
        let (id, common) = read(&linked, |r| {
            (head(r), r.common_dir().canonicalize().unwrap())
        })
        .unwrap();
        assert_eq!(id, cli_head(&linked));
        assert_eq!(common, main.join(".git"));

        let pointer = base.join("pointer");
        std::fs::create_dir(&pointer).unwrap();
        std::fs::write(
            pointer.join(".git"),
            format!("gitdir: {}\n", main.join(".git").display()),
        )
        .unwrap();
        assert!(cli(&pointer, &["rev-parse", "HEAD"]).status.success());
        assert_refused(open(&pointer), "points elsewhere");

        let link = base.join("link");
        std::fs::create_dir(&link).unwrap();
        symlink(main.join(".git"), link.join(".git")).unwrap();
        assert!(cli(&link, &["rev-parse", "HEAD"]).status.success());
        assert_refused(open(&link), "`.git` is not a directory");

        let sharing = base.join("sharing");
        repository(&sharing, "sharing\n");
        std::fs::write(
            sharing.join(".git/commondir"),
            format!("{}\n", main.join(".git").display()),
        )
        .unwrap();
        assert_refused(open(&sharing), "names a common directory");
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 7, the linked worktree's links one by one: each broken alone refuses it.
    #[test]
    fn each_linked_worktree_link_is_checked() {
        let base = scratch("links");
        let other = base.join("other");
        repository(&other, "other\n");
        type Break = fn(&Path, &Path, &Path);
        // Each gets (the worktree, its private git directory, another repository).
        let breaks: [(&str, Break); 4] = [
            ("regular-file", |work, _, _| {
                let dot_git = work.join(".git");
                let saved = work.with_extension("gitfile");
                link_in_place(&dot_git, &saved);
            }),
            ("worktrees-name", |work, private, _| {
                let moved = private.parent().unwrap().with_file_name("elsewhere");
                std::fs::create_dir(&moved).unwrap();
                let moved = moved.join(private.file_name().unwrap());
                std::fs::rename(private, &moved).unwrap();
                std::fs::write(work.join(".git"), format!("gitdir: {}\n", moved.display()))
                    .unwrap();
            }),
            ("commondir-back", |_, private, other| {
                std::fs::write(
                    private.join("commondir"),
                    format!("{}\n", other.join(".git").display()),
                )
                .unwrap();
            }),
            ("gitdir-back", |_, private, other| {
                std::fs::write(
                    private.join("gitdir"),
                    format!("{}\n", other.join(".git").display()),
                )
                .unwrap();
            }),
        ];
        for (tag, broken) in breaks {
            let main = base.join(format!("{tag}-main"));
            repository(&main, tag);
            let work = base.join(tag);
            worktree(&main, &work);
            assert!(open(&work).is_ok(), "{tag} before it is broken");
            let private = main.join(".git/worktrees").join(tag);
            broken(&work, &private, &other);
            assert_refused(open(&work), "points elsewhere than a linked worktree");
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    /// What was opened is what was judged: a `.git` folder replaced, after every rule judged
    /// it, by a `.git` file naming another repository's linked worktree is refused.
    #[test]
    fn the_opened_repository_is_the_judged_one() {
        let base = scratch("judged");
        let main = base.join("main");
        repository(&main, "main\n");
        worktree(&main, &base.join("linked"));
        let victim = base.join("victim");
        repository(&victim, "victim\n");
        BEFORE_OPEN.set(Some(|work| {
            let base = work.parent().unwrap();
            std::fs::rename(work.join(".git"), base.join("victim-git")).unwrap();
            std::fs::write(
                work.join(".git"),
                format!(
                    "gitdir: {}\n",
                    base.join("main/.git/worktrees/linked").display()
                ),
            )
            .unwrap();
        }));
        let result = open(&victim);
        BEFORE_OPEN.set(None);
        assert_refused(result, "not the judged one");
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 8: `include.path` and `includeIf` in the repository's own configuration refuse
    /// the repository; the CLI reads the included file.
    #[test]
    fn includes_in_the_repository_configuration_are_refused() {
        let base = scratch("include");
        let included = base.join("included");
        std::fs::write(&included, "[browse]\n\tincluded = yes\n").unwrap();
        for (tag, key) in [
            ("path", "include.path".to_string()),
            ("if", format!("includeIf.gitdir:{}/.path", base.display())),
        ] {
            let dir = base.join(tag);
            repository(&dir, "include\n");
            git(&dir, &["config", &key, included.to_str().unwrap()]);
            let out = cli(&dir, &["config", "browse.included"]);
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "yes", "{tag}");
            assert_refused(open(&dir), "includeIf");
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 9: a symbolic link among the refs (a loose ref, a refs directory, `packed-refs`
    /// or `HEAD`) refuses the repository, in the common directory and in a linked worktree's
    /// private one; the CLI follows a loose-ref link out of the repository.
    #[test]
    fn symbolic_links_among_the_refs_are_refused() {
        let base = scratch("refs");
        let commit = repository(&base.join("source"), "source\n");
        let target = base.join("target");
        std::fs::write(&target, format!("{commit}\n")).unwrap();
        type Plant = fn(&Path, &Path);
        let plants: [(&str, Plant); 4] = [
            ("loose", |git_dir, target| {
                symlink(target, git_dir.join("refs/heads/evil")).unwrap()
            }),
            ("folder", |git_dir, target| {
                let folder = target.with_extension("refs");
                std::fs::create_dir_all(&folder).unwrap();
                symlink(&folder, git_dir.join("refs/tags/linked")).unwrap()
            }),
            ("packed", |git_dir, target| {
                symlink(target, git_dir.join("packed-refs")).unwrap()
            }),
            ("head", |git_dir, _| {
                link_in_place(&git_dir.join("HEAD"), &git_dir.join("HEAD.real"))
            }),
        ];
        for (tag, plant) in plants {
            let dir = base.join(tag);
            repository(&dir, tag);
            plant(&dir.join(".git"), &target);
            assert_refused(open(&dir), "symbolic link");
        }
        let out = cli(&base.join("loose"), &["rev-parse", "refs/heads/evil"]);
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), commit);

        // A linked worktree's private folder: its `HEAD`, then its `index`.
        for name in ["HEAD", "index"] {
            let main = base.join(format!("private-{name}"));
            repository(&main, name);
            let work = base.join(format!("private-{name}-tree"));
            worktree(&main, &work);
            let private = main.join(".git/worktrees").join(work.file_name().unwrap());
            link_in_place(
                &private.join(name),
                &base.join(format!("private-{name}-saved")),
            );
            assert_refused(open(&work), &format!("`{name}` is a symbolic link"));
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 10: replace refs read as the CLI reads them; grafts, which gitoxide does not
    /// read, refuse the repository.
    #[test]
    fn replace_refs_read_as_the_cli_and_grafts_are_refused() {
        let dir = scratch("replace");
        let first = repository(&dir, "first\n");
        std::fs::write(dir.join("a.txt"), "second\n").unwrap();
        git(&dir, &["commit", "-q", "-am", "second"]);
        let second = git(&dir, &["rev-parse", "HEAD"]);
        git(&dir, &["replace", &first, &second]);
        let data = read(&dir, |r| {
            r.find_object(gix::ObjectId::from_hex(first.as_bytes()).unwrap())
                .unwrap()
                .data
                .clone()
        })
        .unwrap();
        let out = cli(&dir, &["cat-file", "commit", &first]);
        assert!(out.status.success());
        assert_eq!(data, out.stdout);

        std::fs::create_dir_all(dir.join(".git/info")).unwrap();
        std::fs::write(dir.join(".git/info/grafts"), format!("{second}\n")).unwrap();
        assert_refused(open(&dir), "grafts");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Rule 11: a `gitoxide` section in the repository's own configuration (`config` or
    /// `config.worktree`) refuses it: an index file, a shallow file, a refs namespace and a
    /// replace-ref base.
    #[test]
    fn gitoxide_sections_in_the_repository_configuration_are_refused() {
        let base = scratch("gitoxide");
        let other = base.join("other");
        repository(&other, "other\n");
        let index = other.join(".git/index");
        let shallow = other.join(".git/shallow");
        std::fs::write(&shallow, "").unwrap();
        for (tag, key, value, worktree_config) in [
            (
                "index",
                "gitoxide.core.indexFile",
                index.to_str().unwrap(),
                false,
            ),
            (
                "shallow",
                "gitoxide.core.shallowFile",
                shallow.to_str().unwrap(),
                false,
            ),
            (
                "namespace",
                "gitoxide.core.refsNamespace",
                "elsewhere",
                false,
            ),
            (
                "replace",
                "gitoxide.objects.replaceRefBase",
                "refs/elsewhere/",
                false,
            ),
            (
                "worktree",
                "gitoxide.core.indexFile",
                index.to_str().unwrap(),
                true,
            ),
        ] {
            let dir = base.join(tag);
            repository(&dir, tag);
            if worktree_config {
                git(&dir, &["config", "extensions.worktreeConfig", "true"]);
                assert!(open(&dir).is_ok(), "{tag}: worktreeConfig alone is read");
                git(&dir, &["config", "--worktree", key, value]);
            } else {
                git(&dir, &["config", key, value]);
            }
            assert_refused(open(&dir), "`gitoxide` section");
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 12: an `extensions.*` key outside the known list, or a `refStorage` other than
    /// `files`, refuses the repository; a known one is read.
    #[test]
    fn formats_gitoxide_cannot_read_as_git_does_are_refused() {
        let base = scratch("formats");
        for (tag, key, value, why) in [
            (
                "partial",
                "extensions.partialClone",
                "origin",
                Some("extensions.partialclone"),
            ),
            (
                "unknown",
                "extensions.browseUnknown",
                "true",
                Some("extensions.browseunknown"),
            ),
            (
                "reftable",
                "extensions.refStorage",
                "reftable",
                Some("refStorage"),
            ),
            ("files", "extensions.refStorage", "files", None),
            ("worktree", "extensions.worktreeConfig", "true", None),
        ] {
            let dir = base.join(tag);
            let commit = repository(&dir, tag);
            git(&dir, &["config", key, value]);
            match why {
                Some(why) => assert_refused(open(&dir), why),
                None => assert_eq!(read(&dir, head).unwrap(), commit, "{tag}"),
            }
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    /// The crate's one opener: no other source file opens or discovers a repository, or
    /// reaches another repository through the one it is lent.
    #[test]
    fn only_this_module_opens_a_repository() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/checkout/gix_repo.rs");
        let openers = [
            "gix::open",
            "gix::discover",
            "gix::init",
            "ThreadSafeRepository",
            "open_opts",
            "upwards_opts",
            ".submodules(",
            ".worktrees(",
            "main_repo(",
            "into_repo",
        ];
        let mut stack = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut offenders = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && path != here {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for opener in openers {
                        if text.contains(opener) {
                            offenders.push(format!("{}: {opener}", path.display()));
                        }
                    }
                }
            }
        }
        assert!(offenders.is_empty(), "{offenders:?}");
    }

    /// What opening costs with 10,000 loose refs, against one `git rev-parse HEAD` through
    /// the CLI path. A measurement, not a check: `cargo test --features gix-reads --
    /// --ignored opening_cost --nocapture`.
    #[test]
    #[ignore = "a measurement, run by hand"]
    #[allow(clippy::disallowed_methods)] // ambient: time: a hand-run measurement, never on wasm
    fn opening_cost_with_many_loose_refs() {
        let dir = scratch("cost");
        let commit = repository(&dir, "cost\n");
        let mut stdin = String::new();
        for i in 0..10_000 {
            stdin.push_str(&format!("create refs/heads/b{i} {commit}\n"));
        }
        let mut child = Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["update-ref", "--stdin"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(child.stdin.as_mut().unwrap(), stdin.as_bytes()).unwrap();
        assert!(child.wait().unwrap().success());
        let rounds = 20;
        let started = std::time::Instant::now();
        for _ in 0..rounds {
            assert_eq!(read(&dir, head).unwrap(), commit);
        }
        let gix = started.elapsed() / rounds;
        let started = std::time::Instant::now();
        for _ in 0..rounds {
            assert_eq!(cli_head(&dir), commit);
        }
        let git = started.elapsed() / rounds;
        println!(
            "10,000 loose refs: open and read HEAD in-process {gix:?}, one git process {git:?}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
