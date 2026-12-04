//! Incremental Ogg Vorbis decoding.
//!
//! A sound is never decoded up front: `Stream` hands the mixer one packet at a
//! time and the mixer keeps only the frames it has not played yet, so a
//! three-minute menu track costs a few kilobytes of samples instead of ~30 MB.

use std::io::Cursor;
use std::sync::Arc;

use lewton::inside_ogg::OggStreamReader;

pub struct Stream {
    reader: OggStreamReader<Cursor<Arc<[u8]>>>,
    /// Source sample rate, in Hz.
    pub sample_rate: u32,
}

impl Stream {
    pub fn open(bytes: Arc<[u8]>) -> Result<Self, String> {
        let reader = OggStreamReader::new(Cursor::new(Arc::clone(&bytes)))
            .map_err(|err| format!("{err}"))?;
        let sample_rate = reader.ident_hdr.audio_sample_rate.max(1);
        Ok(Self { reader, sample_rate })
    }

    /// The next packet as interleaved stereo f32 frames, or `None` at the end
    /// of the file. Mono sounds are duplicated to both channels; a layout with
    /// more than two channels keeps the front pair, as vanilla's stereo mix
    /// does.
    pub fn next_stereo(&mut self) -> Result<Option<Vec<f32>>, String> {
        loop {
            let Some(packet) = self
                .reader
                .read_dec_packet_itl()
                .map_err(|err| format!("{err}"))?
            else {
                return Ok(None);
            };
            if packet.is_empty() {
                continue;
            }
            let channels = self.reader.ident_hdr.audio_channels.max(1) as usize;
            let frames = packet.len() / channels;
            let mut out = Vec::with_capacity(frames * 2);
            let sample = |value: i16| value as f32 / 32768.0;
            for frame in packet.chunks_exact(channels) {
                let left = sample(frame[0]);
                let right = if channels > 1 { sample(frame[1]) } else { left };
                out.push(left);
                out.push(right);
            }
            if out.is_empty() {
                continue;
            }
            return Ok(Some(out));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Stream;
    use crate::assets::Assets;
    use crate::assets::download;

    /// Decode the real button click out of the asset tree. The file is only
    /// present after the first-launch download, so a bare checkout skips it.
    #[test]
    fn decodes_the_vanilla_button_click() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        if !download::installed(root) {
            eprintln!("assets are not downloaded yet; skipping");
            return;
        }
        let assets = Assets::load(root).expect("assets");
        let bytes = assets
            .sound_bytes("random/click_stereo")
            .expect("the click sound is downloaded");
        let mut stream = Stream::open(bytes).expect("click decodes");
        assert!(stream.sample_rate >= 8_000);
        let mut frames = 0usize;
        let mut peak = 0.0f32;
        let mut packets = 0usize;
        while let Some(packet) = stream.next_stereo().expect("packet decodes") {
            frames += packet.len() / 2;
            packets += 1;
            for sample in packet {
                peak = peak.max(sample.abs());
            }
            if packets == 8 {
                break;
            }
        }
        assert!(frames > 0, "the click has no samples");
        // A silent decode would make every later mix test meaningless.
        assert!(peak > 0.01, "the click decoded to silence");
    }
}
