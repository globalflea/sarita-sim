// Copyright (c) 2026 the Sarita project authors

//! Helpers for the journal tests: temporary directories, keyframes, and journal surgery (prefixes of the records,
//! cut segments, flipped bytes) done on copies of a journal directory.

#![allow(dead_code)]

use sarita_core::storage::{SyncWALReader, WALFormat};
use sarita_sim::checkpoint::JOURNAL_MAGIC;
use sarita_sim::{
    CheckpointStore, FutureEventList, KeyframeId, KeyframeParts, SimEvent, SimulationClock,
    SimulationKeyframe, VirtualTime,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub type Store = CheckpointStore<SimEvent>;
pub type Keyframe = SimulationKeyframe<SimEvent>;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A fresh directory under the system temp directory, removed on drop.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(label: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("sarita-journal-{label}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// A subdirectory (not created).
    pub fn sub(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).expect("in range")
}

/// A keyframe at `at` with a pending event and some custom state.
pub fn keyframe(id: u64, at: VirtualTime) -> Keyframe {
    let mut clock = SimulationClock::new();
    clock.advance_to(at).expect("forward");
    let mut fel = FutureEventList::new();
    fel.schedule(
        at.checked_add(ms(5)).expect("in range"),
        0,
        SimEvent::new("next", id.to_string()),
    );
    let mut parts = KeyframeParts::new(KeyframeId(id), at, id, clock.snapshot(), fel.snapshot());
    parts.custom_state.insert("step".into(), id.to_string());
    SimulationKeyframe::create(parts).expect("encodes")
}

/// Segment files of a journal directory, in order.
pub fn segments(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("dir")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "wal"))
        .collect();
    files.sort();
    files
}

/// The bytes of each segment, in order.
pub fn segment_bytes(dir: &Path) -> Vec<Vec<u8>> {
    segments(dir)
        .iter()
        .map(|p| std::fs::read(p).expect("read"))
        .collect()
}

/// Every complete frame of a journal: (segment, offset, byte size).
pub fn frames(dir: &Path) -> Vec<(PathBuf, u64, u64)> {
    let mut out = Vec::new();
    for segment in segments(dir) {
        let records = SyncWALReader::new(&segment, WALFormat::Binary)
            .with_expected_magic(Some(JOURNAL_MAGIC))
            .read_all()
            .expect("intact journal");
        for r in records {
            out.push((segment.clone(), r.offset, r.byte_size as u64));
        }
    }
    out
}

/// Copies `src` into `dst` keeping only the first `k` records (whole segments before the k-th record's segment, that
/// segment cut after it, later segments left out).
pub fn copy_prefix(src: &Path, dst: &Path, k: usize) {
    std::fs::create_dir_all(dst).expect("dst");
    let all = frames(src);
    let cut = if k == 0 {
        None
    } else {
        Some(all[k - 1].clone())
    };
    for segment in segments(src) {
        let name = segment.file_name().expect("name");
        let bytes = std::fs::read(&segment).expect("read");
        match &cut {
            None => return,
            Some((seg, offset, size)) if *seg == segment => {
                std::fs::write(dst.join(name), &bytes[..(offset + size) as usize]).expect("write");
                return;
            }
            Some(_) => std::fs::write(dst.join(name), &bytes).expect("write"),
        }
    }
}

/// Copies `src` into `dst` whole.
pub fn copy_all(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).expect("dst");
    for segment in segments(src) {
        std::fs::copy(&segment, dst.join(segment.file_name().expect("name"))).expect("copy");
    }
}

/// Cuts the last segment of `dir` to `len` bytes.
pub fn cut_last(dir: &Path, len: u64) {
    let last = segments(dir).pop().expect("a segment");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(last)
        .expect("open");
    file.set_len(len).expect("cut");
}

/// XORs one byte of a file with `mask`.
pub fn flip(file: &Path, at: u64, mask: u8) {
    let mut bytes = std::fs::read(file).expect("read");
    bytes[at as usize] ^= mask;
    std::fs::write(file, bytes).expect("write");
}
