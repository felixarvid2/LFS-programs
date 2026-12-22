//! Pictures of the screens and the windows, straight from the compositor
//! (ext-image-copy-capture-v1, which cosmic-comp speaks). They are taken
//! before anything of this program is shown, so menus that are open are seen.

use std::{
    os::fd::{AsFd, OwnedFd},
    time::{Duration, Instant},
};

use image::{RgbaImage, imageops};
use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::{MemfdFlags, ftruncate, memfd_create},
    mm::{MapFlags, ProtFlags, mmap, munmap},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool},
};
use wayland_protocols::ext::{
    foreign_toplevel_list::v1::client::{
        ext_foreign_toplevel_handle_v1::{self as handle, ExtForeignToplevelHandleV1},
        ext_foreign_toplevel_list_v1::{self as list, ExtForeignToplevelListV1},
    },
    image_capture_source::v1::client::{
        ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
        ext_image_capture_source_v1::ExtImageCaptureSourceV1,
        ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1},
        ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
        ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1},
    },
};

/// The compositor answers in a few milliseconds. This long is a hang.
const WAIT: Duration = Duration::from_secs(3);

/// One screen, as it is seen.
#[derive(Debug, Clone)]
pub struct Screen {
    /// "eDP-1"
    pub name: String,
    pub image: RgbaImage,
}

#[derive(Debug, Clone)]
pub struct Window {
    pub title: String,
    pub app: String,
    pub image: RgbaImage,
}

#[derive(Default)]
struct Output {
    name: String,
}

struct Toplevel {
    handle: ExtForeignToplevelHandleV1,
    title: String,
    app: String,
    closed: bool,
}

/// One picture on its way.
#[derive(Default)]
struct Shot {
    size: (u32, u32),
    formats: Vec<wl_shm::Format>,
    /// The size and the formats are known.
    known: bool,
    transform: Option<wl_output::Transform>,
    ready: bool,
    failed: bool,
}

#[derive(Default)]
struct State {
    outputs: Vec<(wl_output::WlOutput, Output)>,
    windows: Vec<Toplevel>,
    shots: Vec<Shot>,
}

pub struct Camera {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
    shm: wl_shm::WlShm,
    copy: ExtImageCopyCaptureManagerV1,
    of_output: ExtOutputImageCaptureSourceManagerV1,
    of_window: Option<ExtForeignToplevelImageCaptureSourceManagerV1>,
}

impl Camera {
    pub fn open() -> Result<Self, String> {
        let connection = Connection::connect_to_env().map_err(|e| e.to_string())?;
        let (globals, mut queue) = registry_queue_init::<State>(&connection).map_err(|e| e.to_string())?;
        let q = queue.handle();
        let missing = |e: wayland_client::globals::BindError| format!("the compositor cannot give pictures of the screen ({e})");
        let shm = globals.bind(&q, 1..=1, ()).map_err(missing)?;
        let copy = globals.bind(&q, 1..=1, ()).map_err(missing)?;
        let of_output = globals.bind(&q, 1..=1, ()).map_err(missing)?;
        let of_window = globals.bind(&q, 1..=1, ()).ok();
        let mut state = State::default();
        let outputs = globals.contents().with_list(|all| {
            all.iter().filter(|g| g.interface == "wl_output").map(|g| (g.name, g.version.min(4))).collect::<Vec<_>>()
        });
        for (name, version) in outputs {
            let output = globals.registry().bind(name, version, &q, state.outputs.len());
            state.outputs.push((output, Output::default()));
        }
        if of_window.is_some() {
            let _: Option<ExtForeignToplevelListV1> = globals.bind(&q, 1..=1, ()).ok();
        }
        // Once for the list, once for what is told about each of them.
        for _ in 0..2 {
            queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        }
        Ok(Self { connection, queue, state, shm, copy, of_output, of_window })
    }

    /// Wait until it is so, or give up.
    fn until(&mut self, done: impl Fn(&State) -> bool) -> Result<(), String> {
        let end = Instant::now() + WAIT;
        loop {
            self.queue.dispatch_pending(&mut self.state).map_err(|e| e.to_string())?;
            if done(&self.state) {
                return Ok(());
            }
            self.connection.flush().map_err(|e| e.to_string())?;
            let Some(read) = self.queue.prepare_read() else { continue };
            let left = end.saturating_duration_since(Instant::now());
            let time = rustix::event::Timespec::try_from(left).map_err(|e| e.to_string())?;
            let fd = read.connection_fd();
            let n = poll(&mut [PollFd::new(&fd, PollFlags::IN)], Some(&time)).unwrap_or(0);
            if left.is_zero() || (n == 0 && Instant::now() >= end) {
                return Err("the compositor does not answer".into());
            }
            if n > 0 {
                read.read().map_err(|e| e.to_string())?;
            }
        }
    }

