//! Reads a music file and gives its sound, two channels at a time.

use std::{fs::File, path::Path, sync::LazyLock};

use ai_shared::words::tr;
use symphonia::core::{
    codecs::{audio::{AudioDecoder, AudioDecoderOptions}, registry::CodecRegistry},
    errors::Error,
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
    units::{Time, TimeBase, Timestamp},
};

/// Symphonia's own and Opus, which it does not have.
static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut all = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut all);
    all.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
    all
});

/// So many packets in a row that cannot be read, and the file is given up.
const BROKEN: usize = 50;

pub struct Decoder {
    format: Box<dyn FormatReader>,
    codec: Box<dyn AudioDecoder>,
    track: u32,
    base: Option<TimeBase>,
    pub rate: u32,
    /// Sound that is already decoded: left, right, left…
    ready: Vec<f32>,
    /// When the first of them is heard, in seconds from the beginning.
    at: f64,
    /// Everything before this is skipped after a jump.
    from: Option<Timestamp>,
    raw: Vec<f32>,
}

impl Decoder {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let mut hint = Hint::new();
        if let Some(e) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(e);
        }
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let format = symphonia::default::get_probe()
            .probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| match e {
                Error::IoError(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => e.to_string(),
                _ => tr("filen är trasig eller av ett okänt slag", "the file is broken or of an unknown kind").into(),
            })?;
        let silent = || tr("det finns inget ljud i filen", "there is no sound in the file");
        let unknown = || tr("ljudet är av ett okänt slag", "the sound is of an unknown kind");
        let track = format.default_track(TrackType::Audio).ok_or_else(silent)?;
        let codec = track.codec_params.as_ref().and_then(|c| c.audio()).ok_or_else(unknown)?;
        let codec = CODECS.make_audio_decoder(codec, &AudioDecoderOptions::default()).map_err(|_| unknown())?;
        let mut new = Self {
            track: track.id,
            base: track.time_base,
            codec,
            rate: 0,
            ready: Vec::new(),
            at: 0.0,
            from: None,
            raw: Vec::new(),
            format,
        };
        // The rate is certain only when something has been decoded.
        new.fill()?;
        if new.rate == 0 { Err(silent().into()) } else { Ok(new) }
    }

    fn seconds(&self, t: Timestamp) -> f64 {
        self.base.map_or(0.0, |b| b.calc_time_saturating(t).as_secs_f64())
    }

    /// Decode until there is something. False at the end of the file.
    fn fill(&mut self) -> Result<bool, String> {
        let mut broken = 0;
        while self.ready.is_empty() {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(false),
                // Many files are cut off at the end.
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
                Err(e) => return Err(e.to_string()),
            };
            if packet.track_id != self.track {
                continue;
            }
            let sound = match self.codec.decode(&packet) {
                Ok(s) => s,
                Err(Error::DecodeError(_) | Error::IoError(_)) if broken < BROKEN => {
                    broken += 1;
                    continue;
                }
                Err(e) => return Err(e.to_string()),
            };
            let rate = sound.spec().rate();
            let channels = sound.num_planes();
            if sound.frames() == 0 || channels == 0 || rate == 0 {
                continue;
            }
            if self.rate == 0 {
                self.rate = rate;
            }
            sound.copy_to_vec_interleaved(&mut self.raw);
            self.at = self.seconds(packet.pts);
            to_two(&self.raw, channels, &mut self.ready);
            if let Some(from) = self.from {
                let early = self.seconds(from) - self.at;
                let skip = (early * f64::from(self.rate)).round().max(0.0) as usize;
                if skip * 2 >= self.ready.len() {
                    self.ready.clear();
                    continue;
                }
                self.ready.drain(..skip * 2);
                self.at = self.seconds(from);
                self.from = None;
            }
        }
        Ok(true)
    }

    /// The next piece and when it is heard, or None at the end.
    pub fn next(&mut self) -> Result<Option<(f64, Vec<f32>)>, String> {
        if !self.fill()? {
            return Ok(None);
        }
        Ok(Some((self.at, std::mem::take(&mut self.ready))))
    }

    pub fn seek(&mut self, seconds: f64) -> Result<(), String> {
        let time = Time::try_from_secs_f64(seconds.max(0.0)).ok_or("no such time")?;
        let to = SeekTo::Time { time, track_id: Some(self.track) };
        let there = self.format.seek(SeekMode::Accurate, to).map_err(|e| e.to_string())?;
        self.codec.reset();
        self.ready.clear();
        self.from = Some(there.required_ts);
        Ok(())
    }
}

