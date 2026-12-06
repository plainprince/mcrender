//! Voice mixing on the audio worker thread.
//!
//! The mixer owns every voice, resamples each one to 48 kHz with linear
//! interpolation and sums them into one stereo block; the device only ever sees
//! a single stream, so OpenAL, ALSA and the silent device behave the same.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::audio::decode::Stream;
use crate::audio::{null, Category, Output, BLOCK_FRAMES, SAMPLE_RATE};

/// What the mixer reports back to the UI thread.
#[derive(Clone, Debug)]
pub enum Event {
    /// A menu track reached its end.
    MusicFinished,
    /// The device died and the mixer went silent.
    DeviceLost(String),
    /// The mixer reopened the output for another device.
    DeviceChanged(String),
}

/// What the UI thread asks the mixer to play.
pub enum Command {
    Play {
        /// The raw `.ogg` file, resolved through the pack stack.
        bytes: Arc<[u8]>,
        /// `Category::index()`.
        category: usize,
        /// Sounds.json volume times the call site's volume.
        gain: f32,
        pitch: f32,
        /// A menu track: only one plays at a time.
        music: bool,
        /// Seconds into the track to start at; 0 for the beginning. Used to
        /// resume a song the music volume faded out.
        start: f32,
    },
    StopMusic,
    /// Reopen the output with another device. An empty name is the system
    /// default. The mixer falls back to the silent device when the requested
    /// one cannot be opened.
    Reopen { device: String },
    Shutdown,
}

struct Voice {
    stream: Option<Stream>,
    /// Interleaved stereo frames at the source rate, not played yet.
    buffer: Vec<f32>,
    /// Read position in source frames, `0.0..buffer frames`.
    pos: f64,
    /// Source frames per 48 kHz output frame: rate ratio times pitch.
    step: f64,
    gain: f32,
    category: usize,
    music: bool,
    /// The decoder reported the end of the file.
    eof: bool,
    done: bool,
}

/// Decode at least this many frames ahead (~85 ms at 48 kHz) so a block never
/// runs dry between packets.
const AHEAD_FRAMES: usize = 4096;

/// How long the mixer waits before trying a lost device again. The delay
/// doubles per failure up to [`MAX_REOPEN_DELAY`], so a laptop that is still
/// suspended is not probed on every block, and a headset that comes back is
/// picked up within a few seconds.
const REOPEN_DELAY: Duration = Duration::from_millis(500);
const MAX_REOPEN_DELAY: Duration = Duration::from_secs(5);

impl Voice {
    fn new(
        bytes: Arc<[u8]>,
        category: usize,
        gain: f32,
        pitch: f32,
        music: bool,
        start: f32,
    ) -> Option<Self> {
        let mut stream = Stream::open(Arc::clone(&bytes)).ok()?;
        if start > 0.0 {
            if let Err(err) = stream.seek(start as f64) {
                eprintln!("[sound] could not resume at {start:.1}s: {err}");
            }
        }
        let step = stream.sample_rate as f64 / SAMPLE_RATE as f64 * pitch.max(0.01) as f64;
        let mut voice = Self {
            stream: Some(stream),
            buffer: Vec::with_capacity(AHEAD_FRAMES * 2),
            pos: 0.0,
            step,
            gain,
            category,
            music,
            eof: false,
            done: false,
        };
        voice.fill();
        Some(voice)
    }

    /// Decode until `AHEAD_FRAMES` are buffered *ahead of the read
    /// position*. Measuring from the start of the buffer instead stopped a
    /// long track at its first 4096 frames, because the buffer was already
    /// that long and nothing was decoded.
    fn fill(&mut self) {
        while !self.eof {
            let buffered = self.buffer.len() / 2;
            if buffered as f64 - self.pos >= AHEAD_FRAMES as f64 {
                break;
            }
            let next = self.stream.as_mut().map(Stream::next_stereo);
            match next {
                Some(Ok(Some(frames))) => self.buffer.extend_from_slice(&frames),
                // A decode error ends the voice like the end of the file.
                Some(Ok(None)) | Some(Err(_)) | None => self.eof = true,
            }
        }
    }

