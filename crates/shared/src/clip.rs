//! The clipboard, without a window: what is copied can be watched, and what
//! is put there stays after the program has closed.
//!
//! COSMIC speaks ext-data-control-v1, older compositors the wlroots protocol
//! that it grew out of. They are the same apart from the names.

use std::{
    io::{self, BufRead, Read, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::process::CommandExt,
    },
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use rustix::event::{PollFd, PollFlags, poll};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_seat},
};
use wayland_protocols::ext::data_control::v1::client as ext;
use wayland_protocols_wlr::data_control::v1::client as wlr;

/// The kinds of data something is copied as, each with its bytes.
pub type Data = Vec<(String, Arc<[u8]>)>;

pub const TEXT: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];
/// Password managers say with this that what they copy is a secret.
pub const HINT: &str = "x-kde-passwordManagerHint";

pub fn text(s: &str) -> Data {
    let bytes: Arc<[u8]> = s.as_bytes().into();
    TEXT.iter().map(|m| (m.to_string(), bytes.clone())).collect()
}

pub fn png(bytes: Vec<u8>) -> Data {
    vec![("image/png".into(), bytes.into())]
}

// --- both protocols ---------------------------------------------------------------

#[derive(Clone)]
enum Manager {
    Ext(ext::ext_data_control_manager_v1::ExtDataControlManagerV1),
    Wlr(wlr::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1),
}

enum Device {
    Ext(ext::ext_data_control_device_v1::ExtDataControlDeviceV1),
    Wlr(wlr::zwlr_data_control_device_v1::ZwlrDataControlDeviceV1),
}

#[derive(Clone, PartialEq)]
enum RawOffer {
    Ext(ext::ext_data_control_offer_v1::ExtDataControlOfferV1),
    Wlr(wlr::zwlr_data_control_offer_v1::ZwlrDataControlOfferV1),
}

impl RawOffer {
    fn destroy(&self) {
        match self {
            RawOffer::Ext(o) => o.destroy(),
            RawOffer::Wlr(o) => o.destroy(),
        }
    }
}

enum Source {
    Ext(ext::ext_data_control_source_v1::ExtDataControlSourceV1),
    Wlr(wlr::zwlr_data_control_source_v1::ZwlrDataControlSourceV1),
}

impl Source {
    fn destroy(&self) {
        match self {
            Source::Ext(s) => s.destroy(),
            Source::Wlr(s) => s.destroy(),
        }
    }

    fn is(&self, id: &wayland_client::backend::ObjectId) -> bool {
        match self {
            Source::Ext(s) => s.id() == *id,
            Source::Wlr(s) => s.id() == *id,
        }
    }
}

/// What is on the clipboard now, from another program.
pub struct Offer {
    raw: RawOffer,
    conn: Connection,
    pub kinds: Vec<String>,
}

impl Offer {
    pub fn has(&self, kind: &str) -> bool {
        self.kinds.iter().any(|k| k == kind)
    }

    /// Ask for the data. The answer is read from the pipe with [`read_all`],
    /// which can be done later and in another thread.
    pub fn receive(&self, kind: &str) -> io::Result<OwnedFd> {
        let (read, write) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)?;
        match &self.raw {
            RawOffer::Ext(o) => o.receive(kind.into(), write.as_fd()),
            RawOffer::Wlr(o) => o.receive(kind.into(), write.as_fd()),
        }
        drop(write);
        self.conn.flush().map_err(io::Error::other)?;
        Ok(read)
    }
}

impl Drop for Offer {
    fn drop(&mut self) {
        self.raw.destroy();
        let _ = self.conn.flush();
    }
}

