use crate::buffer::{Packet, SECOND, Shared};
use crate::now;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::core::Result;

/// Sound is kept as 48 kHz stereo 16-bit.
pub const RATE: i64 = 48_000;
pub const BLOCK: i64 = 4;

/// Windows sends nothing while the PC is silent, so gaps are filled to keep sound and video in step.
struct Timeline {
    start: i64,
    frames: i64,
}

const DRIFT: i64 = SECOND / 25;

/// Some sound devices stamp packets up to 200 ms in the future, which would put sound behind the
/// picture. A packet cannot end after it was read, so any excess is the device's offset.
#[derive(Default)]
struct Offset(i64);

impl Offset {
    fn fix(&mut self, t: i64, frames: i64, now: i64) -> i64 {
        self.0 = self.0.max(t + frames * SECOND / RATE - now);
        t - self.0
    }
}

impl Timeline {
    fn next(&self) -> i64 {
        self.start + self.frames * SECOND / RATE
    }

    fn emit(&mut self, data: &[u8], out: &mut impl FnMut(Packet)) {
        if !data.is_empty() {
            out(Packet { pts: self.next(), key: false, data: data.into() });
            self.frames += data.len() as i64 / BLOCK;
        }
    }

    fn silence_until(&mut self, t: i64, out: &mut impl FnMut(Packet)) {
        let gap = t - self.next();
        if gap > 5 * SECOND {
            // The PC was asleep. Start over instead of inventing hours of silence.
            *self = Timeline { start: t, frames: 0 };
        } else if gap > 0 {
            self.emit(&vec![0; (gap * RATE / SECOND * BLOCK) as usize], out);
        }
    }

    fn push(&mut self, t: i64, data: &[u8], out: &mut impl FnMut(Packet)) {
        let gap = t - self.next();
        if gap > DRIFT {
            self.silence_until(t, out);
        }
        let overlap = if gap < -DRIFT { (-gap * RATE / SECOND * BLOCK) as usize } else { 0 };
        self.emit(&data[overlap.min(data.len())..], out);
    }

    /// Real sound arrives within about 20 ms, so 200 ms without any means silence.
    fn idle(&mut self, now: i64, out: &mut impl FnMut(Packet)) {
        if now - self.next() > SECOND / 5 {
            self.silence_until(now - SECOND / 10, out);
        }
    }
}

/// Collects what the PC plays and mixes the microphone in, if `mic` gives a volume in percent.
pub fn run(shared: &Shared, mic: Option<u32>, stop: &AtomicBool, report: impl Fn(&str)) {
    let mut game = Track::new(eRender);
    let mut voice = mic.map(|volume| (Track::new(eCapture), volume));
    while !stop.load(Ordering::Relaxed) {
        // Windows keeps a second of sound, so collecting it rarely loses nothing and saves CPU.
        std::thread::sleep(Duration::from_millis(100));
        if let Some(e) = game.poll() {
            crate::log(&format!("Sound: {e}"));
        }
        if let Some(e) = voice.as_mut().and_then(|(v, _)| v.poll()) {
            report(&format!("Check that it is plugged in and that Windows lets apps use it. {e}"));
        }
        while let Some(p) = game.packets.front() {
            // The microphone may arrive a little later than the game's sound.
            if voice.as_ref().is_some_and(|(v, _)| end(p) > v.timeline.next()) {
                break;
            }
            let mut p = game.packets.pop_front().unwrap();
            if let Some((v, volume)) = &mut voice {
                p = mix(p, &mut v.packets, *volume);
            }
            shared.lock().unwrap().push_audio(p);
        }
    }
}

fn end(p: &Packet) -> i64 {
    p.pts + p.data.len() as i64 / BLOCK * SECOND / RATE
}

/// Adds the microphone to a piece of game sound, and drops the microphone packets that are used up.
fn mix(game: Packet, mic: &mut VecDeque<Packet>, volume: u32) -> Packet {
    let mut data = game.data.to_vec();
    for m in mic.iter() {
        let late = ((m.pts - game.pts) * RATE + SECOND / 2).div_euclid(SECOND) * BLOCK;
        let (to, from) = (late.max(0) as usize, (-late).max(0) as usize);
        if to >= data.len() || from >= m.data.len() {
            continue;
        }
        for (a, b) in data[to..].chunks_exact_mut(2).zip(m.data[from..].chunks_exact(2)) {
            let voice = i16::from_le_bytes([b[0], b[1]]) as i32 * volume as i32 / 100;
            let sum = (i16::from_le_bytes([a[0], a[1]]) as i32 + voice).clamp(i16::MIN as i32, i16::MAX as i32);
            a.copy_from_slice(&(sum as i16).to_le_bytes());
        }
    }
    let done = end(&game);
    while mic.front().is_some_and(|m| end(m) <= done) {
        mic.pop_front();
    }
    Packet { data: data.into(), ..game }
}

/// The sound of one default device, without holes, whatever happens to the device.
struct Track {
    kind: EDataFlow,
    timeline: Timeline,
    packets: VecDeque<Packet>,
    devices: Option<IMMDeviceEnumerator>,
    device: Option<Device>,
    polls: u32,
    last_error: String,
}

impl Track {
    fn new(kind: EDataFlow) -> Self {
        Track {
            kind,
            timeline: Timeline { start: now(), frames: 0 },
            packets: VecDeque::new(),
            devices: None,
            device: None,
            polls: 0,
            last_error: String::new(),
        }
    }