    fn gain(&self, volumes: &[AtomicU32; Category::COUNT]) -> f32 {
        let category = f32::from_bits(volumes[self.category].load(Ordering::Relaxed));
        let master = f32::from_bits(volumes[Category::Master.index()].load(Ordering::Relaxed));
        // `Options.getFinalSoundSourceVolume`: a category is multiplied by
        // Master, but a MASTER sound is only multiplied by Master once.
        if self.category == Category::Master.index() {
            self.gain * master
        } else {
            self.gain * category * master
        }
    }

    /// Mix one block. Every voice is advanced even when it is muted, so a
    /// category mute resumes mid-track. `fade` is the music manager's own gain,
    /// applied on top of the Music category volume.
    fn mix(&mut self, out: &mut [f32], volumes: &[AtomicU32; Category::COUNT], fade: f32) {
        let gain = self.gain(volumes) * if self.music { fade } else { 1.0 };
        let frames = out.len() / 2;
        for frame in 0..frames {
            let base = self.pos.floor();
            let mut index = base as usize;
            if index + 1 >= self.buffer.len() / 2 {
                self.fill();
                index = base as usize;
                if index + 1 >= self.buffer.len() / 2 {
                    if self.eof {
                        self.done = true;
                        break;
                    }
                    // The decoder produced nothing without reporting the end;
                    // treat it as a truncated file.
                    self.done = true;
                    break;
                }
            }
            let fraction = (self.pos - base) as f32;
            let at = index * 2;
            let left = self.buffer[at] + (self.buffer[at + 2] - self.buffer[at]) * fraction;
            let right = self.buffer[at + 1] + (self.buffer[at + 3] - self.buffer[at + 1]) * fraction;
            out[frame * 2] += left * gain;
            out[frame * 2 + 1] += right * gain;
            self.pos += self.step;
        }
        // Drop the frames that are already behind the read position; the
        // buffer then stays close to `AHEAD_FRAMES` instead of growing to
        // the size of the whole file.
        if self.pos > 8192.0 {
            let drop = self.pos as usize;
            if drop * 2 <= self.buffer.len() {
                self.buffer.drain(..drop * 2);
                self.pos -= drop as f64;
            }
        }
    }
}

