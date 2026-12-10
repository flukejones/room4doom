//! Keyed spans over a paged layer, with slack so a value edit rewrites only the pages under it.

use std::collections::HashMap;
use std::hash::Hash;
#[cfg(test)]
use std::ops::Range;

use bytemuck::Pod;

#[cfg(test)]
use crate::render::paged::PAGE_LEN;
use crate::render::paged::PagedVec;

/// A span's capacity is `len + len / SPAN_SLACK_DIV`, rounded up to the record stride.
const SPAN_SLACK_DIV: u32 = 4;

/// A record a [`SpanTable`] lays out.
pub trait SpanRecord: Pod {
    /// Records per primitive; spans start and end on a multiple of it.
    const STRIDE: u32;

    /// A record that draws and picks nothing; fills freed regions.
    fn tombstone() -> Self;

    /// Fills a span's slack after its last live record.
    fn pad(last: &Self) -> Self;
}

/// One span: `offset`/`cap` in records into the layer; `len` live, the rest padding.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Span {
    pub offset: u32,
    pub len: u32,
    pub cap: u32,
}

/// Per-key spans over one paged layer; a span that outgrows its capacity relocates to the tail.
#[derive(Debug, Clone)]
pub struct SpanTable<K> {
    spans: HashMap<K, Span>,
    /// Layer length in records.
    pub used: u32,
}

#[cfg(test)]
impl Span {
    /// Pages the span's region covers; none at zero capacity.
    pub fn pages(&self) -> Range<usize> {
        if self.cap == 0 {
            return 0..0;
        }
        self.offset as usize / PAGE_LEN..(self.offset + self.cap - 1) as usize / PAGE_LEN + 1
    }
}

impl<K> Default for SpanTable<K> {
    fn default() -> Self {
        Self {
            spans: HashMap::new(),
            used: 0,
        }
    }
}

impl<K: Copy + Eq + Hash> SpanTable<K> {
    /// Rewrite `key`'s span with `records`, padded to its capacity.
    pub fn update<T: SpanRecord>(&mut self, layer: &mut PagedVec<T>, key: K, mut records: Vec<T>) {
        let len = u32::try_from(records.len()).expect("a span fits a u32 layer");
        let span = self.spans.entry(key).or_default();
        if len > span.cap {
            tombstone(span, layer);
            *span = Span {
                offset: self.used,
                len,
                cap: span_cap::<T>(len),
            };
            self.used += span.cap;
            layer.resize(self.used as usize, T::tombstone());
        } else {
            span.len = len;
        }
        if span.cap == 0 {
            return;
        }
        let pad = records.last().map_or_else(T::tombstone, T::pad);
        records.resize(span.cap as usize, pad);
        layer.write(span.offset as usize, &records);
    }

    /// Tombstone and forget `key`'s span.
    pub fn free<T: SpanRecord>(&mut self, layer: &mut PagedVec<T>, key: K) {
        if let Some(span) = self.spans.remove(&key) {
            tombstone(&span, layer);
        }
    }

    #[cfg(test)]
    pub fn span(&self, key: K) -> Option<Span> {
        self.spans.get(&key).copied()
    }
}

/// Overwrite a span's whole region with tombstones.
fn tombstone<T: SpanRecord>(span: &Span, layer: &mut PagedVec<T>) {
    if span.cap == 0 {
        return;
    }
    layer.write(
        span.offset as usize,
        &vec![T::tombstone(); span.cap as usize],
    );
}

/// Capacity for a span of `len` records: slack for value edits, stride-aligned.
fn span_cap<T: SpanRecord>(len: u32) -> u32 {
    if len == 0 {
        return 0;
    }
    (len + len / SPAN_SLACK_DIV).next_multiple_of(T::STRIDE)
}
