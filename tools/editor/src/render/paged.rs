//! Copy-on-write paged arrays whose pages carry process-wide revisions, so uploads skip unchanged pages.

use std::slice;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytemuck::Pod;

/// Elements per page.
pub(crate) const PAGE_LEN: usize = 1024;

/// Monotonic revision source shared by every page and scene.
static REVISION: AtomicU64 = AtomicU64::new(1);

/// One page of a [`PagedVec`]; equal revisions imply equal contents.
#[derive(Clone, Debug)]
pub(crate) struct Page<T> {
    pub revision: u64,
    pub data: Vec<T>,
}

/// A growable array stored as shared pages of [`PAGE_LEN`] elements.
#[derive(Clone, Debug)]
pub(crate) struct PagedVec<T: Pod> {
    pages: Vec<Arc<Page<T>>>,
    len: usize,
}

/// A revision no page or scene has used yet.
pub(crate) fn next_revision() -> u64 {
    REVISION.fetch_add(1, Ordering::Relaxed)
}

impl<T: Pod> Default for PagedVec<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Pod> PagedVec<T> {
    pub(crate) fn new() -> Self {
        Self {
            pages: Vec::new(),
            len: 0,
        }
    }

    pub(crate) fn from_vec(values: Vec<T>) -> Self {
        let len = values.len();
        let mut pages = Vec::with_capacity(len.div_ceil(PAGE_LEN));
        let mut rest = values.into_iter();
        loop {
            let data: Vec<T> = rest.by_ref().take(PAGE_LEN).collect();
            if data.is_empty() {
                break;
            }
            pages.push(Arc::new(Page {
                revision: next_revision(),
                data,
            }));
        }
        Self {
            pages,
            len,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn get(&self, i: usize) -> &T {
        &self.pages[i / PAGE_LEN].data[i % PAGE_LEN]
    }

    pub(crate) fn set(&mut self, i: usize, value: T) {
        self.write(i, slice::from_ref(&value));
    }

    /// Overwrite `values.len()` elements from `offset`; the range must lie within `len`.
    pub(crate) fn write(&mut self, offset: usize, values: &[T]) {
        assert!(
            offset + values.len() <= self.len,
            "paged write {offset}+{} past length {}",
            values.len(),
            self.len
        );
        let mut at = offset;
        let mut rest = values;
        while !rest.is_empty() {
            let within = at % PAGE_LEN;
            let count = rest.len().min(PAGE_LEN - within);
            let page = Arc::make_mut(&mut self.pages[at / PAGE_LEN]);
            page.data[within..within + count].copy_from_slice(&rest[..count]);
            page.revision = next_revision();
            at += count;
            rest = &rest[count..];
        }
    }

    pub(crate) fn resize(&mut self, len: usize, fill: T) {
        if len < self.len {
            let kept_pages = len.div_ceil(PAGE_LEN);
            self.pages.truncate(kept_pages);
            if let Some(last) = self.pages.last_mut() {
                let keep = len - (kept_pages - 1) * PAGE_LEN;
                if last.data.len() != keep {
                    let page = Arc::make_mut(last);
                    page.data.truncate(keep);
                    page.revision = next_revision();
                }
            }
        } else {
            let mut missing = len - self.len;
            if let Some(last) = self.pages.last_mut()
                && last.data.len() < PAGE_LEN
                && missing > 0
            {
                let count = missing.min(PAGE_LEN - last.data.len());
                let page = Arc::make_mut(last);
                page.data.resize(page.data.len() + count, fill);
                page.revision = next_revision();
                missing -= count;
            }
            while missing > 0 {
                let count = missing.min(PAGE_LEN);
                self.pages.push(Arc::new(Page {
                    revision: next_revision(),
                    data: vec![fill; count],
                }));
                missing -= count;
            }
        }
        self.len = len;
    }

    pub(crate) fn pages(&self) -> &[Arc<Page<T>>] {
        &self.pages
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &T> {
        self.pages.iter().flat_map(|page| page.data.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_within_one_page_replaces_only_that_page() {
        let mut v = PagedVec::from_vec(vec![0u32; 3 * PAGE_LEN]);
        let before = v.clone();
        v.write(PAGE_LEN + 5, &[7, 8]);
        assert!(
            Arc::ptr_eq(&v.pages()[0], &before.pages()[0]),
            "page 0 shared"
        );
        assert!(
            !Arc::ptr_eq(&v.pages()[1], &before.pages()[1]),
            "page 1 replaced"
        );
        assert!(
            Arc::ptr_eq(&v.pages()[2], &before.pages()[2]),
            "page 2 shared"
        );
        assert_ne!(
            v.pages()[1].revision,
            before.pages()[1].revision,
            "the written page has a new revision"
        );
        assert_eq!(*v.get(PAGE_LEN + 6), 8, "the written value reads back");
        assert_eq!(
            *before.get(PAGE_LEN + 6),
            0,
            "the clone keeps the old value"
        );
    }

    #[test]
    fn write_spanning_a_page_boundary_touches_both_pages() {
        let mut v = PagedVec::from_vec(vec![0u32; 3 * PAGE_LEN]);
        let before = v.clone();
        v.write(PAGE_LEN - 1, &[7, 8]);
        assert!(
            !Arc::ptr_eq(&v.pages()[0], &before.pages()[0]),
            "page 0 replaced"
        );
        assert!(
            !Arc::ptr_eq(&v.pages()[1], &before.pages()[1]),
            "page 1 replaced"
        );
        assert!(
            Arc::ptr_eq(&v.pages()[2], &before.pages()[2]),
            "page 2 shared"
        );
        assert_eq!(
            (*v.get(PAGE_LEN - 1), *v.get(PAGE_LEN)),
            (7, 8),
            "both halves land"
        );
    }

    #[test]
    fn resize_keeps_untouched_pages_and_fills_new_slots() {
        let mut v = PagedVec::from_vec((0..2046u32).collect());
        let before = v.clone();
        v.resize(2051, 9);
        assert!(
            Arc::ptr_eq(&v.pages()[0], &before.pages()[0]),
            "full page shared"
        );
        assert_eq!(v.pages().len(), 3, "growth past the last page adds one");
        assert_eq!(
            v.iter().copied().skip(2045).collect::<Vec<u32>>(),
            vec![2045, 9, 9, 9, 9, 9],
            "old tail kept, new slots filled"
        );
        v.resize(1025, 0);
        assert_eq!(v.pages().len(), 2, "shrink drops whole pages");
        assert_eq!(v.iter().count(), 1025, "shrink truncates the last page");
    }
}
