//! The media keys, the panel and everything else that speaks MPRIS: they
//! tell this program what to do, and are told what is playing.

use std::time::Duration;

use ai_shared::words::tr;
use futures::channel::mpsc::UnboundedSender;
use mpris_server::{LoopStatus, Metadata, PlaybackStatus, Player, Time, TrackId};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender as Tell, unbounded_channel};

use crate::{library::cover_file, library::Song, queue::Repeat};

/// The end of the name on the bus.
const NAME: &str = "ai_music";

#[derive(Debug, Clone)]
pub enum Wish {
    Play,
    Pause,
    PlayPause,
    Next,
    Previous,
    Stop,
    /// To this second, or from here.
    Seek(f64),
    Skip(f64),
    Shuffle(bool),
    Repeat(Repeat),
    Volume(f32),
}

/// What the others are told.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub song: Option<std::sync::Arc<Song>>,
    pub playing: bool,
    pub at: f64,
    /// The jump that makes the others ask again how far it has come.
    pub jumped: bool,
    pub next: bool,
    pub previous: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub volume: f32,
}

/// Runs in a thread of its own. Without a bus nothing happens.
pub fn start(wishes: UnboundedSender<Wish>) -> Tell<State> {
    let (tell, told) = unbounded_channel();
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        if let Err(e) = tokio::task::LocalSet::new().block_on(&rt, serve(wishes, told)) {
            eprintln!("ai-music: MPRIS: {e}");
        }
    });
    tell
}

async fn serve(wishes: UnboundedSender<Wish>, mut told: UnboundedReceiver<State>) -> mpris_server::zbus::Result<()> {
    let player = Player::builder(NAME)
        .identity(tr("Musik", "Music"))
        .desktop_entry("lfs.ainative.Music")
        .can_play(true)
        .can_pause(true)
        .can_seek(true)
        .can_control(true)
        .build()
        .await?;
    let on = |w: Wish| {
        let wishes = wishes.clone();
        move |_: &Player| drop(wishes.unbounded_send(w.clone()))
    };
    player.connect_play(on(Wish::Play));
    player.connect_pause(on(Wish::Pause));
    player.connect_play_pause(on(Wish::PlayPause));
    player.connect_next(on(Wish::Next));
    player.connect_previous(on(Wish::Previous));
    player.connect_stop(on(Wish::Stop));
    let w = wishes.clone();
    player.connect_seek(move |_, by| drop(w.unbounded_send(Wish::Skip(by.as_micros() as f64 / 1e6))));
    let w = wishes.clone();
    player.connect_set_position(move |_, _, to| drop(w.unbounded_send(Wish::Seek(to.as_micros() as f64 / 1e6))));
    let w = wishes.clone();
    player.connect_set_shuffle(move |_, on| drop(w.unbounded_send(Wish::Shuffle(on))));
    let w = wishes.clone();
    player.connect_set_volume(move |_, v| drop(w.unbounded_send(Wish::Volume(v.clamp(0.0, 1.0) as f32))));
    player.connect_set_loop_status(move |_, l| {
        let r = match l {
            LoopStatus::None => Repeat::Off,
            LoopStatus::Track => Repeat::One,
            LoopStatus::Playlist => Repeat::All,
        };
        let _ = wishes.unbounded_send(Wish::Repeat(r));
    });
    tokio::task::spawn_local(player.run());

    let mut before: Option<State> = None;
    while let Some(s) = told.recv().await {
        let at = Time::from_micros((s.at * 1e6) as i64);
        player.set_position(at);
        if before.as_ref().map(|b| &b.song) != Some(&s.song) {
            player.set_metadata(metadata(s.song.as_deref())).await?;
        }
        player
            .set_playback_status(match (&s.song, s.playing) {
                (None, _) => PlaybackStatus::Stopped,
                (_, true) => PlaybackStatus::Playing,
                (_, false) => PlaybackStatus::Paused,
            })
            .await?;
        player.set_can_go_next(s.next).await?;
        player.set_can_go_previous(s.previous).await?;
        player.set_shuffle(s.shuffle).await?;
        player.set_volume(f64::from(s.volume)).await?;
        player
            .set_loop_status(match s.repeat {
                Repeat::Off => LoopStatus::None,
                Repeat::All => LoopStatus::Playlist,
                Repeat::One => LoopStatus::Track,
            })
            .await?;
        if s.jumped {
            player.seeked(at).await?;
        }
        before = Some(s);
    }
    Ok(())
}

fn metadata(song: Option<&Song>) -> Metadata {
    let Some(s) = song else { return Metadata::new() };
    let mut m = Metadata::builder()
        .trackid(TrackId::try_from("/lfs/ainative/Music/now").unwrap_or(TrackId::NO_TRACK))
        .title(s.title.as_str())
        .artist([s.artist()])
        .length(Time::from_micros((s.seconds * 1e6) as i64));
    if !s.album.is_empty() {
        m = m.album(s.album.as_str());
    }
    if let Some(c) = s.cover {
        m = m.art_url(format!("file://{}", cover_file(c).display()));
    }
    m.build()
}

/// For the keyboard: `ai-music key play-pause` tells whichever player is
/// playing, or else this one, or else any.
pub fn press(key: &str) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(press_now(key))
}

async fn press_now(key: &str) -> Result<(), String> {
    let method = match key {
        "play-pause" => "PlayPause",
        "play" => "Play",
        "pause" => "Pause",
        "stop" => "Stop",
        "next" => "Next",
        "previous" => "Previous",
        _ => return Err(format!("unknown key: {key}")),
    };
    const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
    const PATH: &str = "/org/mpris/MediaPlayer2";
    let why = |e: zbus::Error| e.to_string();
    let bus = zbus::connection::Builder::session()
        .method_timeout(Duration::from_secs(2))
        .build()
        .await
        .map_err(why)?;
    let dbus = zbus::fdo::DBusProxy::new(&bus).await.map_err(why)?;
    let names = dbus.list_names().await.map_err(|e| e.to_string())?;
    let mut players: Vec<(u8, String)> = Vec::new();
    for n in names.iter().map(|n| n.as_str()).filter(|n| n.starts_with("org.mpris.MediaPlayer2.")) {
        let status = match zbus::Proxy::new(&bus, n.to_string(), PATH, PLAYER).await {
            Ok(p) => p.get_property::<String>("PlaybackStatus").await.unwrap_or_default(),
            Err(_) => String::new(),
        };
        let place = match (status.as_str(), n.ends_with(NAME)) {
            ("Playing", _) => 0,
            ("Paused", true) => 1,
            ("Paused", false) => 2,
            (_, true) => 3,
            _ => 4,
        };
        players.push((place, n.to_string()));
    }
    players.sort();
    let Some((_, name)) = players.first() else { return Err("no player is running".into()) };
    bus.call_method(Some(name.as_str()), PATH, Some(PLAYER), method, &()).await.map(|_| ()).map_err(why)
}
