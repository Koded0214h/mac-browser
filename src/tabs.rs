//! Tab Manager: ordered tabs, the active tab, and recently-closed tabs.
//!
//! Generic over the engine handle `H` (a Servo `WebView` in the app) so the
//! bookkeeping can be tested without an engine.

use std::collections::VecDeque;

const MAX_RECENTLY_CLOSED: usize = 25;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabMeta {
    /// Stable id for the tab's lifetime (used by the resource monitor).
    pub id: u64,
    pub title: Option<String>,
    pub url: Option<String>,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub status_text: Option<String>,
}

impl TabMeta {
    /// Label for the tab strip.
    pub fn label(&self) -> &str {
        self.title
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .or(self.url.as_deref().filter(|u| *u != "about:blank"))
            .unwrap_or("New Tab")
    }
}

pub struct Tab<H> {
    pub handle: H,
    pub meta: TabMeta,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClosedTab {
    pub url: String,
    pub title: Option<String>,
    pub index: usize,
}

pub struct TabManager<H> {
    tabs: Vec<Tab<H>>,
    active: usize,
    recently_closed: VecDeque<ClosedTab>,
}

impl<H> Default for TabManager<H> {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            recently_closed: VecDeque::new(),
        }
    }
}

impl<H> TabManager<H> {
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn active_index(&self) -> Option<usize> {
        (!self.tabs.is_empty()).then_some(self.active)
    }

