// Copyright (c) 2026 the Sarita project authors

//! Reading the journal's frames, segment by segment, with the frame-level checks.

use super::JOURNAL_MAGIC;
use crate::checkpoint::{JournalError, JournalTear, RecordFault};
use sarita_core::hashing::Crc64;
use sarita_core::storage::{
    SyncSegmentedWALReader, SyncWALReader, WAL_HEADER_SIZE, WALError, WALFormat, WALFrame,
    WALRecord,
};
use std::path::{Path, PathBuf};

/// A frame and the segment it is in.
pub(super) struct Frame {
    pub segment: PathBuf,
    pub record: WALRecord,
}

/// The intact frames of a journal directory, and a tolerated torn tail.
pub(super) struct Frames {
    pub frames: Vec<Frame>,
    pub segments: usize,
    pub torn_tail: Option<JournalTear>,
}

fn located(error: WALError, segment: &Path) -> JournalError {
    match error {
        WALError::InSegment {
            segment,
            offset,
            error,
        } => JournalError::Damaged {
            segment: PathBuf::from(segment),
            offset,
            reason: error.to_string(),
        },
        WALError::IoError(reason) | WALError::FileNotFound(reason) => {
            JournalError::Io(format!("{}: {reason}", segment.display()))
        }
        other => JournalError::Damaged {
            segment: segment.to_path_buf(),
            offset: 0,
            reason: other.to_string(),
        },
    }
}

/// Reads every segment: the newest tolerantly (a torn tail), the others strictly. Checks consecutive sequence
/// numbers from 1 and timestamp 0, and that a torn tail is not followed by an intact frame.
pub(super) fn read_frames(directory: &Path) -> Result<Frames, JournalError> {
    let segments = SyncSegmentedWALReader::new(directory, WALFormat::Binary)
        .list_segments()
        .map_err(|e| JournalError::Io(e.to_string()))?;
    let mut frames = Vec::new();
    let mut torn_tail = None;
    let mut expected = 1u64;
    for (i, seg) in segments.iter().enumerate() {
        let newest = i + 1 == segments.len();
        let outcome = SyncWALReader::new(&seg.path, WALFormat::Binary)
            .with_expected_magic(Some(JOURNAL_MAGIC))
            .strict(!newest)
            .read()
            .map_err(|e| located(e, &seg.path))?;
        for record in outcome.records {
            let fault = if record.sequence_number != expected {
                Some(RecordFault::SequenceGap {
                    expected,
                    found: record.sequence_number,
                })
            } else if record.timestamp_millis != 0 {
                Some(RecordFault::Timestamp(record.timestamp_millis))
            } else {
                None
            };
            if let Some(fault) = fault {
                return Err(JournalError::Record {
                    segment: seg.path.clone(),
                    offset: record.offset,
                    fault,
                });
            }
            expected = expected.saturating_add(1);
            frames.push(Frame {
                segment: seg.path.clone(),
                record,
            });
        }
        if let Some(tail) = outcome.torn_tail {
            check_tail(&tail.segment, tail.offset)?;
            torn_tail = Some(JournalTear {
                segment: tail.segment,
                offset: tail.offset,
                dropped_bytes: tail.discarded_bytes,
                record_index: frames.len(),
                sequence_number: expected,
            });
        }
    }
    Ok(Frames {
        frames,
        segments: segments.len(),
        torn_tail,
    })
}

/// A cut frame is a torn tail only if nothing intact follows it: an intact frame (magic, length within the file,
/// CRC-64) at a later byte means the cut frame was damaged in place (say, its length field), and dropping it would
/// silently drop the records after it.
fn check_tail(segment: &Path, offset: u64) -> Result<(), JournalError> {
    let data = std::fs::read(segment)
        .map_err(|e| JournalError::Io(format!("{}: {e}", segment.display())))?;
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let magic = JOURNAL_MAGIC.to_be_bytes();
    let mut position = start.saturating_add(1);
    while position + WAL_HEADER_SIZE <= data.len() {
        if data[position..position + 4] == magic
            && let Some(header) =
                WALFrame::decode_header(&data[position..position + WAL_HEADER_SIZE])
        {
            let end = (position + WAL_HEADER_SIZE).saturating_add(header.payload_length as usize);
            if end <= data.len()
                && Crc64::checksum(&data[position + WAL_HEADER_SIZE..end]) == header.crc64
            {
                return Err(JournalError::Damaged {
                    segment: segment.to_path_buf(),
                    offset,
                    reason: format!(
                        "cut frame followed by an intact frame at byte {position}: damage, not a torn tail"
                    ),
                });
            }
        }
        position += 1;
    }
    Ok(())
}