/// Own the mixer thread until the app quits.
pub fn run(
    mut output: Box<dyn Output>,
    backend: super::Backend,
    device: String,
    volumes: Arc<[AtomicU32; Category::COUNT]>,
    music_fade: Arc<AtomicU32>,
    commands: Receiver<Command>,
    events: Sender<Event>,
) {
    let mut voices: Vec<Voice> = Vec::new();
    let mut block = vec![0.0f32; BLOCK_FRAMES * 2];
    let mut pcm = vec![0i16; BLOCK_FRAMES * 2];
    // The device the user picked (`""` is the system default) and the reopen
    // scheduled after it died. A device that goes away — a suspended laptop, a
    // replugged headset — comes back instead of leaving the session silent.
    let mut wanted = device;
    let mut reopen_at: Option<Instant> = None;
    let mut reopen_delay = REOPEN_DELAY;
    let mut retries = 0u32;
    loop {
        let mut shutdown = false;
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::Play {
                    bytes,
                    category,
                    gain,
                    pitch,
                    music,
                    start,
                } => {
                    if music {
                        voices.retain(|voice| !voice.music);
                    }
                    match Voice::new(bytes, category, gain, pitch, music, start) {
                        Some(voice) => voices.push(voice),
                        None => eprintln!("[sound] a sound could not be decoded"),
                    }
                }
                Command::StopMusic => voices.retain(|voice| !voice.music),
                Command::Reopen { device } => {
                    // Vanilla reloads the sound manager on a device change, so
                    // nothing keeps playing on the old device.
                    wanted = device.clone();
                    let opened = super::output::open_named(backend, &device);
                    let name = opened.name().to_owned();
                    eprintln!("[sound] {name}");
                    voices.clear();
                    output = opened;
                    // A device the user picked replaces any pending retry, even
                    // when it fell back to the silent one.
                    reopen_at = None;
                    reopen_delay = REOPEN_DELAY;
                    retries = 0;
                    let _ = events.send(Event::DeviceChanged(name));
                }
                Command::Shutdown => shutdown = true,
            }
        }
        if shutdown {
            break;
        }

        // A lost device is retried in the background. Nothing is reported on
        // every failed attempt; the first failure explains itself and a
        // successful reopen is announced.
        if let Some(at) = reopen_at {
            if Instant::now() >= at {
                match super::output::reopen(backend, &wanted) {
                    Ok(opened) => {
                        eprintln!("[sound] {}", opened.name());
                        output = opened;
                        reopen_at = None;
                        reopen_delay = REOPEN_DELAY;
                        retries = 0;
                        // Like a device switch: vanilla reloads the sound
                        // manager, so nothing resumes on the dead device.
                        voices.clear();
                        let _ = events.send(Event::DeviceChanged(output.name().to_owned()));
                    }
                    Err(err) => {
                        if retries == 0 {
                            eprintln!("[sound] {err}; retrying");
                        }
                        retries += 1;
                        reopen_delay = (reopen_delay * 2).min(MAX_REOPEN_DELAY);
                        reopen_at = Some(Instant::now() + reopen_delay);
                    }
                }
            }
        }

        block.fill(0.0);
        let fade = f32::from_bits(music_fade.load(Ordering::Relaxed));
        for voice in &mut voices {
            voice.mix(&mut block, &volumes, fade);
        }
        let finished_music = voices
            .iter()
            .any(|voice| voice.done && voice.music);
        voices.retain(|voice| !voice.done);

        for (out, sample) in pcm.iter_mut().zip(&block) {
            // Clamp once, in the mixer: every device gets the same 16-bit
            // stream and oversubscribed mixes cannot wrap around.
            *out = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
        }
        if !output.write(&pcm) {
            let name = output.name().to_owned();
            eprintln!("[sound] {name} stopped; going silent until it is back");
            let _ = events.send(Event::DeviceLost(name));
            output = Box::new(null::Null::new());
            reopen_delay = REOPEN_DELAY;
            retries = 0;
            reopen_at = Some(Instant::now() + reopen_delay);
        }
        if finished_music {
            let _ = events.send(Event::MusicFinished);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::channel;
    use std::sync::Arc;
    use std::time::Duration;

    use super::{Command, Voice, BLOCK_FRAMES};
    use crate::audio::{Category, Output, SAMPLE_RATE};

    /// An output that hands every block to the test instead of a device.
    struct Capture {
        blocks: std::sync::mpsc::Sender<Vec<i16>>,
    }

    impl Output for Capture {
        fn name(&self) -> &str {
            "test capture"
        }

        fn write(&mut self, samples: &[i16]) -> bool {
            self.blocks.send(samples.to_vec()).is_ok()
        }
    }

    /// The whole path for one press: the real click is decoded on the mixer
    /// thread, mixed and handed to the device as audible samples.
    #[test]
    fn the_click_is_audible_through_the_mixer() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        if !crate::assets::download::installed(root) {
            eprintln!("assets are not downloaded yet; skipping");
            return;
        }
        let assets = crate::assets::Assets::load(root).expect("assets");
        let bytes = assets
            .sound_bytes("random/click_stereo")
            .expect("the click sound is downloaded");
        let volumes = Arc::new(std::array::from_fn(|_| {
            AtomicU32::new(1.0f32.to_bits())
        }));
        let (commands, command_rx) = channel();
        let (blocks, block_rx) = channel();
        let (events, _event_rx) = channel();
        let worker = std::thread::spawn(move || {
            super::run(
                Box::new(Capture { blocks }),
                crate::audio::Backend::Null,
                String::new(),
                Arc::clone(&volumes),
                Arc::new(AtomicU32::new(1.0f32.to_bits())),
                command_rx,
                events,
            )
        });
        commands
            .send(Command::Play {
                bytes,
                category: Category::Master.index(),
                gain: 0.25,
                pitch: 1.0,
                music: false,
                start: 0.0,
            })
            .expect("mixer accepts the click");
        let mut peak = 0.0f32;
        let mut silent_blocks = 0;
        while silent_blocks < 50 {
            let Ok(block) = block_rx.recv_timeout(Duration::from_secs(2)) else {
                break;
            };
            for sample in block {
                let value = sample as f32 / 32768.0;
                peak = peak.max(value.abs());
            }
            if peak > 0.0 {
                break;
            }
            silent_blocks += 1;
        }
        let _ = commands.send(Command::Shutdown);
        worker.join().expect("mixer thread ends");
        // A click at vanilla's 0.25 volume is quiet but not silent.
        assert!(peak > 0.0005, "peak {peak}");
        assert!(peak <= 0.25, "peak {peak} is louder than its volume");
    }

    /// `ALC_CONNECTED` clearing (a laptop lid) or a queue that stops moving
    /// used to leave the session silent for good. The mixer now reports the
    /// loss once and keeps trying to open the device again on its own thread.
    #[test]
    fn a_lost_device_is_retried_instead_of_staying_silent() {
        use crate::audio::Backend;

        /// A device that has already died.
        struct Dead;

        impl Output for Dead {
            fn name(&self) -> &str {
                "test device"
            }

            fn write(&mut self, _samples: &[i16]) -> bool {
                false
            }
        }

        let volumes: Arc<[AtomicU32; Category::COUNT]> = Arc::new(std::array::from_fn(|_| {
            AtomicU32::new(1.0f32.to_bits())
        }));
        let (commands, command_rx) = channel();
        let (events, event_rx) = channel();
        let worker = std::thread::spawn(move || {
            super::run(
                Box::new(Dead),
                Backend::Null,
                String::new(),
                volumes,
                Arc::new(AtomicU32::new(1.0f32.to_bits())),
                command_rx,
                events,
            )
        });
        // The loss is reported so the Music & Sounds page can show it.
        match event_rx.recv_timeout(Duration::from_secs(2)) {
            Ok(super::Event::DeviceLost(name)) => assert_eq!(name, "test device"),
            other => panic!("expected the loss, got {other:?}"),
        }
        // The silent device keeps the mixer's clock while the real one is
        // away, so the worker is still alive a second later rather than
        // having wedged or spun.
        std::thread::sleep(Duration::from_secs(1));
        assert!(event_rx.try_recv().is_err(), "a retry reported a recovery it did not have");
        let _ = commands.send(Command::Shutdown);
        worker.join().expect("the mixer keeps running after a loss");
    }

    fn volumes() -> [AtomicU32; Category::COUNT] {
        std::array::from_fn(|_| AtomicU32::new(1.0f32.to_bits()))
    }

    /// Mix a held note: the sample rate of the file is 48 kHz, so the output
    /// must contain the same waveform at the same level.
    #[test]
    fn voices_resample_and_mix() {
        let volumes = volumes();
        let mut voice = Voice {
            stream: None,
            // A full-scale square wave at the source rate: 48 frames high,
            // 48 frames low.
            buffer: (0..SAMPLE_RATE as usize / 50)
                .flat_map(|frame| {
                    let value = if frame % 96 < 48 { 0.5 } else { -0.5 };
                    [value, value]
                })
                .collect(),
            pos: 0.0,
            step: 1.0,
            gain: 0.5,
            category: Category::Record.index(),
            music: false,
            eof: true,
            done: false,
        };
        let mut block = vec![0.0f32; BLOCK_FRAMES * 2];
        voice.mix(&mut block, &volumes, 1.0);
        let peak = block.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        // The voice gain (0.5) times the category gain (1.0) times 0.5.
        assert!((peak - 0.25).abs() < 1e-3, "peak {peak}");
        assert!(block.iter().any(|sample| *sample > 0.0));
        assert!(block.iter().any(|sample| *sample < 0.0));
    }

    /// A menu track is a 1.7 MB file, streamed straight through the mixer
    /// without decoding it up front; its first audible sample must arrive.
    #[test]
    fn menu_tracks_stream_into_the_mix() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        if !crate::assets::download::installed(root) {
            eprintln!("assets are not downloaded yet; skipping");
            return;
        }
        let assets = crate::assets::Assets::load(root).expect("assets");
        let entry = assets
            .sounds
            .entries("music.menu")
            .iter()
            .find(|entry| assets.sound_bytes(&entry.name).is_some())
            .expect("a menu track is downloaded");
        let bytes = assets.sound_bytes(&entry.name).expect("track bytes");
        let volumes = Arc::new(std::array::from_fn(|_| {
            AtomicU32::new(1.0f32.to_bits())
        }));
        let (commands, command_rx) = channel();
        let (blocks, block_rx) = channel();
        let (events, _event_rx) = channel();
        let worker = std::thread::spawn(move || {
            super::run(
                Box::new(Capture { blocks }),
                crate::audio::Backend::Null,
                String::new(),
                Arc::clone(&volumes),
                Arc::new(AtomicU32::new(1.0f32.to_bits())),
                command_rx,
                events,
            )
        });
        commands
            .send(Command::Play {
                bytes,
                category: Category::Music.index(),
                gain: entry.volume,
                pitch: 1.0,
                music: true,
                start: 0.0,
            })
            .expect("mixer accepts the track");
        // A menu track may open with a few seconds of quiet intro.
        let mut peak = 0.0f32;
        for _ in 0..400 {
            let Ok(block) = block_rx.recv_timeout(Duration::from_secs(2)) else {
                break;
            };
            for sample in block {
                peak = peak.max((sample as f32 / 32768.0).abs());
            }
            if peak > 0.0 {
                break;
            }
        }
        let _ = commands.send(Command::Shutdown);
        worker.join().expect("mixer thread ends");
        // `music.menu` is listed at 1.0 for the menu tracks.
        assert!(peak > 0.001, "the menu track was silent");
    }

    /// A menu track is 195 s long; mixing ten seconds must not run it dry.
    /// The read-ahead used to measure from the start of the buffer, so the
    /// track "ended" after the first 4096 frames (~0.09 s).
    #[test]
    fn a_long_track_keeps_playing() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        if !crate::assets::download::installed(root) {
            eprintln!("assets are not downloaded yet; skipping");
            return;
        }
        let assets = crate::assets::Assets::load(root).expect("assets");
        // Take whichever menu track this game version ships, rather than a
        // hard-coded file name: the set of menu tracks changes between
        // releases.
        let entry = assets
            .sounds
            .entries("music.menu")
            .iter()
            .find(|entry| assets.sound_bytes(&entry.name).is_some())
            .expect("a menu track is downloaded");
        let bytes = assets.sound_bytes(&entry.name).expect("track bytes");
        let volumes: [AtomicU32; Category::COUNT] =
            std::array::from_fn(|_| AtomicU32::new(1.0f32.to_bits()));
        let mut voice = Voice::new(bytes, Category::Music.index(), 1.0, 1.0, true, 0.0)
            .expect("the track decodes");
        let mut block = vec![0.0f32; BLOCK_FRAMES * 2];
        // 48 kHz / 512 frames = 93.75 blocks per second.
        let blocks = (SAMPLE_RATE as usize / BLOCK_FRAMES) * 10;
        for index in 0..blocks {
            block.fill(0.0);
            voice.mix(&mut block, &volumes, 1.0);
            assert!(!voice.done, "the track ended after {index} blocks");
        }
        // 10 s in, the 195 s track is still streaming from its decoder.
        assert!(voice.buffer.len() > 0);
    }

    /// Master at 0 silences every voice, including one in another category.
    #[test]
    fn master_volume_scales_every_category() {
        let mut volumes = volumes();
        volumes[Category::Master.index()].store(0.0f32.to_bits(), Ordering::Relaxed);
        let mut voice = Voice {
            stream: None,
            buffer: vec![1.0; 4096],
            pos: 0.0,
            step: 1.0,
            gain: 1.0,
            category: Category::Player.index(),
            music: false,
            eof: true,
            done: false,
        };
        let mut block = vec![0.0f32; BLOCK_FRAMES * 2];
        voice.mix(&mut block, &volumes, 1.0);
        assert!(block.iter().all(|sample| *sample == 0.0));
    }

    /// A muted track keeps advancing, so the volume going back up picks the
    /// song up where it was rather than replaying it from the start.
    #[test]
    fn muting_a_track_keeps_its_place() {
        let mut volumes = volumes();
        volumes[Category::Music.index()].store(0.0f32.to_bits(), Ordering::Relaxed);
        let mut voice = Voice {
            stream: None,
            buffer: vec![0.5; BLOCK_FRAMES * 8],
            pos: 0.0,
            step: 1.0,
            gain: 1.0,
            category: Category::Music.index(),
            music: true,
            eof: true,
            done: false,
        };
        let mut block = vec![0.0f32; BLOCK_FRAMES * 2];
        for _ in 0..3 {
            block.fill(0.0);
            voice.mix(&mut block, &volumes, 1.0);
            assert!(block.iter().all(|sample| *sample == 0.0));
        }
        let muted_pos = voice.pos;
        assert!(!voice.done);
        volumes[Category::Music.index()].store(1.0f32.to_bits(), Ordering::Relaxed);
        block.fill(0.0);
        voice.mix(&mut block, &volumes, 1.0);
        assert!((block[0] - 0.5).abs() < 1e-6, "the track was not audible again");
        assert!(voice.pos > muted_pos, "the muted track did not advance");
    }

    /// `MusicManager`'s fade is a music-only gain: UI sounds ignore it.
    #[test]
    fn the_music_fade_scales_only_music() {
        let volumes = volumes();
        let voice = |music: bool| Voice {
            stream: None,
            buffer: vec![1.0; 4096],
            pos: 0.0,
            step: 1.0,
            gain: 1.0,
            category: if music {
                Category::Music.index()
            } else {
                Category::Ui.index()
            },
            music,
            eof: true,
            done: false,
        };
        let mut block = vec![0.0f32; BLOCK_FRAMES * 2];
        let mut music = voice(true);
        music.mix(&mut block, &volumes, 0.0);
        assert!(block.iter().all(|sample| *sample == 0.0));
        let mut ui = voice(false);
        block.fill(0.0);
        ui.mix(&mut block, &volumes, 0.0);
        assert!(block.iter().any(|sample| *sample > 0.0));
    }

    /// `getFinalSoundSourceVolume` multiplies other categories by Master but
    /// not MASTER itself; squaring it made every UI click quieter than
    /// vanilla at a reduced master volume.
    #[test]
    fn master_category_is_not_squared() {
        let mut volumes = volumes();
        volumes[Category::Master.index()]
            .store(0.5f32.to_bits(), Ordering::Relaxed);
        let voice = |category: Category| Voice {
            stream: None,
            buffer: vec![1.0; 4096],
            pos: 0.0,
            step: 1.0,
            gain: 0.25,
            category: category.index(),
            music: false,
            eof: true,
            done: false,
        };
        // A UI click (MASTER) at 0.25 and Master at 50% is 0.125.
        assert!((voice(Category::Master).gain(&volumes) - 0.125).abs() < 1e-6);
        // Music is 0.25 * 1.0 * 0.5.
        assert!((voice(Category::Music).gain(&volumes) - 0.125).abs() < 1e-6);
        volumes[Category::Music.index()]
            .store(0.5f32.to_bits(), Ordering::Relaxed);
        assert!((voice(Category::Music).gain(&volumes) - 0.0625).abs() < 1e-6);
    }
}