    pub fn active(&self) -> Option<&Tab<H>> {
        self.tabs.get(self.active)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Tab<H>> {
        self.tabs.iter()
    }

    pub fn position(&self, pred: impl Fn(&H) -> bool) -> Option<usize> {
        self.tabs.iter().position(|t| pred(&t.handle))
    }

    pub fn meta_mut(&mut self, index: usize) -> Option<&mut TabMeta> {
        self.tabs.get_mut(index).map(|t| &mut t.meta)
    }

    /// Insert a tab at `index` (clamped). Does not change the active tab,
    /// except to keep pointing at the same tab.
    pub fn insert(&mut self, index: usize, handle: H, meta: TabMeta) -> usize {
        let index = index.min(self.tabs.len());
        self.tabs.insert(index, Tab { handle, meta });
        if self.tabs.len() > 1 && index <= self.active {
            self.active += 1;
        }
        index
    }

    /// Insert right after the active tab, like browsers do for new tabs.
    /// Append at the end without changing the active tab.
    pub fn push(&mut self, handle: H, meta: TabMeta) -> usize {
        self.insert(self.tabs.len(), handle, meta)
    }

    pub fn handle_mut(&mut self, index: usize) -> Option<&mut H> {
        self.tabs.get_mut(index).map(|t| &mut t.handle)
    }

    pub fn insert_after_active(&mut self, handle: H, meta: TabMeta) -> usize {
        let index = if self.tabs.is_empty() { 0 } else { self.active + 1 };
        self.insert(index, handle, meta)
    }

    pub fn activate(&mut self, index: usize) -> bool {
        if index < self.tabs.len() {
            self.active = index;
            true
        } else {
            false
        }
    }

    /// Activate the next (`+1`) or previous (`-1`) tab, wrapping around.
    pub fn cycle(&mut self, delta: isize) {
        if self.tabs.is_empty() {
            return;
        }
        let n = self.tabs.len() as isize;
        self.active = (self.active as isize + delta).rem_euclid(n) as usize;
    }

    /// Remove a tab, remember it as recently closed, and return its handle.
    /// The active tab becomes the one to the right (or the new last tab).
    pub fn close(&mut self, index: usize) -> Option<H> {
        if index >= self.tabs.len() {
            return None;
        }
        let tab = self.tabs.remove(index);
        if let Some(url) = tab.meta.url.clone() {
            if self.recently_closed.len() == MAX_RECENTLY_CLOSED {
                self.recently_closed.pop_back();
            }
            self.recently_closed.push_front(ClosedTab {
                url,
                title: tab.meta.title.clone(),
                index,
            });
        }
        if index < self.active || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        Some(tab.handle)
    }

    pub fn pop_recently_closed(&mut self) -> Option<ClosedTab> {
        self.recently_closed.pop_front()
    }

    /// Move a tab to a new position, keeping the same tab active.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || from == to {
            return;
        }
        let to = to.min(self.tabs.len() - 1);
        let active_was_moved = self.active == from;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if active_was_moved {
            self.active = to;
        } else if from < self.active && to >= self.active {
            self.active -= 1;
        } else if from > self.active && to <= self.active {
            self.active += 1;
        }
    }

    /// Take every handle out, e.g. on shutdown.
    pub fn drain(&mut self) -> Vec<H> {
        self.active = 0;
        self.tabs.drain(..).map(|t| t.handle).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(url: &str) -> TabMeta {
        TabMeta {
            url: Some(url.into()),
            ..Default::default()
        }
    }

    fn handles(m: &TabManager<u32>) -> Vec<u32> {
        m.iter().map(|t| t.handle).collect()
    }

    fn active(m: &TabManager<u32>) -> u32 {
        m.active().unwrap().handle
    }

    #[test]
    fn new_tabs_open_after_active() {
        let mut m = TabManager::default();
        m.insert_after_active(1, meta("a"));
        m.insert_after_active(2, meta("b"));
        m.insert_after_active(3, meta("c"));
        // Still on tab 1; tabs inserted right after it in reverse order.
        assert_eq!(handles(&m), vec![1, 3, 2]);
        assert_eq!(active(&m), 1);
    }

    #[test]
    fn inserting_before_active_keeps_active_tab() {
        let mut m = TabManager::default();
        m.insert(0, 1, meta("a"));
        m.insert(1, 2, meta("b"));
        m.activate(1);
        m.insert(0, 3, meta("c"));
        assert_eq!(active(&m), 2);
    }

    #[test]
    fn closing_tabs_moves_focus_sensibly() {
        let mut m = TabManager::default();
        for i in 1..=4 {
            m.insert(i as usize, i, meta(&format!("u{i}")));
        }
        m.activate(1); // tab 2
        assert_eq!(m.close(1), Some(2));
        assert_eq!(active(&m), 3, "focus moves to the right neighbour");
        m.activate(2); // tab 4, last
        assert_eq!(m.close(2), Some(4));
        assert_eq!(active(&m), 3, "closing the last tab focuses the new last");
        assert_eq!(m.close(0), Some(1));
        assert_eq!(active(&m), 3, "closing a tab left of active keeps it");
        assert_eq!(m.close(0), Some(3));
        assert!(m.is_empty());
        assert_eq!(m.active_index(), None);
        assert_eq!(m.close(0), None);
    }

    #[test]
    fn recently_closed_is_a_bounded_stack() {
        let mut m = TabManager::default();
        for i in 0..30u32 {
            m.insert(0, i, meta(&format!("u{i}")));
            m.close(0);
        }
        let first = m.pop_recently_closed().unwrap();
        assert_eq!(first.url, "u29");
        let mut count = 1;
        while m.pop_recently_closed().is_some() {
            count += 1;
        }
        assert_eq!(count, MAX_RECENTLY_CLOSED);
    }

    #[test]
    fn tabs_without_url_are_not_remembered() {
        let mut m = TabManager::default();
        m.insert(0, 1, TabMeta::default());
        m.close(0);
        assert_eq!(m.pop_recently_closed(), None);
    }

    #[test]
    fn cycle_wraps() {
        let mut m = TabManager::default();
        for i in 0..3u32 {
            m.insert(i as usize, i, meta("x"));
        }
        m.cycle(-1);
        assert_eq!(active(&m), 2);
        m.cycle(1);
        assert_eq!(active(&m), 0);
    }

    #[test]
    fn reorder_keeps_active_tab() {
        let mut m = TabManager::default();
        for i in 0..4u32 {
            m.insert(i as usize, i, meta("x"));
        }
        m.activate(2); // tab 2
        m.move_tab(0, 3);
        assert_eq!(handles(&m), vec![1, 2, 3, 0]);
        assert_eq!(active(&m), 2);
        m.move_tab(3, 0);
        assert_eq!(handles(&m), vec![0, 1, 2, 3]);
        assert_eq!(active(&m), 2);
        m.move_tab(2, 0);
        assert_eq!(active(&m), 2);
        assert_eq!(m.active_index(), Some(0));
    }

    #[test]
    fn label_falls_back() {
        assert_eq!(TabMeta::default().label(), "New Tab");
        assert_eq!(meta("https://a/").label(), "https://a/");
        let mut t = meta("https://a/");
        t.title = Some("  ".into());
        assert_eq!(t.label(), "https://a/");
        t.title = Some("A".into());
        assert_eq!(t.label(), "A");
    }

    #[test]
    fn push_keeps_order_and_active() {
        let mut m: TabManager<Option<u32>> = TabManager::default();
        m.push(Some(1), TabMeta::default());
        m.push(None, TabMeta::default());
        m.push(None, TabMeta::default());
        assert_eq!(m.active_index(), Some(0));
        assert_eq!(m.position(|h| h.is_none()), Some(1));
        *m.handle_mut(2).unwrap() = Some(3);
        assert_eq!(m.position(|h| *h == Some(3)), Some(2));
    }
}
