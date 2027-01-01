//! Opening a repository in-process for a browse root (ledger #4263), behind the opt-in
//! `gix-reads` feature.
//!
//! [`Jailed::gix_repository`] is the ONE function in this crate that opens a repository through
//! gitoxide: no other code calls `gix::open`, `gix::discover` or `ThreadSafeRepository`, and
//! `only_this_module_opens_a_repository` below holds the crate to that. It is no weaker than
//! the hardened CLI path ([`super::harden_git`]); where gitoxide cannot do what the CLI does,
//! or where following the repository would read outside it, the repository is REFUSED rather
//! than read. Each rule, what the CLI path does, what this path does and the test that holds it
//! is in `docs/research/gix-reads.md`, "Opening a repository for a browse root":
//!
//! 1. Discovery starts at the jailed directory, pinned: the name must still lead to the
//!    directory the jail opened, before discovery and after opening. It walks upward, never
//!    across a filesystem, with no ceiling taken from the environment.
//! 2. A discovered bare repository is refused (`safe.bareRepository=explicit`), and so is a
//!    repository whose configuration turns it bare or moves its work tree (`core.worktree`).
//! 3. No `GIT_*` variable is read: not `GIT_DIR` or its siblings, not the ceiling or
//!    filesystem switches, not `GIT_CONFIG_*`, not the object-store variables. `HOME` and
//!    `XDG_CONFIG_HOME` are read, to find the user's configuration, as the CLI does.
//! 4. A repository not owned by the current user is refused unless a protected
//!    `safe.directory` (system or global configuration) names it, as the CLI refuses one.
//! 5. The CLI path's command-scope configuration (`core.fsmonitor=false`,
//!    `core.hooksPath=/dev/null`, `safe.bareRepository=explicit`) is applied here too, though
//!    gitoxide starts no program on a read.
//! 6. The object directory and every alternate must resolve inside the repository's common
//!    directory.
//! 7. A `.git` file is followed only to a linked worktree whose private git directory links
//!    back to it; a `.git` symbolic link and every other `.git` file are refused.
//! 8. `include` and `includeIf` sections in the repository's own configuration are refused,
//!    and no configuration file's includes are followed.
//! 9. A symbolic link at `HEAD`, `packed-refs` or anywhere under `refs/` is refused.
//! 10. Replace refs read as the CLI reads them; a repository with `info/grafts`, which
//!     gitoxide does not read, is refused.

use std::fmt::Display;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use gix::sec::Permission;
use ikigai_core::{Error, Result};

use super::{Jailed, PROTECTED_CONFIG};

#[cfg(test)]
thread_local! {
    /// Test seam for rule 4: the trust gitoxide would derive from a repository owned by
    /// another user, which a test cannot create without root. Set, it replaces only the
    /// initial ownership check; `safe.directory` is still judged by gitoxide as in production.
    static ASSUME_TRUST: std::cell::Cell<Option<gix::sec::Trust>> =
        const { std::cell::Cell::new(None) };
}

/// A refusal under one of the rules above: the repository exists, and browse will not read it.
fn refused(start: &Path, why: impl Display) -> Error {
    Error::Endpoint(format!(
        "browse: the git repository for `{}` is refused: {why}",
        start.display()
    ))
}

