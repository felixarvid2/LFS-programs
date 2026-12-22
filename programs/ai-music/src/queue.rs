//! What is played, and in which order.

use std::{sync::Arc, time::{SystemTime, UNIX_EPOCH}};

use serde::{Deserialize, Serialize};

use crate::library::Song;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn after(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

#[derive(Debug, Default)]
pub struct Queue {
    songs: Vec<Arc<Song>>,
    /// The order before they were shuffled.
    ordered: Option<Vec<Arc<Song>>>,
    at: usize,
    pub repeat: Repeat,
}

/// Random enough for songs (splitmix64).
fn random(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn seed() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64)
}

/// One of so many.
pub fn any(of: usize) -> usize {
    (random(&mut seed()) % of.max(1) as u64) as usize
}

fn shuffle(songs: &mut [Arc<Song>]) {
    let mut seed = seed();
    for i in (1..songs.len()).rev() {
        songs.swap(i, (random(&mut seed) % (i as u64 + 1)) as usize);
    }
}

impl Queue {
    pub fn songs(&self) -> &[Arc<Song>] {
        &self.songs
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn now(&self) -> Option<&Arc<Song>> {
        self.songs.get(self.at)
    }

    pub fn shuffled(&self) -> bool {
        self.ordered.is_some()
    }

    /// Play these, beginning with one of them.
    pub fn set(&mut self, songs: Vec<Arc<Song>>, at: usize) {
        let shuffled = self.ordered.take().is_some();
        self.at = at.min(songs.len().saturating_sub(1));
        self.songs = songs;
        if shuffled {
            self.shuffle(true);
        }
    }

    /// The one that plays goes on, and the others change places around it.
    pub fn shuffle(&mut self, on: bool) {
        match (on, self.ordered.take()) {
            (true, None) => {
                self.ordered = Some(self.songs.clone());
                if !self.songs.is_empty() {
                    self.songs.swap(0, self.at);
                    shuffle(&mut self.songs[1..]);
                    self.at = 0;
                }
            }
            (false, Some(before)) => {
                let now = self.now().cloned();
                self.songs = before;
                self.at = now.and_then(|n| self.songs.iter().position(|s| Arc::ptr_eq(s, &n))).unwrap_or_default();
            }
            (_, same) => self.ordered = same,
        }
    }

    /// They were already shuffled when they were saved.
    pub fn stay_shuffled(&mut self) {
        self.ordered = Some(self.songs.clone());
    }

    /// The place that follows when a song is over.
    pub fn after(&self) -> Option<usize> {
        match self.repeat {
            Repeat::One if !self.songs.is_empty() => Some(self.at),
            _ => self.later(),
        }
    }

    /// The place that follows when somebody wants the next one.
    pub fn later(&self) -> Option<usize> {
        if self.at + 1 < self.songs.len() {
            Some(self.at + 1)
        } else {
            (self.repeat != Repeat::Off && !self.songs.is_empty()).then_some(0)
        }
    }

    pub fn earlier(&self) -> Option<usize> {
        match self.at {
            0 => (self.repeat != Repeat::Off).then(|| self.songs.len().saturating_sub(1)),
            n => Some(n - 1),
        }
    }

    pub fn go(&mut self, at: usize) {
        self.at = at.min(self.songs.len().saturating_sub(1));
    }

    pub fn add(&mut self, songs: Vec<Arc<Song>>) {
        if let Some(o) = &mut self.ordered {
            o.extend(songs.iter().cloned());
        }
        self.songs.extend(songs);
    }

    pub fn remove(&mut self, at: usize) {
        if at >= self.songs.len() {
            return;
        }
        let gone = self.songs.remove(at);
        if let Some(o) = &mut self.ordered
            && let Some(i) = o.iter().position(|s| Arc::ptr_eq(s, &gone))
        {
            o.remove(i);
        }
        if at < self.at || self.at >= self.songs.len() {
            self.at = self.at.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::tests::song;

    fn queue(n: u32) -> Queue {
        let mut q = Queue::default();
        q.set((0..n).map(|i| Arc::new(song(&i.to_string(), "", "", i))).collect(), 0);
        q
    }

    fn titles(q: &Queue) -> Vec<&str> {
        q.songs().iter().map(|s| s.title.as_str()).collect()
    }

    #[test]
    fn what_comes_next() {
        let mut q = queue(3);
        assert_eq!((q.earlier(), q.after()), (None, Some(1)));
        q.go(2);
        assert_eq!((q.after(), q.later()), (None, None));
        q.repeat = Repeat::All;
        assert_eq!((q.after(), q.later()), (Some(0), Some(0)));
        q.repeat = Repeat::One;
        assert_eq!((q.after(), q.later()), (Some(2), Some(0)));
        let q = Queue { repeat: Repeat::All, ..Default::default() };
        assert_eq!((q.after(), q.later()), (None, None));
    }

    #[test]
    fn shuffling_and_back() {
        let mut q = queue(50);
        q.go(7);
        q.shuffle(true);
        assert_eq!((q.at(), q.now().unwrap().title.as_str()), (0, "7"));
        assert_ne!(titles(&q)[1..], titles(&queue(50))[1..]);
        q.go(3);
        let now = q.now().unwrap().title.clone();
        q.shuffle(false);
        assert_eq!(q.now().unwrap().title, now);
        assert_eq!(titles(&q), titles(&queue(50)));
    }

    #[test]
    fn adding_and_removing() {
        let mut q = queue(3);
        q.go(1);
        q.add(vec![Arc::new(song("ny", "", "", 9)), Arc::new(song("sist", "", "", 9))]);
        assert_eq!(titles(&q), ["0", "1", "2", "ny", "sist"]);
        q.remove(0);
        assert_eq!(q.now().unwrap().title, "1");
        q.go(3);
        q.remove(3);
        assert_eq!(q.now().unwrap().title, "ny");
    }
}