/// One channel is heard in both ears; more than two are mixed down.
fn to_two(raw: &[f32], channels: usize, out: &mut Vec<f32>) {
    out.clear();
    match channels {
        1 => out.extend(raw.iter().flat_map(|v| [*v, *v])),
        2 => out.extend_from_slice(raw),
        n => {
            // Left, right, centre, low, and then pairs behind and beside.
            const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
            let pairs = (n.saturating_sub(4) / 2) as f32;
            let k = 1.0 / (1.0 + HALF + pairs * HALF);
            for f in raw.chunks_exact(n) {
                let (mut l, mut r) = (f[0] + f[2] * HALF, f[1] + f[2] * HALF);
                for p in f.get(4..).unwrap_or_default().chunks_exact(2) {
                    l += p[0] * HALF;
                    r += p[1] * HALF;
                }
                out.extend([l * k, r * k]);
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::{path::PathBuf, process::Command};

    /// A tone of so many seconds, made by ffmpeg. None when it is not installed.
    pub fn tone(name: &str, seconds: f64, args: &[&str]) -> Option<PathBuf> {
        let d = std::env::temp_dir().join(format!("ai-music-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let to = d.join(name);
        let done = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!("sine=frequency=1000:sample_rate=44100:duration={seconds}"))
            .args(args)
            .arg(&to)
            .status();
        done.is_ok_and(|s| s.success()).then_some(to)
    }

    fn whole(d: &mut Decoder) -> Vec<f32> {
        let mut all = Vec::new();
        while let Some((_, s)) = d.next().unwrap() {
            all.extend(s);
        }
        all
    }

    #[test]
    fn every_kind_of_file() {
        let kinds: [(&str, &[&str], u32); 9] = [
            ("a.mp3", &["-ac", "2"], 44100),
            ("a.flac", &["-ac", "1"], 44100),
            ("a.ogg", &["-c:a", "libvorbis", "-ac", "2"], 44100),
            ("a.opus", &["-c:a", "libopus"], 48000),
            ("a.m4a", &["-c:a", "aac", "-ac", "2"], 44100),
            ("b.m4a", &["-c:a", "alac"], 44100),
            ("a.wav", &["-ac", "2"], 44100),
            ("a.aiff", &[], 44100),
            ("a.aac", &["-ac", "2"], 44100),
        ];
        for (name, args, rate) in kinds {
            let Some(f) = tone(name, 2.0, args) else { return eprintln!("no ffmpeg") };
            let mut d = Decoder::open(&f).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(d.rate, rate, "{name}");
            let all = whole(&mut d);
            let seconds = all.len() as f64 / 2.0 / f64::from(rate);
            assert!((seconds - 2.0).abs() < 0.08, "{name}: {seconds}");
            let loud = all.iter().fold(0.0_f32, |a, b| a.max(b.abs()));
            assert!((0.05..0.3).contains(&loud), "{name}: {loud}");
        }
    }

    #[test]
    fn no_silence_is_added() {
        // What an encoder adds before and after would be heard between two
        // songs that belong together.
        for name in ["c.mp3", "c.flac", "c.ogg"] {
            let Some(f) = tone(name, 1.5, &["-ac", "2"]) else { return };
            let n = whole(&mut Decoder::open(&f).unwrap()).len() / 2;
            assert_eq!(n, 66150, "{name}");
        }
    }

    #[test]
    fn jumping() {
        for (name, args) in [("d.mp3", &["-ac", "2"][..]), ("d.flac", &[]), ("d.opus", &["-c:a", "libopus"])] {
            let Some(f) = tone(name, 5.0, args) else { return };
            let mut d = Decoder::open(&f).unwrap();
            for to in [3.0, 0.5, 0.0] {
                d.seek(to).unwrap();
                let (at, _) = d.next().unwrap().unwrap();
                assert!((at - to).abs() < 0.05, "{name}: {at} instead of {to}");
            }
            d.seek(4.0).unwrap();
            let left = whole(&mut d).len() as f64 / 2.0 / f64::from(d.rate);
            assert!((left - 1.0).abs() < 0.1, "{name}: {left}");
        }
    }

    #[test]
    fn other_files() {
        assert!(Decoder::open(Path::new("/finns/inte.mp3")).is_err());
        assert!(Decoder::open(Path::new("/etc/passwd")).is_err());
    }

    #[test]
    fn many_channels() {
        let mut out = Vec::new();
        to_two(&[0.5], 1, &mut out);
        assert_eq!(out, [0.5, 0.5]);
        to_two(&[1.0; 6], 6, &mut out);
        assert!(out.iter().all(|v| (v - 1.0).abs() < 1e-5), "{out:?}");
    }
}