fn canonical(start: &Path, path: &Path, what: &str) -> Result<PathBuf> {
    path.canonicalize()
        .map_err(|e| refused(start, format!("{what} cannot be resolved: {e}")))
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

// ambient: fs: gitoxide reads the repository that encloses a Jailed directory, opened only under the rules above
#[allow(clippy::disallowed_methods)]
impl Jailed {
    /// Open the repository this jailed directory is in, in-process, under the rules in the
    /// module documentation. A directory in no repository is `NotFound`; a repository a rule
    /// refuses is `Endpoint`, naming the rule.
    pub(crate) fn gix_repository(&self) -> Result<gix::Repository> {
        let start = self.path.as_path();
        self.still_pinned()?;

        // Rules 1 and 3: discovery from the pinned directory, upward, on one filesystem, with
        // no ceiling and no variable taken from the environment (`upwards_opts`, never the
        // `_with_environment_overrides` entry points).
        let discovery = gix::discover::upwards::Options {
            ceiling_dirs: Vec::new(),
            match_ceiling_dir_or_error: false,
            cross_fs: false,
            dot_git_only: false,
            current_dir: Some(start),
            ..Default::default()
        };
        let (found, _) = gix::discover::upwards_opts(start, discovery).map_err(|e| {
            Error::NotFound(format!(
                "browse: `{}` is not in a git repository: {e}",
                start.display()
            ))
        })?;
        let (work, git_dir, common) = match found {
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
                let is_dir =
                    std::fs::symlink_metadata(&dot_git).is_ok_and(|meta| meta.file_type().is_dir());
                if !is_dir {
                    return Err(refused(start, "`.git` is not a directory"));
                }
                // A git directory with a `commondir` of its own shares another repository's
                // objects and refs: only a linked worktree's private directory may.
                if std::fs::symlink_metadata(dot_git.join("commondir")).is_ok() {
                    return Err(refused(
                        start,
                        "the git directory names a common directory but is no linked worktree",
                    ));
                }
                let git_dir = canonical(start, &dot_git, "the git directory")?;
                (work, git_dir.clone(), git_dir)
            }
            gix::discover::repository::Path::LinkedWorkTree { work_dir, git_dir } => {
                let work = canonical(start, &work_dir, "the work tree")?;
                let (git_dir, common) = linked_worktree(start, &work, &git_dir)?;
                (work, git_dir, common)
            }
        };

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
        if let Some(trust) = ASSUME_TRUST.get() {
            options = options.with(trust);
        }
        #[cfg(not(test))]
        let _ = &mut options;
        let repository = gix::ThreadSafeRepository::open_opts(&work, options)
            .map_err(|e| refused(start, e))?
            .to_thread_local();

        // What was opened is what was judged: configuration may not make it bare or move
        // its work tree (rule 2), nor move its git or common directory.
        if repository.is_bare() {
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
        // Rule 8: includes are never followed (`permissions`), and a repository whose own
        // configuration asks for one is refused, since the CLI would read it.
        let includes = {
            let snapshot = repository.config_snapshot();
            let found = snapshot.plumbing().sections().any(|section| {
                matches!(
                    section.meta().source,
                    gix::config::Source::Local | gix::config::Source::Worktree
                ) && {
                    let name = section.header().name();
                    name.eq_ignore_ascii_case(b"include") || name.eq_ignore_ascii_case(b"includeIf")
                }
            });
            found
        };
        if includes {
            return Err(refused(
                start,
                "its configuration has an `include` or `includeIf` section",
            ));
        }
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

/// Rule 7: a `.git` file is followed only to a linked worktree: its target is
/// `<common>/worktrees/<name>`, whose `commondir` names `<common>` and whose `gitdir` names
/// this `.git` file back. Returns the canonical private git directory and common directory.
fn linked_worktree(start: &Path, work: &Path, git_dir: &Path) -> Result<(PathBuf, PathBuf)> {
    let elsewhere = || refused(start, "`.git` points elsewhere than a linked worktree");
    let dot_git = work.join(".git");
    if !std::fs::symlink_metadata(&dot_git).is_ok_and(|meta| meta.file_type().is_file()) {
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
    if linked("commondir").as_deref() != Some(common.as_path())
        || linked("gitdir") != dot_git.canonicalize().ok()
    {
        return Err(elsewhere());
    }
    Ok((git_dir, common))
}

/// Rules 6, 9 and 10, judged on disk before the repository is opened.
fn confine(start: &Path, git_dir: &Path, common: &Path) -> Result<()> {
    // Rule 6: the object directory, and every alternate it names (recursively), inside the
    // common directory.
    let objects = common.join("objects");
    if !canonical(start, &objects, "the object directory")?.starts_with(common) {
        return Err(refused(
            start,
            "the object directory is outside the repository",
        ));
    }
    let alternates = gix::odb::alternate::resolve(objects, common)
        .map_err(|e| refused(start, format!("its alternates cannot be read: {e}")))?;
    for alternate in alternates {
        if !canonical(start, &alternate, "an alternate")?.starts_with(common) {
            return Err(refused(start, "an alternate is outside the repository"));
        }
    }
    // Rule 10: gitoxide does not read grafts, so a repository that has them would answer
    // differently from the CLI.
    for dir in [common, git_dir] {
        if std::fs::symlink_metadata(dir.join("info/grafts")).is_ok() {
            return Err(refused(start, "it has grafts (info/grafts)"));
        }
    }
    // Rule 9: no symbolic link among the refs, which git and gitoxide would follow anywhere.
    for dir in [common, git_dir] {
        for name in ["HEAD", "packed-refs"] {
            if std::fs::symlink_metadata(dir.join(name)).is_ok_and(|meta| meta.is_symlink()) {
                return Err(refused(start, format!("`{name}` is a symbolic link")));
            }
        }
        if refs_have_a_link(&dir.join("refs"))
            .map_err(|e| refused(start, format!("its refs cannot be read: {e}")))?
        {
            return Err(refused(start, "a symbolic link is among its refs"));
        }
    }
    Ok(())
}

/// Whether `dir` is, or holds anywhere below it, a symbolic link. A missing `refs` (a linked
/// worktree's private directory usually has none) holds none.
fn refs_have_a_link(dir: &Path) -> std::io::Result<bool> {
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if meta.is_symlink() {
        return Ok(true);
    }
    if meta.is_dir() {
        for entry in std::fs::read_dir(dir)? {
            if refs_have_a_link(&entry?.path())? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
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

    fn open(dir: &Path) -> Result<gix::Repository> {
        Jailed::root(dir).unwrap().gix_repository()
    }

    fn head(repository: &gix::Repository) -> String {
        repository.head_id().unwrap().to_string()
    }

    /// The hardened CLI path's answer for `args`, run where browse runs it.
    fn cli(dir: &Path, args: &[&str]) -> std::process::Output {
        Jailed::root(dir).unwrap().git(args).unwrap()
    }

    #[track_caller]
    fn assert_refused(result: Result<gix::Repository>, why: &str) {
        match result {
            Err(Error::Endpoint(message)) => {
                assert!(
                    message.contains(why),
                    "refused for another reason: {message}"
                )
            }
            Err(other) => panic!("expected a refusal ({why}), got {other:?}"),
            Ok(repository) => panic!(
                "expected a refusal ({why}), opened {}",
                repository.git_dir().display()
            ),
        }
    }

    /// Rule 1, mirroring `git_runs_in_the_jailed_root`: discovery starts at the root and walks
    /// up to the work tree's top as the CLI does, and a root in no repository is not found.
    #[test]
    fn discovery_starts_at_the_root_and_walks_up_like_the_cli() {
        let top = scratch("walk");
        let commit = repository(&top, "top\n");
        std::fs::create_dir(top.join("pub")).unwrap();
        let repository = open(&top.join("pub")).unwrap();
        assert_eq!(repository.workdir().unwrap().canonicalize().unwrap(), top);
        assert_eq!(head(&repository), commit);
        let out = cli(&top.join("pub"), &["rev-parse", "HEAD"]);
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), commit);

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
        std::os::unix::fs::symlink(&outside, &root).unwrap();
        assert_refused(top.gix_repository(), "replaced");
        assert!(!top
            .git(&["rev-parse", "--is-inside-work-tree"])
            .unwrap()
            .status
            .success());
        std::fs::remove_dir_all(base).unwrap();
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

    /// Set by the parent of a child-process test: which check the child runs, and its paths.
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
            "child {test}: {stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn child_path(name: &str) -> PathBuf {
        PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is unset")))
    }

    /// Rule 3, mirroring `tests/host_env.rs`: a host started with every repository-selecting
    /// variable pointing at another repository, a ceiling above the root, inherited
    /// command-scope configuration and the object-store switches still opens the root's own
    /// repository and reads it as it is.
    #[test]
    fn the_inherited_git_environment_is_ignored() {
        let base = scratch("env");
        let (top, outside) = (base.join("top"), base.join("outside"));
        let commit = repository(&top, "inside\n");
        std::fs::create_dir(top.join("pub")).unwrap();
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
                ("BROWSE_CHILD_ROOT", &top.join("pub")),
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
                ("GIT_CEILING_DIRECTORIES", &top),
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
        let repository = open(&root).unwrap();
        let top = root.parent().unwrap();
        assert_eq!(repository.workdir().unwrap().canonicalize().unwrap(), top);
        assert_eq!(head(&repository), second);
        // The replaced commit reads as its replacement, as `git cat-file` reads it.
        let id = gix::ObjectId::from_hex(first.as_bytes()).unwrap();
        let object = repository.find_object(id).unwrap();
        let replacement = repository
            .find_object(gix::ObjectId::from_hex(second.as_bytes()).unwrap())
            .unwrap();
        assert_eq!(object.data, replacement.data);
    }

    /// Rule 4: a repository owned by another user is refused, as the CLI refuses it ("dubious
    /// ownership"), unless a protected `safe.directory` names it; then both read it.
    /// Ownership is simulated on both paths, since a test cannot chown without root: the CLI
    /// through git's own `GIT_TEST_ASSUME_DIFFERENT_OWNER`, gitoxide through [`ASSUME_TRUST`].
    #[test]
    fn foreign_ownership_is_refused_unless_safe_directory_names_it() {
        let top = scratch("owner");
        repository(&top, "owned\n");
        ASSUME_TRUST.set(Some(gix::sec::Trust::Reduced));
        let result = open(&top);
        ASSUME_TRUST.set(None);
        assert_refused(result, "not owned by the current user");
        let mut command = Jailed::root(&top).unwrap().git_command().unwrap();
        let out = command
            .args(["rev-parse", "HEAD"])
            .env("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")
            .output()
            .unwrap();
        assert!(!out.status.success(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("dubious ownership"),
            "{out:?}"
        );

        // The same repository, named by the user's own `safe.directory`.
        let home = scratch("owner-home");
        std::fs::write(
            home.join(".gitconfig"),
            format!("[safe]\n\tdirectory = {}\n", top.display()),
        )
        .unwrap();
        let empty = scratch("owner-xdg");
        run_child(
            "safe_directory_child",
            &[
                ("BROWSE_CHILD_ROOT", &top),
                ("HOME", &home),
                ("XDG_CONFIG_HOME", &empty),
            ],
            "safe-directory",
        );
        std::fs::remove_dir_all(top).unwrap();
        std::fs::remove_dir_all(home).unwrap();
        std::fs::remove_dir_all(empty).unwrap();
    }

    #[test]
    #[ignore = "a child process of foreign_ownership_is_refused_unless_safe_directory_names_it"]
    fn safe_directory_child() {
        assert_eq!(std::env::var(CHILD).as_deref(), Ok("safe-directory"));
        let root = child_path("BROWSE_CHILD_ROOT");
        let mut command = Jailed::root(&root).unwrap().git_command().unwrap();
        let out = command
            .args(["rev-parse", "HEAD"])
            .env("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        ASSUME_TRUST.set(Some(gix::sec::Trust::Reduced));
        let repository = open(&root).unwrap();
        assert_eq!(
            head(&repository),
            String::from_utf8_lossy(&out.stdout).trim()
        );
    }

    /// Rule 5, mirroring `repository_configured_programs_do_not_run_on_reads`: opening and
    /// reading a repository whose own configuration names an fsmonitor and hooks runs none.
    #[test]
    fn repository_configured_programs_do_not_run_on_gix_reads() {
        let (base, root, marked) = super::super::tests::hooked_repository("gix-programs");
        super::super::tests::touch_tracked(&root);
        let repository = open(&root).unwrap();
        let commit = repository.head_commit().unwrap();
        let tree = commit.tree().unwrap();
        let entry = tree.find_entry("a.txt").unwrap();
        assert_eq!(entry.object().unwrap().data, b"one\n");
        let _ = repository.index_or_empty().unwrap();
        assert!(
            super::super::tests::marks(&marked).is_empty(),
            "{:?}",
            super::super::tests::marks(&marked)
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 6: an alternate, or an object directory linked, outside the repository is refused;
    /// the CLI path follows both (the fixture is not vacuous).
    #[test]
    fn object_directories_outside_the_repository_are_refused() {
        let base = scratch("objects");
        let elsewhere = repository(&base.join("elsewhere"), "elsewhere\n");
        let borrower = base.join("borrower");
        repository(&borrower, "borrower\n");
        std::fs::write(
            borrower.join(".git/objects/info/alternates"),
            format!("{}\n", base.join("elsewhere/.git/objects").display()),
        )
        .unwrap();
        assert!(cli(&borrower, &["cat-file", "-e", &elsewhere])
            .status
            .success());
        assert_refused(open(&borrower), "alternate is outside");

        let linked = base.join("linked");
        repository(&linked, "linked\n");
        std::fs::rename(linked.join(".git/objects"), base.join("moved-objects")).unwrap();
        std::os::unix::fs::symlink(base.join("moved-objects"), linked.join(".git/objects"))
            .unwrap();
        assert!(cli(&linked, &["rev-parse", "HEAD^{tree}"]).status.success());
        assert_refused(open(&linked), "object directory is outside");
        std::fs::remove_dir_all(base).unwrap();
    }

    /// Rule 7: a linked worktree opens and reads as the CLI reads it; a `.git` file or link
    /// pointing at another repository's git directory is refused, though the CLI follows it.
    #[test]
    fn a_git_file_is_followed_only_to_a_linked_worktree() {
        let base = scratch("gitfile");
        let main = base.join("main");
        repository(&main, "main\n");
        git(&main, &["branch", "side"]);
        std::fs::write(main.join("a.txt"), "main two\n").unwrap();
        git(&main, &["commit", "-q", "-am", "two"]);
        let worktree = base.join("worktree");
        git(
            &main,
            &["worktree", "add", "-q", worktree.to_str().unwrap(), "side"],
        );
        let repository = open(&worktree).unwrap();
        let out = cli(&worktree, &["rev-parse", "HEAD"]);
        assert_eq!(
            head(&repository),
            String::from_utf8_lossy(&out.stdout).trim()
        );
        assert_eq!(
            repository.common_dir().canonicalize().unwrap(),
            main.join(".git")
        );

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
        std::os::unix::fs::symlink(main.join(".git"), link.join(".git")).unwrap();
        assert!(cli(&link, &["rev-parse", "HEAD"]).status.success());
        assert_refused(open(&link), "`.git` is not a directory");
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
    /// or `HEAD`) refuses the repository; the CLI follows a loose-ref link out of the repository.
    #[test]
    fn symbolic_links_among_the_refs_are_refused() {
        let base = scratch("refs");
        let commit = repository(&base.join("source"), "source\n");
        let target = base.join("target");
        std::fs::write(&target, format!("{commit}\n")).unwrap();
        type Plant = fn(&Path, &Path);
        let plants: [(&str, Plant); 4] = [
            ("loose", |git_dir, target| {
                std::os::unix::fs::symlink(target, git_dir.join("refs/heads/evil")).unwrap()
            }),
            ("folder", |git_dir, target| {
                let folder = target.with_extension("refs");
                std::fs::create_dir_all(&folder).unwrap();
                std::os::unix::fs::symlink(&folder, git_dir.join("refs/tags/linked")).unwrap()
            }),
            ("packed", |git_dir, target| {
                std::os::unix::fs::symlink(target, git_dir.join("packed-refs")).unwrap()
            }),
            ("head", |git_dir, _| {
                let head = git_dir.join("HEAD");
                std::fs::rename(&head, git_dir.join("HEAD.real")).unwrap();
                std::os::unix::fs::symlink(git_dir.join("HEAD.real"), head).unwrap()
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
        let repository = open(&dir).unwrap();
        let object = repository
            .find_object(gix::ObjectId::from_hex(first.as_bytes()).unwrap())
            .unwrap();
        let out = cli(&dir, &["cat-file", "commit", &first]);
        assert!(out.status.success());
        assert_eq!(object.data, out.stdout);

        std::fs::create_dir_all(dir.join(".git/info")).unwrap();
        std::fs::write(dir.join(".git/info/grafts"), format!("{second}\n")).unwrap();
        assert_refused(open(&dir), "grafts");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The crate's one opener: no other source file opens or discovers a repository.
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
}