    pub fn screens(&mut self) -> Result<Vec<Screen>, String> {
        let q = self.queue.handle();
        let sources: Vec<_> =
            self.state.outputs.iter().map(|(o, _)| self.of_output.create_source(o, &q, ())).collect();
        let images = self.take(&sources)?;
        let names = self.state.outputs.iter().map(|(_, o)| o.name.clone());
        let all: Vec<Screen> = names
            .zip(images)
            .filter_map(|(name, image)| image.map(|image| Screen { name, image }))
            .collect();
        if all.is_empty() { Err("no screen could be photographed".into()) } else { Ok(all) }
    }

    /// The windows, also those that are behind others.
    pub fn windows(&mut self) -> Vec<Window> {
        let Some(manager) = &self.of_window else { return Vec::new() };
        let q = self.queue.handle();
        self.state.windows.retain(|w| !w.closed);
        let sources: Vec<_> = self.state.windows.iter().map(|w| manager.create_source(&w.handle, &q, ())).collect();
        let names: Vec<_> = self.state.windows.iter().map(|w| (w.title.clone(), w.app.clone())).collect();
        let images = self.take(&sources).unwrap_or_default();
        names
            .into_iter()
            .zip(images)
            .filter_map(|((title, app), image)| image.map(|image| Window { title, app, image }))
            .collect()
    }

    /// One picture of each source, all asked for at the same time.
    fn take(&mut self, sources: &[ExtImageCaptureSourceV1]) -> Result<Vec<Option<RgbaImage>>, String> {
        let q = self.queue.handle();
        self.state.shots = sources.iter().map(|_| Shot::default()).collect();
        let sessions: Vec<_> = sources
            .iter()
            .enumerate()
            .map(|(i, s)| self.copy.create_session(s, Options::empty(), &q, i))
            .collect();
        self.until(|s| s.shots.iter().all(|s| s.known || s.failed))?;
        let mut memory = Vec::new();
        for (i, session) in sessions.iter().enumerate() {
            let shot = &mut self.state.shots[i];
            let (w, h) = shot.size;
            let format = shot.formats.iter().copied().filter(|f| order(*f).is_some()).min_by_key(|f| *f != wl_shm::Format::Xrgb8888);
            let Some(format) = format.filter(|_| w > 0 && h > 0 && !shot.failed) else {
                shot.failed = true;
                memory.push(None);
                continue;
            };
            let m = Memory::new(w, h).map_err(|e| e.to_string())?;
            let pool = self.shm.create_pool(m.fd.as_fd(), m.len as i32, &q, ());
            let buffer = pool.create_buffer(0, w as i32, h as i32, w as i32 * 4, format, &q, ());
            pool.destroy();
            let frame = session.create_frame(&q, i);
            frame.attach_buffer(&buffer);
            frame.damage_buffer(0, 0, w as i32, h as i32);
            frame.capture();
            memory.push(Some((m, buffer, frame, format)));
        }
        // What does not come in time is left out, the rest is still good.
        let waited = self.until(|s| s.shots.iter().all(|s| s.ready || s.failed));
        let mut all = Vec::new();
        for (i, m) in memory.into_iter().enumerate() {
            let Some((m, buffer, frame, format)) = m else {
                all.push(None);
                continue;
            };
            let shot = &self.state.shots[i];
            let image = shot.ready.then(|| turned(m.image(shot.size, format), shot.transform));
            frame.destroy();
            buffer.destroy();
            all.push(image);
        }
        sessions.iter().for_each(ExtImageCopyCaptureSessionV1::destroy);
        sources.iter().for_each(ExtImageCaptureSourceV1::destroy);
        let _ = self.connection.flush();
        if all.iter().all(Option::is_none) {
            waited?;
        }
        Ok(all)
    }
}

/// Where red, green and blue are among the four bytes, and if the fourth says
/// how much can be seen through it.
fn order(f: wl_shm::Format) -> Option<([usize; 3], bool)> {
    match f {
        wl_shm::Format::Xrgb8888 => Some(([2, 1, 0], false)),
        wl_shm::Format::Argb8888 => Some(([2, 1, 0], true)),
        wl_shm::Format::Xbgr8888 => Some(([0, 1, 2], false)),
        wl_shm::Format::Abgr8888 => Some(([0, 1, 2], true)),
        _ => None,
    }
}

/// Memory that the compositor draws in.
struct Memory {
    fd: OwnedFd,
    at: *mut std::ffi::c_void,
    len: usize,
}

