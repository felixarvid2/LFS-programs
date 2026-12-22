//! The player itself: a thread that decodes, and the sound card that takes
//! what has been decoded. The window tells it what to play now and next, and
//! asks how far it has come.

use std::{
    num::{NonZeroU16, NonZeroU32},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError},
    },
    time::{Duration, Instant},
};

use rodio::{DeviceSinkBuilder, MixerDeviceSink, Source};

use crate::decode::Decoder;

/// Frames in each piece, and how many pieces wait: half a second.
const PIECE: usize = 4096;
const WAITING: usize = 6;
/// After this long without playing, the sound card may sleep.
const REST: Duration = Duration::from_secs(5);

/// A number that is new every time a song is played, and the file.
pub type Song = (u64, PathBuf);

enum Command {
    Play(Song, f64),
    /// After which one, and what.
    Next(u64, Option<Song>),
    Seek(f64),
    Pause(bool),
    Stop,
}

struct Piece {
    /// Pieces from before a jump are thrown away.
    turn: u64,
    song: u64,
    at: f64,
    samples: Vec<f32>,
}

/// What the sound card's thread and the window both see.
#[derive(Default)]
struct Shared {
    turn: AtomicU64,
    paused: AtomicBool,
    volume: AtomicU32,
    song: AtomicU64,
    /// Seconds, as the bits of a f64.
    at: AtomicU64,
    /// Pieces sent to the card, and pieces it is done with.
    sent: AtomicU64,
    done: AtomicU64,
    ended: AtomicBool,
    broken: AtomicBool,
    problem: Mutex<Option<(u64, String)>>,
}

pub struct Sound {
    commands: Sender<Command>,
    shared: Arc<Shared>,
}

impl Shared {
    fn empty(&self) -> bool {
        self.sent.load(Relaxed) == self.done.load(Relaxed)
    }
}

/// What is heard now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Now {
    pub song: u64,
    pub at: f64,
    pub ended: bool,
}

impl Sound {
    pub fn new(volume: f32) -> Self {
        let shared = Arc::new(Shared::default());
        shared.volume.store(volume.to_bits(), Relaxed);
        let (commands, rx) = mpsc::channel();
        let there = shared.clone();
        std::thread::spawn(move || Player::new(rx, there).run());
        Self { commands, shared }
    }

    fn send(&self, c: Command) {
        let _ = self.commands.send(c);
    }

    pub fn play(&self, song: Song, at: f64) {
        self.shared.song.store(song.0, Relaxed);
        self.shared.at.store(at.to_bits(), Relaxed);
        self.shared.ended.store(false, Relaxed);
        self.send(Command::Play(song, at));
    }

    /// What follows this one without a gap.
    pub fn next(&self, after: u64, song: Option<Song>) {
        self.send(Command::Next(after, song));
    }

    pub fn seek(&self, at: f64) {
        self.shared.at.store(at.to_bits(), Relaxed);
        self.send(Command::Seek(at));
    }

    pub fn pause(&self, on: bool) {
        self.shared.paused.store(on, Relaxed);
        self.send(Command::Pause(on));
    }

    pub fn stop(&self) {
        self.send(Command::Stop);
    }

    pub fn volume(&self, v: f32) {
        self.shared.volume.store(v.to_bits(), Relaxed);
    }

    pub fn now(&self) -> Now {
        Now {
            song: self.shared.song.load(Relaxed),
            at: f64::from_bits(self.shared.at.load(Relaxed)),
            ended: self.shared.ended.load(Relaxed),
        }
    }