    /// Returns an error once, when it is a new one.
    fn poll(&mut self) -> Option<String> {
        let result = self.read();
        self.timeline.idle(now(), &mut |p| self.packets.push_back(p));
        // No device, or it was unplugged. The track goes on in silence, and it is tried again.
        let error = result.err()?.message();
        self.device = None;
        if error == self.last_error {
            return None;
        }
        self.last_error.clone_from(&error);
        Some(error)
    }

    fn read(&mut self) -> Result<()> {
        // Once a second, follow the user to another default device.
        let check = self.polls % 10 == 0;
        self.polls += 1;
        if check {
            if self.devices.is_none() {
                self.devices = Some(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? });
            }
            let (device, id) = default_device(self.devices.as_ref().unwrap(), self.kind)?;
            if self.device.as_ref().is_none_or(|d| d.id != id) {
                self.device = Some(Device::open(&device, id, self.kind)?);
            }
        }
        match &mut self.device {
            Some(d) => d.read(&mut self.timeline, &mut |p| self.packets.push_back(p)),
            None => Ok(()),
        }
    }
}

fn default_device(devices: &IMMDeviceEnumerator, kind: EDataFlow) -> Result<(IMMDevice, String)> {
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(kind, eConsole)?;
        let id = device.GetId()?;
        let text = id.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id.0 as _));
        Ok((device, text))
    }
}

struct Device {
    client: IAudioClient,
    source: IAudioCaptureClient,
    id: String,
    offset: Offset,
}

impl Device {
    fn open(device: &IMMDevice, id: String, kind: EDataFlow) -> Result<Self> {
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEX {
                wFormatTag: 1, // PCM
                nChannels: 2,
                nSamplesPerSec: RATE as u32,
                nAvgBytesPerSec: (RATE * BLOCK) as u32,
                nBlockAlign: BLOCK as u16,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            // Loopback records what a speaker plays. A microphone is recorded directly.
            let loopback = if kind == eRender { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 };
            let flags = loopback | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, SECOND, 0, &format, None)?;
            let source = client.GetService()?;
            client.Start()?;
            Ok(Device { client, source, id, offset: Offset::default() })
        }
    }

    fn read(&mut self, timeline: &mut Timeline, out: &mut impl FnMut(Packet)) -> Result<()> {
        unsafe {
            while self.source.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags, mut time) = (std::ptr::null_mut(), 0, 0, 0);
                self.source.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut time))?;
                let size = frames as usize * BLOCK as usize;
                let t = if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 {
                    timeline.next()
                } else {
                    self.offset.fix(time as i64, frames as i64, now())
                };
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    timeline.push(t, &vec![0; size], out);
                } else {
                    timeline.push(t, std::slice::from_raw_parts(data, size), out);
                }
                self.source.ReleaseBuffer(frames)?;
            }
            Ok(())
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = SECOND / 1000;

    /// 10 ms of sound.
    const CHUNK: [u8; 1920] = [1; 1920];

    #[test]
    fn output_has_no_holes_or_overlaps() {
        let mut t = Timeline { start: 0, frames: 0 };
        let mut packets = Vec::new();
        let mut out = |p| packets.push(p);
        t.push(3 * MS, &CHUNK, &mut out); // small jitter
        t.push(500 * MS, &CHUNK, &mut out); // half a second of silence before this
        t.idle(1000 * MS, &mut out); // filled up to 900 ms
        t.push(850 * MS, &CHUNK, &mut out); // fully covered already
        t.push(900 * MS, &CHUNK, &mut out);
        let mut next = 0;
        for p in &packets {
            assert_eq!(p.pts, next);
            next += p.data.len() as i64 / BLOCK * SECOND / RATE;
        }
        assert_eq!(next, 910 * MS);
    }

    #[test]
    fn microphone_is_added_at_the_right_time() {
        let sound = |ms: i64, frames: usize, value: i16| Packet {
            pts: ms * MS,
            key: false,
            data: value.to_le_bytes().repeat(frames * 2).into(),
        };
        // Two microphone packets: 5 to 15 ms and 15 to 25 ms.
        let mut mic = VecDeque::from([sound(5, 480, 100), sound(15, 480, 30_000)]);
        let left = |p: &Packet, ms: usize| i16::from_le_bytes([p.data[ms * 192], p.data[ms * 192 + 1]]);
        let first = mix(sound(0, 480, 10), &mut mic, 100);
        assert_eq!((left(&first, 4), left(&first, 5), left(&first, 9)), (10, 110, 110));
        assert_eq!(mic.len(), 2, "its second half is still needed");
        let second = mix(sound(10, 480, 10_000), &mut mic, 100);
        assert_eq!((left(&second, 4), left(&second, 5)), (10_100, i16::MAX)); // too loud stays at the limit
        assert_eq!(mic.len(), 1);
        assert_eq!(second.data.len(), 1920);
        let loud = |volume| left(&mix(sound(0, 480, 10), &mut VecDeque::from([sound(0, 480, -100)]), volume), 5);
        assert_eq!([0, 50, 300].map(loud), [10, -40, -290]);
    }

    #[test]
    fn future_timestamps_are_pulled_back() {
        let mut o = Offset::default();
        assert_eq!(o.fix(80 * MS, 480, 100 * MS), 80 * MS); // normal device, untouched
        assert_eq!(o.fix(300 * MS, 480, 110 * MS), 100 * MS); // 200 ms ahead
        assert_eq!(o.fix(310 * MS, 480, 130 * MS), 110 * MS); // same offset when read late
    }

    #[test]
    fn sleep_restarts_the_clock() {
        let mut t = Timeline { start: 0, frames: 0 };
        let mut count = 0;
        t.idle(3600 * SECOND, &mut |_| count += 1);
        assert_eq!(count, 0);
        assert_eq!(t.next(), 3600 * SECOND - SECOND / 10);
    }
}
