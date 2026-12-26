// Copyright (c) 2026 the Sarita project authors

//! The checkpoint journal under damage: every flipped byte of a middle record is a typed error naming segment and
//! offset; a torn tail is dropped and reported; intact frames whose record is wrong (keyframe checksum, version,
//! eviction, order) are typed errors too, never skipped (Swift skips them silently).

#![cfg(feature = "journal")]

mod journal_support;

use journal_support::{
    Store, TempDir, copy_all, copy_prefix, cut_last, flip, frames, keyframe, ms,
};
use sarita_core::storage::{SyncSegmentedWALWriter, SyncWALReader, WALFormat, WALRetentionPolicy};
use sarita_sim::checkpoint::{JOURNAL_MAGIC, JournalError, JournalOptions, RecordFault};
use sarita_sim::{KeyframeId, WALSyncPolicy};
use serde_json::Value;
use std::path::Path;

/// A journal of open + 6 inserts (capacity 4, so evictions) + a discard.
fn journal(dir: &Path, max_segment_bytes: u64) -> Store {
    let options = JournalOptions {
        sync_policy: WALSyncPolicy::Always,
        max_segment_bytes,
    };
    let mut store = Store::new(4).unwrap();
    store.attach_journal(dir, options).unwrap();
    for (id, t) in [(1, 10), (2, 30), (3, 20), (4, 40), (5, 20), (6, 50)] {
        store.record(keyframe(id, ms(t))).unwrap();
    }
    store.discard(ms(45));
    store.close_journal().unwrap();
    store
}

fn payloads(dir: &Path) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for (segment, offset, _) in frames(dir) {
        let records = SyncWALReader::new(&segment, WALFormat::Binary)
            .with_expected_magic(Some(JOURNAL_MAGIC))
            .read_all()
            .unwrap();
        out.extend(
            records
                .into_iter()
                .filter(|r| r.offset == offset)
                .map(|r| r.payload),
        );
    }
    out
}

/// Writes `payloads` as a fresh journal with intact frames.
fn rewrite(dir: &Path, payloads: &[Vec<u8>]) {
    let mut writer = SyncSegmentedWALWriter::new(
        dir,
        WALFormat::Binary,
        WALSyncPolicy::No,
        JOURNAL_MAGIC,
        1 << 20,
        WALRetentionPolicy::Unlimited,
    );
    writer.open().unwrap();
    for p in payloads {
        writer.append_with_timestamp(p, 0).unwrap();
    }
    writer.close().unwrap();
}

/// The journal with record `index` passed through `edit` (as JSON), recovered.
fn edited(index: usize, edit: impl Fn(&mut Value)) -> (JournalError, std::path::PathBuf, u64) {
    let dir = TempDir::new("edit");
    journal(&dir.sub("a"), 1 << 20);
    let mut all = payloads(&dir.sub("a"));
    let mut value: Value = serde_json::from_slice(&all[index]).unwrap();
    edit(&mut value);
    all[index] = serde_json::to_vec(&value).unwrap();
    rewrite(&dir.sub("b"), &all);
    let (segment, offset, _) = frames(&dir.sub("b"))[index].clone();
    (
        Store::recover_journal(dir.sub("b")).unwrap_err(),
        segment,
        offset,
    )
}

fn fault_of(error: JournalError, segment: &Path, offset: u64) -> RecordFault {
    match error {
        JournalError::Record {
            segment: s,
            offset: o,
            fault,
        } if s == segment && o == offset => fault,
        other => panic!(
            "expected a record fault at {}:{offset}, got {other}",
            segment.display()
        ),
    }
}

#[test]
fn every_flipped_byte_of_a_middle_record_is_a_typed_error() {
    let dir = TempDir::new("flip");
    journal(&dir.sub("orig"), 1 << 20);
    let all = frames(&dir.sub("orig"));
    let (segment, offset, size) = all[3].clone();
    let name = segment.file_name().unwrap().to_owned();
    for at in offset..offset + size {
        for mask in [0x01u8, 0x80] {
            let copy = dir.sub("copy");
            let _ = std::fs::remove_dir_all(&copy);
            copy_all(&dir.sub("orig"), &copy);
            flip(&copy.join(&name), at, mask);
            let error = Store::recover_journal(&copy).unwrap_err();
            let (s, o) = match &error {
                JournalError::Damaged {
                    segment, offset, ..
                }
                | JournalError::Record {
                    segment, offset, ..
                } => (segment.clone(), *offset),
                other => panic!("byte {at}: {other}"),
            };
            assert_eq!(
                (s, o),
                (copy.join(&name), offset),
                "byte {at} mask {mask}: {error}"
            );
            if at == offset + 20 {
                // A length now past the end of the newest segment: looks like a torn tail, but intact frames
                // follow, so it is damage (the core reader alone would drop records 3 to 7 as a tear).
                assert!(error.to_string().contains("not a torn tail"), "{error}");
            }
        }
    }
}

