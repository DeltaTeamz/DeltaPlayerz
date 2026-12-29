use std::path::PathBuf;

/// Simple playback queue. Holds file paths only; no metadata cache.
pub struct Playlist {
    pub items: Vec<PathBuf>,
    pub current: Option<usize>,
    pub scroll: usize,
    pub visible_rows: usize,
}

impl Playlist {
    pub fn new(visible_rows: usize) -> Self {
        Self {
            items: Vec::new(),
            current: None,
            scroll: 0,
            visible_rows,
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Replace all songs (folder load). Scroll and current track reset.
    pub fn replace(&mut self, paths: Vec<PathBuf>) {
        self.items = paths;
        self.current = None;
        self.scroll = 0;
    }

    /// Add paths that are not already in the list. Returns the index of the
    /// first new (or already present, first selected) track.
    pub fn add(&mut self, paths: Vec<PathBuf>) -> Option<usize> {
        let mut first = None;
        for p in paths {
            if let Some(i) = self.items.iter().position(|x| x == &p) {
                if first.is_none() {
                    first = Some(i);
                }
                continue;
            }
            self.items.push(p);
            if first.is_none() {
                first = Some(self.items.len() - 1);
            }
        }
        first
    }

    pub fn next_index(&self) -> Option<usize> {
        match self.current {
            Some(i) if i + 1 < self.items.len() => Some(i + 1),
            Some(_) => None,
            None if !self.items.is_empty() => Some(0),
            None => None,
        }
    }

    pub fn prev_index(&self) -> Option<usize> {
        match self.current {
            Some(i) if i > 0 => Some(i - 1),
            Some(i) if i < self.items.len() => Some(i),
            _ if !self.items.is_empty() => Some(0),
            _ => None,
        }
    }

    pub fn ensure_visible(&mut self, i: usize) {
        if i < self.scroll {
            self.scroll = i;
        } else if i >= self.scroll + self.visible_rows {
            self.scroll = i + 1 - self.visible_rows;
        }
        self.clamp_scroll();
    }

    pub fn scroll_by(&mut self, delta: i32) {
        let s = self.scroll as i64 + delta as i64;
        self.scroll = s.clamp(0, self.max_scroll() as i64) as usize;
    }

    fn max_scroll(&self) -> usize {
        self.items.len().saturating_sub(self.visible_rows)
    }

    fn clamp_scroll(&mut self) {
        let max = self.max_scroll();
        if self.scroll > max {
            self.scroll = max;
        }
    }
}
