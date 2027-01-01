//! Porcelain-v1 parity experiments; these adapters are test code, not browse's status implementation.
#![cfg(feature = "gix-spike")]

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "browse-gix-parity-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        git(&path, &["init", "-q"]);
        git(&path, &["config", "user.name", "Test"]);
        git(&path, &["config", "user.email", "test@example.invalid"]);
        Self(path)
    }
    fn write(&self, name: &str, contents: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    fn commit(&self) {
        git(&self.0, &["add", "."]);
        git(&self.0, &["commit", "-qm", "fixture"]);
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn git(root: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Record {
    xy: [u8; 2],
    path: Vec<u8>,
    source: Option<Vec<u8>>,
}

fn porcelain(bytes: &[u8]) -> Vec<Record> {
    if bytes.is_empty() {
        return Vec::new();
    }
    assert_eq!(bytes.last(), Some(&0));
    let mut fields = bytes[..bytes.len() - 1].split(|b| *b == 0);
    let mut records = Vec::new();
    while let Some(field) = fields.next() {
        assert!(
            field.len() >= 4 && field[2] == b' ',
            "bad porcelain field: {field:?}"
        );
        let xy = [field[0], field[1]];
        let source = if xy.iter().any(|c| *c == b'R' || *c == b'C') {
            Some(fields.next().expect("rename source").to_vec())
        } else {
            None
        };
        records.push(Record {
            xy,
            path: field[3..].to_vec(),
            source,
        });
    }
    records.sort();
    records
}

fn gix_records(root: &Path, pathspec: Option<&str>) -> Vec<Record> {
    use gix::{
        diff::index::Change,
        status::{
            index_worktree::{iter::Summary, Item as WorkItem},
            Item,
        },
    };
    let repo = gix::open(root).unwrap();
    let patterns = pathspec.into_iter().map(Into::into);
    let iter = repo
        .status(gix::progress::Discard)
        .unwrap()
        .untracked_files(gix::status::UntrackedFiles::Collapsed)
        .into_iter(patterns)
        .unwrap();
    let mut records: BTreeMap<Vec<u8>, Record> = BTreeMap::new();
    for item in iter {
        match item.unwrap() {
            Item::TreeIndex(change) => {
                let (path, x, source) = match change {
                    Change::Addition { location, .. } => {
                        (location.into_owned().to_vec(), b'A', None)
                    }
                    Change::Deletion { location, .. } => {
                        (location.into_owned().to_vec(), b'D', None)
                    }
                    Change::Modification {
                        location,
                        previous_entry_mode,
                        entry_mode,
                        ..
                    } => (
                        location.into_owned().to_vec(),
                        if previous_entry_mode.to_tree_entry_mode().unwrap().kind()
                            == entry_mode.to_tree_entry_mode().unwrap().kind()
                        {
                            b'M'
                        } else {
                            b'T'
                        },
                        None,
                    ),
                    Change::Rewrite {
                        location,
                        source_location,
                        copy,
                        ..
                    } => (
                        location.into_owned().to_vec(),
                        if copy { b'C' } else { b'R' },
                        Some(source_location.into_owned().to_vec()),
                    ),
                };
                let record = records.entry(path.clone()).or_insert(Record {
                    xy: [b' ', b' '],
                    path,
                    source: None,
                });
                record.xy[0] = x;
                record.source = source;
            }
            Item::IndexWorktree(change) => {
                let Some(summary) = change.summary() else {
                    continue;
                };
                let mut path = change.rela_path().to_vec();
                let y = match summary {
                    Summary::Removed => b'D',
                    Summary::Modified => b'M',
                    Summary::TypeChange => b'T',
                    Summary::Added => b'?',
                    other => panic!("unsupported worktree status {other:?}"),
                };
                if let WorkItem::DirectoryContents { entry, .. } = &change {
                    if entry.disk_kind == Some(gix::dir::entry::Kind::Directory) {
                        path.push(b'/');
                    }
                }
                let record = records.entry(path.clone()).or_insert(Record {
                    xy: [b' ', b' '],
                    path,
                    source: None,
                });
                if y == b'?' {
                    record.xy = [b'?', b'?'];
                } else {
                    record.xy[1] = y;
                }
            }
        }
    }
    let mut records: Vec<_> = records.into_values().collect();
    records.sort();
    records
}

fn compare(fixture: &str, root: &Path, browse_root: &str, expected: &[u8]) {
    let actual = git(
        &root.join(browse_root),
        &["status", "--porcelain", "-z", "--", "."],
    );
    assert_eq!(
        actual, expected,
        "{fixture}: fixture must exercise the intended Git records"
    );
    let cli = porcelain(&actual);
    let gix = gix_records(
        root,
        if browse_root == "." {
            None
        } else {
            Some(browse_root)
        },
    );
    assert_eq!(cli, gix, "{fixture}: full porcelain records differ");
}

#[test]
fn staged_and_unstaged_renames() {
    let f = Fixture::new();
    f.write("old name", "rename contents\n");
    f.write("unstaged", "other contents\n");
    f.commit();
    git(&f.0, &["mv", "old name", "new name"]);
    fs::rename(f.0.join("unstaged"), f.0.join("untracked name")).unwrap();
    f.write("new name", "changed after staging\n");
    compare(
        "renames",
        &f.0,
        ".",
        b"RM new name\0old name\0 D unstaged\0?? untracked name\0",
    );
}

#[test]
fn ignored_files() {
    let f = Fixture::new();
    f.write(".gitignore", "*.ignored\nignored-dir/\n");
    f.write("tracked.ignored", "tracked\n");
    git(&f.0, &["add", "-f", "tracked.ignored"]);
    f.commit();
    f.write("tracked.ignored", "modified\n");
    f.write("secret.ignored", "ignored\n");
    f.write("ignored-dir/a", "ignored\n");
    f.write("visible", "untracked\n");
    compare(
        "ignored files",
        &f.0,
        ".",
        b" M tracked.ignored\0?? visible\0",
    );
}

#[test]
fn sparse_checkout() {
    let f = Fixture::new();
    f.write("included/a", "a\n");
    f.write("excluded/b", "b\n");
    f.commit();
    git(&f.0, &["sparse-checkout", "init", "--cone"]);
    git(&f.0, &["sparse-checkout", "set", "included"]);
    assert!(!f.0.join("excluded/b").exists());
    f.write("included/a", "modified\n");
    f.write("included/new", "untracked\n");
    compare(
        "sparse checkout",
        &f.0,
        ".",
        b" M included/a\0?? included/new\0",
    );
}

#[test]
fn below_worktree_root() {
    let f = Fixture::new();
    f.write("inside/tracked", "old\n");
    f.write("outside", "old\n");
    f.commit();
    f.write("inside/tracked", "modified\n");
    f.write("inside/new", "untracked\n");
    f.write("outside", "modified\n");
    compare(
        "browse root below worktree",
        &f.0,
        "inside",
        b" M inside/tracked\0?? inside/new\0",
    );
}

#[test]
fn dirty_and_advanced_submodule() {
    let sub = Fixture::new();
    sub.write("tracked", "old\n");
    sub.commit();
    let f = Fixture::new();
    let sub_path = sub.0.to_str().unwrap();
    git(
        &f.0,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            sub_path,
            "sub",
        ],
    );
    f.commit();
    f.write("sub/tracked", "dirty\n");
    compare("dirty submodule", &f.0, ".", b" M sub\0");
    git(&f.0.join("sub"), &["config", "user.name", "Test"]);
    git(
        &f.0.join("sub"),
        &["config", "user.email", "test@example.invalid"],
    );
    git(&f.0.join("sub"), &["add", "tracked"]);
    git(&f.0.join("sub"), &["commit", "-qm", "advance"]);
    compare("advanced submodule", &f.0, ".", b" M sub\0");
}