#[test]
fn damage_in_an_older_segment_is_an_error_even_a_cut() {
    let dir = TempDir::new("older");
    journal(&dir.sub("orig"), 700);
    let all = frames(&dir.sub("orig"));
    let (first_segment, offset, size) = all[1].clone();
    assert_ne!(first_segment, all.last().unwrap().0, "several segments");
    let name = first_segment.file_name().unwrap().to_owned();
    for at in [offset + 21, offset + size - 1] {
        let copy = dir.sub("flip");
        let _ = std::fs::remove_dir_all(&copy);
        copy_all(&dir.sub("orig"), &copy);
        flip(&copy.join(&name), at, 0x10);
        assert!(matches!(
            Store::recover_journal(&copy).unwrap_err(),
            JournalError::Damaged { segment, offset: o, .. } if segment == copy.join(&name) && o == offset
        ));
    }
    let copy = dir.sub("cut");
    copy_all(&dir.sub("orig"), &copy);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(copy.join(&name))
        .unwrap();
    file.set_len(offset + size - 3).unwrap();
    assert!(matches!(
        Store::recover_journal(&copy).unwrap_err(),
        JournalError::Damaged { segment, .. } if segment == copy.join(&name)
    ));
}

#[test]
fn a_torn_tail_is_dropped_reported_and_cut_on_reopen() {
    let dir = TempDir::new("torn");
    journal(&dir.sub("orig"), 1 << 20);
    let all = frames(&dir.sub("orig"));
    let (segment, offset, size) = all.last().unwrap().clone();
    let torn = dir.sub("torn");
    copy_all(&dir.sub("orig"), &torn);
    cut_last(&torn, offset + size / 2);
    let expected_dir = dir.sub("prefix");
    copy_prefix(&dir.sub("orig"), &expected_dir, all.len() - 1);
    let (expected, _) = Store::recover_journal(&expected_dir).unwrap();

    let (recovered, report) = Store::recover_journal(&torn).unwrap();
    assert_eq!(recovered, expected);
    let tear = report.torn_tail.unwrap();
    assert_eq!(tear.segment, torn.join(segment.file_name().unwrap()));
    assert_eq!(tear.offset, offset);
    assert_eq!(tear.dropped_bytes, size / 2);
    assert_eq!(tear.record_index, all.len() - 1);
    assert_eq!(tear.sequence_number, all.len() as u64);
    assert_eq!(report.records, all.len() - 1);

    let options = JournalOptions::with_sync_policy(WALSyncPolicy::Always);
    let (mut reopened, again) = Store::reopen_journal(&torn, options).unwrap();
    assert!(again.torn_tail.is_some());
    reopened.record(keyframe(9, ms(90))).unwrap();
    reopened.close_journal().unwrap();
    let (last, report) = Store::recover_journal(&torn).unwrap();
    assert_eq!(last, reopened);
    assert_eq!(report.torn_tail, None, "the tear was cut on reopen");
}

#[test]
fn a_record_whose_keyframe_checksum_fails_is_an_error() {
    let (error, segment, offset) = edited(2, |v| {
        v["op"]["insert"]["keyframe"]["custom_state"]["step"] = Value::from("tampered");
    });
    assert_eq!(
        fault_of(error, &segment, offset),
        RecordFault::KeyframeChecksum {
            id: KeyframeId(2),
            expected: journal_support::keyframe(2, ms(30)).checksum,
        }
    );
}

#[test]
fn unknown_versions_malformed_and_inconsistent_records_are_errors() {
    let (error, segment, offset) = edited(3, |v| v["v"] = Value::from(2));
    assert_eq!(
        fault_of(error, &segment, offset),
        RecordFault::UnsupportedVersion(2)
    );

    let (error, segment, offset) = edited(3, |v| v["op"] = Value::from("nonsense"));
    assert!(matches!(
        fault_of(error, &segment, offset),
        RecordFault::Malformed(_)
    ));

    // Record 5 inserts keyframe 5 into a full store and evicts keyframe 1.
    let (error, segment, offset) = edited(5, |v| {
        v["op"]["insert"]["evicted"] = Value::from(Vec::<u64>::new());
    });
    assert!(matches!(
        fault_of(error, &segment, offset),
        RecordFault::Inconsistent(_)
    ));

    let (error, segment, offset) = edited(7, |v| {
        v["op"]["discard"]["dropped"] = Value::from(Vec::<u64>::new());
    });
    assert!(matches!(
        fault_of(error, &segment, offset),
        RecordFault::Inconsistent(_)
    ));

    let (error, segment, offset) = edited(4, |v| v["op"]["insert"]["next_id"] = Value::from(1));
    assert!(matches!(
        fault_of(error, &segment, offset),
        RecordFault::Inconsistent(_)
    ));

    let (error, segment, offset) = edited(0, |v| {
        *v = serde_json::json!({"v": 1, "op": {"clear": {"dropped": [], "next_id": 1}}});
    });
    assert!(matches!(
        fault_of(error, &segment, offset),
        RecordFault::Inconsistent(_)
    ));
}

#[test]
fn a_second_open_record_is_an_error() {
    let dir = TempDir::new("open2");
    journal(&dir.sub("a"), 1 << 20);
    let mut all = payloads(&dir.sub("a"));
    all.insert(2, all[0].clone());
    rewrite(&dir.sub("b"), &all);
    let (segment, offset, _) = frames(&dir.sub("b"))[2].clone();
    let error = Store::recover_journal(dir.sub("b")).unwrap_err();
    assert!(matches!(
        fault_of(error, &segment, offset),
        RecordFault::Inconsistent(_)
    ));
}
