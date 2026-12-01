//! Linux can retain a just-joined pthread in /proc/self/task until the
//! kernel finishes removing the task. Wait for that bounded observation
//! delay, not for unjoined pipe threads to finish (checked separately).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub type Threads = BTreeMap<u32, String>;

pub fn threads() -> Threads {
    std::fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|entry| {
            let entry = entry.unwrap();
            let tid = entry.file_name().to_str().unwrap().parse().unwrap();
            match std::fs::read_to_string(entry.path().join("comm")) {
                Ok(name) => Some((tid, name.trim_end_matches('\n').to_owned())),
                // A task can disappear between enumeration and reading comm.
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => panic!("cannot read thread {tid}: {error}"),
            }
        })
        .collect()
}

fn is_reaper(name: &str) -> bool {
    name == ecad_isolation::linux::REAPER_THREAD_NAME
}

pub fn reaper_count(tasks: &Threads) -> usize {
    tasks.values().filter(|name| is_reaper(name)).count()
}

fn await_threads(expected: impl Fn(&Threads) -> bool, description: &str) -> Threads {
    let start = Instant::now();
    loop {
        let observed = threads();
        if expected(&observed) {
            return observed;
        }
        assert!(
            start.elapsed() < ecad_exchange::worker::CLEANUP,
            "{description}: unexpected threads still present: {observed:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn after_warmup(before: &Threads) -> Threads {
    await_threads(
        |tasks| {
            reaper_count(tasks) == 1
                && tasks.len() == before.len() + 1
                && before.iter().all(|(tid, name)| tasks.get(tid) == Some(name))
        },
        &format!("warm-up must add only the single reaper thread; before: {before:?}"),
    )
}

pub fn after_cleanup(baseline: &Threads) {
    await_threads(|tasks| tasks == baseline, &format!("no extra thread left running; baseline: {baseline:?}"));
}
