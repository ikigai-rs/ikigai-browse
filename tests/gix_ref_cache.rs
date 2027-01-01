//! Ref-scoped golden threads for the gitoxide spike (ledger #4259).
#![cfg(feature = "gix-spike")]

use futures::executor::block_on;
use ikigai_core::{
    AsyncFnEndpoint, Capability, EndpointSpace, Exact, Expiry, FnEndpoint, Iri, Kernel, ReprType,
    Representation, Request, Verb,
};
use notify::{RecursiveMode, Watcher};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const MAIN: &str = "refs/heads/main";
const TOPIC: &str = "refs/heads/topic";
const REFS: [&str; 2] = [MAIN, TOPIC];
const HEADS: [&str; 2] = ["urn:test:main-head", "urn:test:linked-head"];
const VIEW: &str = "urn:test:view";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.org"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn tip(repo: &gix::Repository, name: &str) -> String {
    repo.try_find_reference(name)
        .unwrap()
        .map(|r| r.id().to_string())
        .unwrap_or_default()
}

fn text(value: String) -> Representation {
    Representation::new(ReprType::new("text/plain"), value.into_bytes()).cacheable()
}

fn read(kernel: &Kernel, name: &str) -> String {
    let request = Request::new(Verb::Source, Iri::parse(name).unwrap());
    let answer = block_on(kernel.issue(request, &Capability::root())).unwrap();
    assert_eq!(answer.expiry, Expiry::Never);
    String::from_utf8(answer.bytes.to_vec()).unwrap()
}

// Counter order throughout: blob, main, topic, main HEAD, linked HEAD, view.
type Calls = Arc<[AtomicUsize; 6]>;

fn readers(root: &Path, linked: &Path, blob: &str, oid: &str, calls: &Calls) -> Kernel {
    let id = gix::ObjectId::from_hex(oid.as_bytes()).unwrap();

    let count = calls.clone();
    let dir = root.to_owned();
    let mut space = EndpointSpace::new().bind(
        Exact::new(blob),
        FnEndpoint::new("blob", move |_| {
            count[0].fetch_add(1, Ordering::Relaxed);
            let repo = gix::open(&dir).unwrap();
            let object = repo.find_blob(id).unwrap();
            Ok(text(String::from_utf8(object.data.clone()).unwrap()))
        }),
    );
    for (i, name) in REFS.into_iter().enumerate() {
        let count = calls.clone();
        let dir = root.to_owned();
        space = space.bind(
            Exact::new(format!("urn:test:{name}")),
            FnEndpoint::new("branch", move |_| {
                count[i + 1].fetch_add(1, Ordering::Relaxed);
                Ok(text(tip(&gix::open(&dir).unwrap(), name)).depends_on(name))
            }),
        );
    }
    for (i, dir) in [root.to_owned(), linked.to_owned()].into_iter().enumerate() {
        let count = calls.clone();
        space = space.bind(
            Exact::new(HEADS[i]),
            FnEndpoint::new("head", move |_| {
                count[i + 3].fetch_add(1, Ordering::Relaxed);
                let repo = gix::open(&dir).unwrap();
                let mut answer = text(repo.head_id().unwrap().to_string()).depends_on(HEADS[i]);
                if let Some(name) = repo.head_name().unwrap() {
                    answer = answer.depends_on(name.to_string());
                }
                Ok(answer)
            }),
        );
    }
    // Only nested reads can supply the view's dependencies.
    let count = calls.clone();
    let blob_iri = Iri::parse(blob).unwrap();
    space = space.bind(
        Exact::new(VIEW),
        AsyncFnEndpoint::new("view", move |inv| {
            count[5].fetch_add(1, Ordering::Relaxed);
            let blob_iri = blob_iri.clone();
            Box::pin(async move {
                let branch = inv
                    .source(&Iri::parse(format!("urn:test:{TOPIC}")).unwrap())
                    .await?;
                let data = inv.source(&blob_iri).await?;
                Ok(text(format!(
                    "{}:{}",
                    std::str::from_utf8(&branch.bytes).unwrap(),
                    std::str::from_utf8(&data.bytes).unwrap()
                )))
            })
        }),
    );
    Kernel::new(Arc::new(space))
}

fn watch<'a>(kernel: &'a Kernel, common: &'a Path, linked_head: &Path) -> impl FnMut(PathBuf) + 'a {
    let (send, recv) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(send).unwrap();
    watcher.watch(common, RecursiveMode::Recursive).unwrap();
    let head_files = [common.join("HEAD"), linked_head.to_owned()];
    let mut targets = head_files.each_ref().map(|path| fs::read(path).unwrap());
    let repo = gix::open(common).unwrap();
    let mut tips = REFS.map(|name| tip(&repo, name));
    // Git replaces files by rename. Watch their parent tree, including the
    // linked worktree's private git directory. Process real events until the
    // expected path arrives, with no sleeps or manual cuts from the test.
    move |expected: PathBuf| {
        let _keep_alive = &watcher;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let event = recv
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|_| panic!("no event for {expected:?}"))
                .unwrap();
            if event.kind.is_access() {
                continue;
            }
            for path in &event.paths {
                // A packed file can hold both branches. Recheck the effective
                // value (a loose ref shadows its packed entry) before cutting.
                for (i, name) in REFS.into_iter().enumerate() {
                    if path == &common.join(name) || path == &common.join("packed-refs") {
                        let new = tip(&gix::open(common).unwrap(), name);
                        if tips[i] != new {
                            tips[i] = new;
                            kernel.cut(name);
                        }
                    }
                }
                for (i, head) in head_files.iter().enumerate() {
                    if path == head {
                        let new = fs::read(path).unwrap();
                        if targets[i] != new {
                            targets[i] = new;
                            kernel.cut(HEADS[i]);
                        }
                    }
                }
            }
            if event.paths.contains(&expected) {
                break;
            }
        }
    }
}