    /// A song that could not be played, and why.
    pub fn problem(&self) -> Option<(u64, String)> {
        self.shared.problem.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// In the sound card's thread: must never wait.
struct Feed {
    pieces: Receiver<Piece>,
    shared: Arc<Shared>,
    rate: u32,
    now: Option<Piece>,
    place: usize,
    /// Samples given, to look around at even intervals.
    given: u64,
    /// Follows the volume a little at a time, so that nothing clicks.
    gain: f32,
    wanted: f32,
    still: bool,
}

impl Feed {
    fn look(&mut self) {
        let s = &self.shared;
        let turn = s.turn.load(Relaxed);
        if self.now.as_ref().is_some_and(|p| self.place >= p.samples.len() || p.turn != turn) {
            self.now = None;
            s.done.fetch_add(1, Relaxed);
        }
        while self.now.is_none() {
            let Ok(p) = self.pieces.try_recv() else { break };
            if p.turn == turn {
                s.song.store(p.song, Relaxed);
                self.now = Some(p);
                self.place = 0;
            } else {
                s.done.fetch_add(1, Relaxed);
            }
        }
        if let Some(p) = &self.now {
            let at = p.at + (self.place / 2) as f64 / f64::from(self.rate);
            s.at.store(at.to_bits(), Relaxed);
        }
        let paused = s.paused.load(Relaxed);
        // The ear hears loudness roughly as the cube.
        self.wanted = if paused { 0.0 } else { f32::from_bits(s.volume.load(Relaxed)).powi(3) };
        self.still = paused && self.gain == 0.0;
    }
}

impl Iterator for Feed {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        // Always between a right and a left sample, so that they never change places.
        if self.given.is_multiple_of(512) {
            self.look();
        }
        self.given += 1;
        let step = 1.0 / (self.rate as f32 * 0.03 * 2.0);
        self.gain += (self.wanted - self.gain).clamp(-step, step);
        if self.still {
            return Some(0.0);
        }
        let Some(p) = &self.now else { return Some(0.0) };
        let v = p.samples.get(self.place).copied().unwrap_or_default() * self.gain;
        self.place += 1;
        if self.place >= p.samples.len() {
            self.look();
        }
        Some(v)
    }
}

impl Source for Feed {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> NonZeroU16 {
        const { NonZeroU16::new(2).unwrap() }
    }
    fn sample_rate(&self) -> NonZeroU32 {
        NonZeroU32::new(self.rate).unwrap_or(NonZeroU32::MIN)
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// The open sound card.
struct Out {
    _sink: MixerDeviceSink,
    pieces: SyncSender<Piece>,
    rate: u32,
}

struct Player {
    commands: Receiver<Command>,
    shared: Arc<Shared>,
    out: Option<Out>,
    song: Option<(u64, Decoder)>,
    next: Option<Song>,
    /// The file that is decoded, and the one before it, which may still be
    /// the one that is heard. To open them again after a jump or a rest.
    playing: Option<Song>,
    before: Option<Song>,
    /// Decoded but not sent, since the card had enough.
    held: Option<Piece>,
    still: Option<Instant>,
}

impl Player {
    fn new(commands: Receiver<Command>, shared: Arc<Shared>) -> Self {
        Self { commands, shared, out: None, song: None, next: None, playing: None, before: None, held: None, still: None }
    }

    fn run(mut self) {
        loop {
            let busy = self.song.is_some() || self.held.is_some();
            let paused = self.shared.paused.load(Relaxed);
            let command = if busy && !paused {
                match self.work() {
                    true => self.commands.try_recv().map_err(|e| match e {
                        mpsc::TryRecvError::Empty => RecvTimeoutError::Timeout,
                        mpsc::TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
                    }),
                    false => self.commands.recv_timeout(Duration::from_millis(40)),
                }
            } else if self.out.is_some() {
                self.commands.recv_timeout(Duration::from_millis(200))
            } else {
                self.commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match command {
                Ok(c) => self.act(c),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.rest();
        }
    }

    fn at(&self) -> f64 {
        f64::from_bits(self.shared.at.load(Relaxed))
    }

    /// Open what is heard again, from this time.
    fn again(&mut self, at: f64) {
        let heard = self.shared.song.load(Relaxed);
        if let Some(p) = self.playing.clone().filter(|p| p.0 == heard) {
            self.begin(p, at);
        } else if let Some(b) = self.before.take().filter(|b| b.0 == heard) {
            self.next = self.playing.take();
            self.begin(b, at);
        }
    }

    /// Throw away what waits to be heard.
    fn turn(&mut self) {
        self.shared.turn.fetch_add(1, Relaxed);
        self.held = None;
    }

    fn act(&mut self, c: Command) {
        match c {
            Command::Play(song, at) => {
                self.next = None;
                self.begin(song, at);
            }
            Command::Next(after, song) => {
                let heard = self.shared.song.load(Relaxed);
                if self.playing.as_ref().is_some_and(|p| p.0 == after) {
                    self.next = song;
                } else if heard == after && self.playing.as_ref().map(|p| p.0) != song.as_ref().map(|s| s.0) {
                    // Another one was already on its way.
                    self.playing = song;
                    self.again(self.at());
                }
            }
            Command::Seek(at) => {
                self.shared.ended.store(false, Relaxed);
                let heard = self.shared.song.load(Relaxed);
                match &mut self.song {
                    Some((id, d)) if *id == heard => {
                        let done = d.seek(at);
                        self.turn();
                        if let Err(e) = done {
                            self.fail(heard, e);
                        }
                    }
                    _ => self.again(at),
                }
            }
            Command::Pause(on) => {
                // It had rested: the file and the card are opened again.
                if !on && self.song.is_none() && !self.shared.ended.load(Relaxed) {
                    self.again(self.at());
                }
            }
            Command::Stop => {
                self.turn();
                (self.song, self.playing, self.before, self.next) = (None, None, None, None);
            }
        }
    }

    fn begin(&mut self, song: Song, at: f64) {
        self.turn();
        self.shared.song.store(song.0, Relaxed);
        self.shared.at.store(at.to_bits(), Relaxed);
        self.before = None;
        self.song = self.open(&song, at);
        self.shared.ended.store(self.song.is_none(), Relaxed);
        self.playing = Some(song);
    }

    fn open(&mut self, song: &Song, at: f64) -> Option<(u64, Decoder)> {
        let opened = Decoder::open(&song.1).and_then(|mut d| {
            if at > 0.0 {
                d.seek(at)?;
            }
            Ok(d)
        });
        match opened {
            Ok(d) => Some((song.0, d)),
            Err(e) => {
                self.fail(song.0, e);
                None
            }
        }
    }

    fn fail(&self, song: u64, why: String) {
        *self.shared.problem.lock().unwrap_or_else(|e| e.into_inner()) = Some((song, why));
    }

    /// Decode and send one piece. False when there is nothing to do now.
    fn work(&mut self) -> bool {
        if self.shared.broken.swap(false, Relaxed) {
            // The sound card went away: begin again where it was.
            self.close();
            std::thread::sleep(Duration::from_millis(300));
            self.again(self.at());
        }
        if self.held.is_none() {
            self.held = self.piece();
        }
        let Some(piece) = self.held.take() else {
            return self.after();
        };
        let rate = self.song.as_ref().map(|(_, d)| d.rate).or(self.out.as_ref().map(|o| o.rate));
        if let (Some(rate), Some(out)) = (rate, &self.out)
            && rate != out.rate
        {
            // Another rate: first everything that waits must be heard.
            if !self.shared.empty() {
                self.held = Some(piece);
                return false;
            }
            self.close();
        }
        if self.out.is_none() {
            match card(rate.unwrap_or(48_000), &self.shared) {
                Ok(out) => self.out = Some(out),
                Err(e) => {
                    self.fail(0, e);
                    self.song = None;
                    self.shared.ended.store(true, Relaxed);
                    return false;
                }
            }
        }
        let Some(out) = &self.out else { return false };
        // Counted first: the card may be done with it before we are back.
        self.shared.sent.fetch_add(1, Relaxed);
        match out.pieces.try_send(piece) {
            Ok(()) => return true,
            Err(TrySendError::Full(p)) => self.held = Some(p),
            Err(TrySendError::Disconnected(_)) => self.shared.broken.store(true, Relaxed),
        }
        self.shared.sent.fetch_sub(1, Relaxed);
        false
    }

    /// The song that is decoded has come to its end.
    fn after(&mut self) -> bool {
        if let Some(next) = self.next.take() {
            // One that cannot be opened is left to the window, when this one is over.
            if let Some(new) = self.open(&next, 0.0) {
                self.song = Some(new);
                self.before = self.playing.replace(next);
                return true;
            }
        }
        if self.shared.empty() {
            self.song = None;
            self.shared.ended.store(true, Relaxed);
        }
        false
    }

    /// The card's thread is gone, and with it what it had not played.
    fn close(&mut self) {
        self.out = None;
        self.shared.done.store(self.shared.sent.load(Relaxed), Relaxed);
    }

    fn piece(&mut self) -> Option<Piece> {
        let (song, d) = self.song.as_mut()?;
        let song = *song;
        let mut samples = Vec::with_capacity(PIECE * 2 + 4096);
        let mut from = None;
        let mut problem = None;
        while samples.len() < PIECE * 2 {
            match d.next() {
                Ok(Some((at, s))) => {
                    from.get_or_insert(at);
                    samples.extend(s);
                }
                Ok(None) => break,
                Err(e) => {
                    problem = Some(e);
                    break;
                }
            }
        }
        if let Some(e) = problem
            && samples.is_empty()
        {
            self.fail(song, e);
        }
        Some(Piece { turn: self.shared.turn.load(Relaxed), song, at: from?, samples })
    }

    /// Let go of the sound card when it has been silent for a while.
    fn rest(&mut self) {
        let silent = self.shared.paused.load(Relaxed) || (self.song.is_none() && self.held.is_none());
        if !silent || self.out.is_none() {
            self.still = None;
            return;
        }
        if self.still.get_or_insert_with(Instant::now).elapsed() < REST {
            return;
        }
        self.turn();
        self.close();
        (self.song, self.still) = (None, None);
    }
}

fn card(rate: u32, shared: &Arc<Shared>) -> Result<Out, String> {
    let wanted = NonZeroU32::new(rate).ok_or("no rate")?;
    // PipeWire takes every rate, and does the conversion well. A bare sound
    // card may not: then it gets its own, and rodio converts.
    let device = || {
        let d = DeviceSinkBuilder::from_default_device().map_err(|e| e.to_string())?;
        Ok::<_, String>(d.with_error_callback(errors(shared)))
    };
    let mut sink = device()?
        .with_channels(const { NonZeroU16::new(2).unwrap() })
        .with_sample_rate(wanted)
        .open_stream()
        .or_else(|e| device().map_or(Err(e), |d| d.open_stream()))
        .map_err(|e| e.to_string())?;
    sink.log_on_drop(false);
    let (pieces, rx) = mpsc::sync_channel(WAITING);
    sink.mixer().add(feed(rx, shared.clone(), rate));
    Ok(Out { _sink: sink, pieces, rate })
}

/// Notices when the sound card goes away.
fn errors(shared: &Arc<Shared>) -> impl FnMut(rodio::cpal::Error) + Send + 'static {
    use rodio::cpal::ErrorKind::{DeviceNotAvailable, HostUnavailable, StreamInvalidated};
    let shared = shared.clone();
    move |e| {
        // A gap in the sound is not worth beginning again for.
        if matches!(e.kind(), DeviceNotAvailable | HostUnavailable | StreamInvalidated) {
            shared.broken.store(true, Relaxed);
        }
    }
}

fn feed(pieces: Receiver<Piece>, shared: Arc<Shared>, rate: u32) -> Feed {
    Feed { pieces, shared, rate, now: None, place: 0, given: 0, gain: 0.0, wanted: 0.0, still: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(turn: u64, song: u64, at: f64, frames: usize) -> Piece {
        Piece { turn, song, at, samples: [1.0, -1.0].repeat(frames) }
    }

    fn loud() -> Arc<Shared> {
        let s = Arc::new(Shared::default());
        s.volume.store(1.0_f32.to_bits(), Relaxed);
        s
    }

    #[test]
    fn pieces_follow_each_other() {
        let (s, (tx, rx)) = (loud(), mpsc::channel());
        let mut f = feed(rx, s.clone(), 1000);
        for p in [piece(0, 1, 0.0, 700), piece(0, 2, 5.0, 300)] {
            s.sent.fetch_add(1, Relaxed);
            tx.send(p).unwrap();
        }
        let first: Vec<f32> = f.by_ref().take(1400).collect();
        assert!(first[0].abs() < 0.1 && first[1300] == 1.0 && first[1301] == -1.0);
        assert_eq!(s.song.load(Relaxed), 2);
        assert_eq!(f64::from_bits(s.at.load(Relaxed)), 5.0);
        assert!(!s.empty());
        assert!(f.by_ref().take(600).all(|v| v.abs() == 1.0));
        assert!(s.empty());
        assert!(f.take(100).all(|v| v == 0.0));
    }

    #[test]
    fn pausing_fades_and_keeps_the_place() {
        let (s, (tx, rx)) = (loud(), mpsc::channel());
        let mut f = feed(rx, s.clone(), 1000);
        tx.send(piece(0, 1, 0.0, 4096)).unwrap();
        f.by_ref().take(1024).for_each(drop);
        s.paused.store(true, Relaxed);
        let fading: Vec<f32> = f.by_ref().take(1024).collect();
        assert!(fading.windows(3).all(|w| (w[0].abs() - w[2].abs()).abs() < 0.05), "a click");
        let place = f.place;
        assert!(f.by_ref().take(5000).all(|v| v == 0.0));
        assert!(f.place - place <= 512);
        s.paused.store(false, Relaxed);
        let back: Vec<f32> = f.by_ref().skip_while(|v| *v == 0.0).take(200).collect();
        // The left one is still the left one.
        assert_eq!(f.given % 2, 0);
        assert!(back.chunks(2).all(|c| c[0] * c[1] < 0.0));
    }

    #[test]
    fn a_jump_throws_away_what_waits() {
        let (s, (tx, rx)) = (loud(), mpsc::channel());
        let mut f = feed(rx, s.clone(), 1000);
        for p in [piece(0, 1, 0.0, 4096), piece(0, 1, 4.0, 4096), piece(1, 1, 60.0, 4096)] {
            s.sent.fetch_add(1, Relaxed);
            tx.send(p).unwrap();
        }
        f.by_ref().take(512).for_each(drop);
        s.turn.store(1, Relaxed);
        f.by_ref().take(513).for_each(drop);
        assert!(f64::from_bits(s.at.load(Relaxed)) >= 60.0);
        assert_eq!(s.done.load(Relaxed), 2);
    }
}