/// Everything that comes through the pipe, but not more than `most` bytes
/// and not longer than `wait` between two pieces: the other program may hang.
pub fn read_all(pipe: OwnedFd, most: usize, wait: Duration) -> io::Result<Vec<u8>> {
    let mut file = std::fs::File::from(pipe);
    let mut all = Vec::new();
    let mut piece = vec![0; 64 * 1024];
    loop {
        if !readable(&[&file], Some(wait))?[0] {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match file.read(&mut piece)? {
            0 => return Ok(all),
            n => all.extend_from_slice(&piece[..n]),
        }
        if all.len() > most {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
    }
}

/// Wait until one of them can be read.
fn readable(fds: &[&dyn AsFd], wait: Option<Duration>) -> io::Result<Vec<bool>> {
    let end = wait.map(|w| Instant::now() + w);
    loop {
        let mut polled: Vec<PollFd> = fds.iter().map(|f| PollFd::from_borrowed_fd(f.as_fd(), PollFlags::IN)).collect();
        let left = end.map(|e| {
            let left = e.saturating_duration_since(Instant::now());
            rustix::event::Timespec { tv_sec: left.as_secs() as _, tv_nsec: left.subsec_nanos() as _ }
        });
        match poll(&mut polled, left.as_ref()) {
            Ok(_) => return Ok(polled.iter().map(|p| !p.revents().is_empty()).collect()),
            Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
}

pub enum Event {
    /// Another program copied something, or something was there from the start.
    Copied(Offer),
    /// The clipboard is empty.
    Cleared,
    /// What this program had put there was replaced.
    Lost,
}

struct State {
    seat: Option<wl_seat::WlSeat>,
    /// Offers whose kinds are still being told.
    coming: Vec<(RawOffer, Vec<String>)>,
    events: Vec<Event>,
    conn: Connection,
    ours: Option<(Source, Arc<Data>)>,
    /// The kind of data that marks our own offers.
    mark: String,
    finished: bool,
}

pub struct Clip {
    queue: EventQueue<State>,
    state: State,
    manager: Manager,
    device: Device,
    wake: std::os::unix::net::UnixStream,
    commands: mpsc::Receiver<Data>,
    sender: Sender,
}

/// Puts things on the clipboard from other threads.
#[derive(Clone)]
pub struct Sender {
    commands: mpsc::Sender<Data>,
    wake: Arc<Mutex<std::os::unix::net::UnixStream>>,
}

impl Sender {
    pub fn set(&self, data: Data) {
        let _ = self.commands.send(data);
        let _ = self.wake.lock().unwrap_or_else(|e| e.into_inner()).write_all(&[1]);
    }
}

impl Clip {
    pub fn connect() -> Result<Self, String> {
        let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let q = queue.handle();
        let manager = globals
            .bind(&q, 1..=1, ())
            .map(Manager::Ext)
            .or_else(|_| globals.bind(&q, 1..=2, ()).map(Manager::Wlr))
            .map_err(|_| "the compositor has no data-control protocol".to_string())?;
        let seat: wl_seat::WlSeat = globals.bind(&q, 1..=1, ()).map_err(|e| e.to_string())?;
        let device = match &manager {
            Manager::Ext(m) => Device::Ext(m.get_data_device(&seat, &q, ())),
            Manager::Wlr(m) => Device::Wlr(m.get_data_device(&seat, &q, ())),
        };
        let mut state = State {
            seat: Some(seat),
            coming: Vec::new(),
            events: Vec::new(),
            conn,
            ours: None,
            mark: format!("application/x-ai-clip-{}", std::process::id()),
            finished: false,
        };
        queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        let (wake, other) = std::os::unix::net::UnixStream::pair().map_err(|e| e.to_string())?;
        wake.set_nonblocking(true).map_err(|e| e.to_string())?;
        let (tx, commands) = mpsc::channel();
        let sender = Sender { commands: tx, wake: Arc::new(Mutex::new(other)) };
        Ok(Self { queue, state, manager, device, wake, commands, sender })
    }

    pub fn sender(&self) -> Sender {
        self.sender.clone()
    }

    /// Put this on the clipboard. It stays for as long as [`Clip::run`] runs.
    pub fn set(&mut self, data: Data) {
        let q = self.queue.handle();
        let kinds = data.iter().map(|(k, _)| k.clone()).chain([self.state.mark.clone()]);
        let source = match &self.manager {
            Manager::Ext(m) => {
                let s = m.create_data_source(&q, ());
                kinds.for_each(|k| s.offer(k));
                Source::Ext(s)
            }
            Manager::Wlr(m) => {
                let s = m.create_data_source(&q, ());
                kinds.for_each(|k| s.offer(k));
                Source::Wlr(s)
            }
        };
        match (&self.device, &source) {
            (Device::Ext(d), Source::Ext(s)) => d.set_selection(Some(s)),
            (Device::Wlr(d), Source::Wlr(s)) => d.set_selection(Some(s)),
            _ => {}
        }
        if let Some((old, _)) = self.state.ours.replace((source, Arc::new(data))) {
            old.destroy();
        }
        let _ = self.state.conn.flush();
    }

    /// Wait for what happens, until `each` says false or the session ends.
    pub fn run(mut self, mut each: impl FnMut(Event) -> bool) -> Result<(), String> {
        loop {
            self.queue.dispatch_pending(&mut self.state).map_err(|e| e.to_string())?;
            for e in std::mem::take(&mut self.state.events) {
                if !each(e) {
                    return Ok(());
                }
            }
            if self.state.finished {
                return Err("the compositor closed the clipboard".into());
            }
            self.state.conn.flush().map_err(|e| e.to_string())?;
            let Some(guard) = self.queue.prepare_read() else { continue };
            let ready = readable(&[&guard.connection_fd(), &self.wake], None).map_err(|e| e.to_string())?;
            if ready[0] {
                match guard.read() {
                    Ok(_) => {}
                    Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e.to_string()),
                }
            } else {
                drop(guard);
            }
            if ready[1] {
                while matches!(self.wake.read(&mut [0; 64]), Ok(n) if n > 0) {}
                while let Ok(data) = self.commands.try_recv() {
                    self.set(data);
                }
            }
        }
    }
}

impl State {
    fn selection(&mut self, offer: Option<RawOffer>) {
        let Some(raw) = offer else {
            self.events.push(Event::Cleared);
            return;
        };
        let at = self.coming.iter().position(|(o, _)| *o == raw);
        let kinds = at.map(|i| self.coming.swap_remove(i).1).unwrap_or_default();
        if kinds.contains(&self.mark) {
            raw.destroy();
        } else {
            self.events.push(Event::Copied(Offer { raw, conn: self.conn.clone(), kinds }));
        }
    }

    /// What is marked with the pointer is of no interest.
    fn primary(&mut self, offer: Option<RawOffer>) {
        if let Some(raw) = offer {
            self.coming.retain(|(o, _)| *o != raw);
            raw.destroy();
        }
    }

    fn send(&self, id: &wayland_client::backend::ObjectId, kind: &str, fd: OwnedFd) {
        let Some((source, data)) = &self.ours else { return };
        if !source.is(id) {
            return;
        }
        if let Some((_, bytes)) = data.iter().find(|(k, _)| k == kind) {
            let bytes = bytes.clone();
            // The one who reads may be slow, or never read at all.
            std::thread::spawn(move || std::fs::File::from(fd).write_all(&bytes));
        }
    }

    fn cancelled(&mut self, id: &wayland_client::backend::ObjectId) {
        if self.ours.as_ref().is_some_and(|(s, _)| s.is(id)) {
            if let Some((s, _)) = self.ours.take() {
                s.destroy();
            }
            self.events.push(Event::Lost);
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(_: &mut Self, _: &wl_seat::WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

macro_rules! protocol {
    ($which:ident, $module:ident, $manager:ident::$Manager:ident, $device:ident::$Device:ident,
     $offer:ident::$Offer:ident, $source:ident::$Source:ident) => {
        impl Dispatch<$module::$manager::$Manager, ()> for State {
            fn event(
                _: &mut Self, _: &$module::$manager::$Manager, _: $module::$manager::Event, _: &(), _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }

        impl Dispatch<$module::$device::$Device, ()> for State {
            fn event(
                state: &mut Self, _: &$module::$device::$Device, event: $module::$device::Event, _: &(),
                _: &Connection, _: &QueueHandle<Self>,
            ) {
                use $module::$device::Event;
                match event {
                    Event::DataOffer { id } => state.coming.push((RawOffer::$which(id), Vec::new())),
                    Event::Selection { id } => state.selection(id.map(RawOffer::$which)),
                    Event::PrimarySelection { id } => state.primary(id.map(RawOffer::$which)),
                    Event::Finished => state.finished = true,
                    _ => {}
                }
            }

            wayland_client::event_created_child!(State, $module::$device::$Device, [
                $module::$device::EVT_DATA_OFFER_OPCODE => ($module::$offer::$Offer, ()),
            ]);
        }

        impl Dispatch<$module::$offer::$Offer, ()> for State {
            fn event(
                state: &mut Self, offer: &$module::$offer::$Offer, event: $module::$offer::Event, _: &(),
                _: &Connection, _: &QueueHandle<Self>,
            ) {
                if let $module::$offer::Event::Offer { mime_type } = event
                    && let Some((_, kinds)) =
                        state.coming.iter_mut().find(|(o, _)| matches!(o, RawOffer::$which(o) if o == offer))
                {
                    kinds.push(mime_type);
                }
            }
        }

        impl Dispatch<$module::$source::$Source, ()> for State {
            fn event(
                state: &mut Self, source: &$module::$source::$Source, event: $module::$source::Event, _: &(),
                _: &Connection, _: &QueueHandle<Self>,
            ) {
                match event {
                    $module::$source::Event::Send { mime_type, fd } => state.send(&source.id(), &mime_type, fd),
                    $module::$source::Event::Cancelled => state.cancelled(&source.id()),
                    _ => {}
                }
            }
        }
    };
}

protocol!(Ext, ext, ext_data_control_manager_v1::ExtDataControlManagerV1,
          ext_data_control_device_v1::ExtDataControlDeviceV1, ext_data_control_offer_v1::ExtDataControlOfferV1,
          ext_data_control_source_v1::ExtDataControlSourceV1);
protocol!(Wlr, wlr, zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
          zwlr_data_control_device_v1::ZwlrDataControlDeviceV1, zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
          zwlr_data_control_source_v1::ZwlrDataControlSourceV1);

impl Drop for Clip {
    fn drop(&mut self) {
        if let Some(seat) = self.state.seat.take()
            && seat.version() >= 5
        {
            seat.release();
        }
        let _ = self.state.conn.flush();
    }
}

// --- copying from a program that closes -----------------------------------------------

/// The word on the command line that makes a program hold the clipboard.
const HOLD: &str = "--hold-clipboard";

/// Copy, and let a small process of its own hold it until something else is
/// copied: on Wayland the data is otherwise gone when the window closes.
/// The program's main must call [`held`] first.
pub fn copy(data: &Data) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(me)
        .arg(HOLD)
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut to = child.stdin.take().ok_or("no pipe")?;
    let sent = pack(data, &mut to);
    drop(to);
    let mut answer = String::new();
    let from = child.stdout.take().ok_or("no pipe")?;
    let heard = io::BufReader::new(from).read_line(&mut answer);
    std::thread::spawn(move || child.wait());
    match (sent, heard, answer.trim()) {
        (_, Ok(_), "ok") => Ok(()),
        (_, Ok(_), why) if !why.is_empty() => Err(why.to_string()),
        (Err(e), ..) | (_, Err(e), _) => Err(e.to_string()),
        _ => Err("the clipboard process ended".into()),
    }
}

/// First in every main: true when this process was only there to hold the
/// clipboard, and is done with it.
pub fn held() -> bool {
    if std::env::args().nth(1).as_deref() != Some(HOLD) {
        return false;
    }
    let ready = unpack(&mut io::stdin().lock()).map_err(|e| e.to_string()).and_then(|data| {
        let mut clip = Clip::connect()?;
        clip.set(data);
        clip.queue.roundtrip(&mut clip.state).map_err(|e| e.to_string())?;
        Ok(clip)
    });
    match ready {
        Ok(clip) => {
            println!("ok");
            // Its own copy is told of too, but never as another program's.
            let _ = clip.run(|e| !matches!(e, Event::Lost));
        }
        Err(e) => println!("{e}"),
    }
    true
}

fn pack(data: &Data, to: &mut impl Write) -> io::Result<()> {
    // Text is the same bytes under several names: send them once.
    let mut parts: Vec<(&Arc<[u8]>, Vec<&str>)> = Vec::new();
    for (kind, bytes) in data {
        match parts.iter_mut().find(|(b, _)| Arc::ptr_eq(b, bytes)) {
            Some((_, kinds)) => kinds.push(kind),
            None => parts.push((bytes, vec![kind])),
        }
    }
    for (bytes, kinds) in parts {
        writeln!(to, "{}\t{}", bytes.len(), kinds.join("\t"))?;
        to.write_all(bytes)?;
    }
    Ok(())
}

fn unpack(from: &mut impl BufRead) -> io::Result<Data> {
    let mut data = Data::new();
    loop {
        let mut line = String::new();
        if from.read_line(&mut line)? == 0 {
            return Ok(data);
        }
        let mut words = line.trim_end_matches('\n').split('\t');
        let n: usize = words.next().and_then(|n| n.parse().ok()).ok_or(io::ErrorKind::InvalidData)?;
        let mut bytes = Vec::new();
        if from.take(n as u64).read_to_end(&mut bytes)? != n {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let bytes: Arc<[u8]> = bytes.into();
        data.extend(words.map(|k| (k.to_string(), bytes.clone())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_and_unpacked() {
        let mut data = text("rad ett\nrad två\t!");
        data.extend(png(vec![0, 10, 255]));
        let mut wire = Vec::new();
        pack(&data, &mut wire).unwrap();
        // The text only once
        assert!(wire.len() < 200);
        assert_eq!(unpack(&mut wire.as_slice()).unwrap(), data);
        assert!(unpack(&mut &b"9\ttext/plain\nkort"[..]).is_err());
    }

    #[test]
    fn a_program_that_hangs_or_floods() {
        let (r, w) = rustix::pipe::pipe().unwrap();
        assert_eq!(read_all(r, 10, Duration::from_millis(30)).unwrap_err().kind(), io::ErrorKind::TimedOut);
        drop(w);
        let (r, w) = rustix::pipe::pipe().unwrap();
        std::fs::File::from(w).write_all(&[7; 100]).unwrap();
        assert!(read_all(r, 10, Duration::from_secs(1)).is_err());
        let (r, w) = rustix::pipe::pipe().unwrap();
        std::fs::File::from(w).write_all(b"hej").unwrap();
        assert_eq!(read_all(r, 10, Duration::from_secs(1)).unwrap(), b"hej");
    }
}
