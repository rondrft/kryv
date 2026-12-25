//! A server that keeps what a real one keeps, for tests that need it to lie.

use std::collections::BTreeMap;

use kryv_vault::{Batch, Page, RawLink, RawRecord, Swap};

#[derive(Clone)]
pub struct Stored {
    pub project: [u8; 16],
    pub rev: u64,
    pub is_deleted: bool,
    pub is_history: bool,
    pub payload: Option<Vec<u8>>,
    pub seq: u64,
}

#[derive(Clone, Default)]
pub struct Server {
    pub links: Vec<RawLink>,
    pub records: BTreeMap<[u8; 16], Stored>,
    pub head: [u8; 32],
    /// The wrapped vault key, once it has changed.
    pub contents: Vec<u8>,
}

impl Server {
    /// Accepts a group if it is on top of the last one, as the real server does.
    pub fn push(&mut self, batch: &Batch) -> bool {
        if batch.previous != self.head {
            return false;
        }
        let seq = self.links.len() as u64 + 1;
        for record in &batch.records {
            let stored = self.records.get(&record.id);
            assert_eq!(stored.map_or(0, |stored| stored.rev), record.base);
            if let Some(stored) = stored {
                assert_eq!(stored.project, record.project);
                assert!(!stored.is_history || record.payload.is_none());
            }
            self.records.insert(
                record.id,
                Stored {
                    project: record.project,
                    rev: record.base + 1,
                    is_deleted: record.is_deleted,
                    is_history: record.is_history,
                    payload: record.payload.clone(),
                    seq,
                },
            );
        }
        for record in &batch.records {
            let root = &self.records[&record.project];
            assert!(
                record.payload.is_none()
                    || record.is_deleted
                    || (root.payload.is_some() && (record.is_history || !root.is_deleted)),
                "a record without its project"
            );
        }
        self.links.push(RawLink {
            seq,
            link: batch.link.clone(),
            code: batch.code,
        });
        self.head = batch.head();
        true
    }

    /// Takes what was sent under another key instead of this, as the real server does.
    pub fn swap(&mut self, staged: Self, swap: &Swap) -> bool {
        if self.head != swap.replaced || staged.head != swap.head {
            return false;
        }
        *self = Self {
            contents: swap.contents.clone(),
            ..staged
        };
        true
    }

    /// One link per page, so that every test goes through several.
    pub fn page(&self, after: u64) -> Page {
        let last = self.links.len() as u64;
        let links: Vec<_> = self
            .links
            .iter()
            .skip(after as usize)
            .take(1)
            .cloned()
            .collect();
        let seq = after + links.len() as u64;
        Page {
            records: self
                .records
                .iter()
                .filter(|(_, stored)| stored.seq == seq && seq > after)
                .filter_map(|(id, stored)| {
                    Some(RawRecord {
                        id: *id,
                        rev: stored.rev,
                        payload: stored.payload.clone()?,
                    })
                })
                .collect(),
            links,
            seq: last,
            head: self.head,
            more: seq < last,
        }
    }
}