#[test]
fn only_dependents_of_the_moved_ref_recompute() {
    let root = std::env::temp_dir().join(format!("browse-gix-cache-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let linked = root.join("linked");
    git(&root, &["init", "-b", "main"]);
    fs::write(root.join("file"), "seed").unwrap();
    git(&root, &["add", "file"]);
    git(&root, &["commit", "-m", "seed"]);
    git(&root, &["worktree", "add", "-b", "topic", "linked"]);
    git(&root, &["pack-refs", "--all"]);
    assert!(!root.join(".git/refs/heads/topic").exists());
    let seed = git(&root, &["rev-parse", "HEAD"]);
    let oid = git(&root, &["rev-parse", "HEAD:file"]);
    let blob = format!("urn:test:blob:{oid}");
    let calls = Arc::new([const { AtomicUsize::new(0) }; 6]);
    let kernel = readers(&root, &linked, &blob, &oid, &calls);
    let check =
        |main: &str, topic: &str, main_head: &str, linked_head: &str, expected: [usize; 6]| {
            assert_eq!(read(&kernel, VIEW), format!("{topic}:seed"));
            assert_eq!(read(&kernel, &blob), "seed");
            assert_eq!(read(&kernel, &format!("urn:test:{MAIN}")), main);
            assert_eq!(read(&kernel, &format!("urn:test:{TOPIC}")), topic);
            assert_eq!(read(&kernel, HEADS[0]), main_head);
            assert_eq!(read(&kernel, HEADS[1]), linked_head);
            assert_eq!(
                calls.each_ref().map(|c| c.load(Ordering::Relaxed)),
                expected
            );
        };

    let common = root.join(".git");
    let linked_head = gix::open(&linked).unwrap().git_dir().join("HEAD");
    let mut apply = watch(&kernel, &common, &linked_head);
    check(&seed, &seed, &seed, &seed, [1; 6]);
    check(&seed, &seed, &seed, &seed, [1; 6]);
    git(&root, &["commit", "--allow-empty", "-m", "unrelated"]);
    let main = git(&root, &["rev-parse", "HEAD"]);
    assert_ne!(main, seed);
    check(&seed, &seed, &seed, &seed, [1; 6]);
    apply(common.join(MAIN));
    check(&main, &seed, &main, &seed, [1, 2, 1, 2, 1, 1]);
    git(&root, &["pack-refs", "--all"]);
    assert!(!common.join(TOPIC).exists());
    apply(common.join("packed-refs"));
    check(&main, &seed, &main, &seed, [1, 2, 1, 2, 1, 1]);

    let before = fs::read(&linked_head).unwrap();
    fs::write(linked.join("file"), "changed").unwrap();
    git(&linked, &["commit", "-am", "topic"]);
    let topic = git(&linked, &["rev-parse", "HEAD"]);
    assert_ne!(topic, seed);
    assert_eq!(fs::read(&linked_head).unwrap(), before);
    assert_eq!(git(&root, &["rev-parse", TOPIC]), topic);
    check(&main, &seed, &main, &seed, [1, 2, 1, 2, 1, 1]);
    let timed_view = || {
        let start = Instant::now();
        let value = read(&kernel, VIEW);
        (value, start.elapsed())
    };
    let (stale, cached_before) = timed_view();
    assert_eq!(stale, format!("{seed}:seed"));
    apply(common.join(TOPIC));
    let (fresh, recomputed) = timed_view();
    assert_eq!(fresh, format!("{topic}:seed"));
    let (warm, cached) = timed_view();
    assert_eq!(fresh, warm);
    eprintln!("view before={cached_before:?} recomputed={recomputed:?} after={cached:?}");
    check(&main, &topic, &main, &topic, [1, 2, 2, 2, 2, 2]);

    // Detaching changes each HEAD file independently of the shared refs.
    git(&linked, &["checkout", "--detach", &seed]);
    apply(linked_head.clone());
    check(&main, &topic, &main, &seed, [1, 2, 2, 2, 3, 2]);
    git(&linked, &["commit", "--allow-empty", "-m", "detached"]);
    let detached = git(&linked, &["rev-parse", "HEAD"]);
    assert_ne!(detached, seed);
    apply(linked_head);
    check(&main, &topic, &main, &detached, [1, 2, 2, 2, 4, 2]);
    git(&root, &["checkout", "--detach", &seed]);
    apply(common.join("HEAD"));
    check(&main, &topic, &seed, &detached, [1, 2, 2, 3, 4, 2]);

    // Deleting a packed-only ref must reach the branch reader. Detached
    // HEADs no longer depend on their former branches.
    assert!(!common.join(MAIN).exists());
    git(&root, &["branch", "-D", "main"]);
    apply(common.join("packed-refs"));
    check("", &topic, &seed, &detached, [1, 3, 2, 3, 4, 2]);
    drop(apply);
    fs::remove_dir_all(root).unwrap();
}