impl Memory {
    fn new(w: u32, h: u32) -> std::io::Result<Self> {
        let len = w as usize * h as usize * 4;
        if len > i32::MAX as usize {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let fd = memfd_create("ai-screenshot", MemfdFlags::CLOEXEC)?;
        ftruncate(&fd, len as u64)?;
        // SAFETY: a new mapping of a file of this length, which nobody else resizes.
        let at = unsafe { mmap(std::ptr::null_mut(), len, ProtFlags::READ, MapFlags::SHARED, &fd, 0)? };
        Ok(Self { fd, at, len })
    }

    fn image(&self, (w, h): (u32, u32), format: wl_shm::Format) -> RgbaImage {
        // SAFETY: the mapping has this length and lives as long as self; the
        // compositor has said that it is done with it.
        let data = unsafe { std::slice::from_raw_parts(self.at.cast::<u8>(), self.len) };
        let ([r, g, b], alpha) = order(format).unwrap_or(([2, 1, 0], false));
        let mut out = Vec::with_capacity(self.len);
        for p in data.chunks_exact(4) {
            let a = if alpha { p[3] } else { 255 };
            // Colours are multiplied by the alpha on Wayland.
            let c = |v: u8| if a == 0 || a == 255 { v } else { (u32::from(v) * 255 / u32::from(a)).min(255) as u8 };
            out.extend([c(p[r]), c(p[g]), c(p[b]), a]);
        }
        RgbaImage::from_raw(w, h, out).unwrap_or_default()
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: the mapping from `new`, which is used by nobody after this.
        let _ = unsafe { munmap(self.at, self.len) };
    }
}

/// Upright, when the screen is turned.
fn turned(image: RgbaImage, t: Option<wl_output::Transform>) -> RgbaImage {
    use wl_output::Transform as T;
    match t.unwrap_or(T::Normal) {
        T::_90 => imageops::rotate90(&image),
        T::_180 => imageops::rotate180(&image),
        T::_270 => imageops::rotate270(&image),
        T::Flipped => imageops::flip_horizontal(&image),
        T::Flipped90 => imageops::flip_horizontal(&imageops::rotate90(&image)),
        T::Flipped180 => imageops::flip_vertical(&image),
        T::Flipped270 => imageops::flip_horizontal(&imageops::rotate270(&image)),
        _ => image,
    }
}

// --- what the compositor says -------------------------------------------------------

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, usize> for State {
    fn event(
        s: &mut Self, _: &wl_output::WlOutput, e: wl_output::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = e {
            s.outputs[*i].1.name = name;
        }
    }
}

impl Dispatch<ExtForeignToplevelListV1, ()> for State {
    fn event(
        s: &mut Self, _: &ExtForeignToplevelListV1, e: list::Event, (): &(), _: &Connection, _: &QueueHandle<Self>,
    ) {
        if let list::Event::Toplevel { toplevel } = e {
            s.windows.push(Toplevel { handle: toplevel, title: String::new(), app: String::new(), closed: false });
        }
    }

    event_created_child!(State, ExtForeignToplevelListV1, [
        list::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for State {
    fn event(
        s: &mut Self, h: &ExtForeignToplevelHandleV1, e: handle::Event, (): &(), _: &Connection, _: &QueueHandle<Self>,
    ) {
        let Some(w) = s.windows.iter_mut().find(|w| w.handle.id() == h.id()) else { return };
        match e {
            handle::Event::Title { title } => w.title = title,
            handle::Event::AppId { app_id } => w.app = app_id,
            handle::Event::Closed => w.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, usize> for State {
    fn event(
        s: &mut Self, _: &ExtImageCopyCaptureSessionV1, e: session::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>,
    ) {
        let Some(shot) = s.shots.get_mut(*i) else { return };
        match e {
            session::Event::BufferSize { width, height } if !shot.known => shot.size = (width, height),
            session::Event::ShmFormat { format: WEnum::Value(f) } if !shot.known => shot.formats.push(f),
            session::Event::Done => shot.known = true,
            session::Event::Stopped => shot.failed = !shot.ready,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, usize> for State {
    fn event(
        s: &mut Self, _: &ExtImageCopyCaptureFrameV1, e: frame::Event, i: &usize, _: &Connection, _: &QueueHandle<Self>,
    ) {
        let Some(shot) = s.shots.get_mut(*i) else { return };
        match e {
            frame::Event::Transform { transform: WEnum::Value(t) } => shot.transform = Some(t),
            frame::Event::Ready => shot.ready = true,
            frame::Event::Failed { .. } => shot.failed = true,
            _ => {}
        }
    }
}

delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: ExtImageCopyCaptureManagerV1);
delegate_noop!(State: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(State: ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(State: ExtImageCaptureSourceV1);

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn colours_and_directions() {
        use rustix::mm::mprotect;
        let m = Memory::new(2, 1).unwrap();
        // SAFETY: only this test uses the mapping.
        unsafe {
            mprotect(m.at, m.len, rustix::mm::MprotectFlags::READ | rustix::mm::MprotectFlags::WRITE).unwrap();
            std::ptr::copy_nonoverlapping([10, 20, 30, 0, 50, 0, 0, 128].as_ptr(), m.at.cast::<u8>(), 8);
        }
        let im = m.image((2, 1), wl_shm::Format::Xrgb8888);
        assert_eq!(im.get_pixel(0, 0), &Rgba([30, 20, 10, 255]));
        let im = m.image((2, 1), wl_shm::Format::Abgr8888);
        assert_eq!(im.get_pixel(1, 0), &Rgba([99, 0, 0, 128]));
        assert_eq!(turned(im.clone(), Some(wl_output::Transform::_90)).dimensions(), (1, 2));
        assert_eq!(turned(im, None).dimensions(), (2, 1));
    }
}
