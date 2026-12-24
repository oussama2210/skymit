//! Plays the voice of the model. The device is open only while there is
//! something to say, so headphones that are plugged in later are used too.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::Result;

use crate::uia::Com;

/// Two bytes for each sample.
const SAMPLE: usize = 2;
/// What Windows holds, in units of 100 ns: 0.2 s.
const BUFFER: i64 = 2_000_000;
const GLANCE: Duration = Duration::from_millis(10);
/// So much is collected before the first sound, or it would stutter.
const HEAD_START: Duration = Duration::from_millis(120);
/// A voice can pause. After that, the device is closed.
const GAP: Duration = Duration::from_secs(2);
/// The room and the microphone still have the sound for so long.
const ECHO: Duration = Duration::from_millis(600);
/// After [`Speaker::stop`]. The user is about to speak, so it is shorter.
const SHORT_ECHO: Duration = Duration::from_millis(150);
/// Nobody wants to hear more. It also limits the memory.
const LONGEST: usize = 120;

enum Order {
    Play(Vec<u8>),
    Stop,
}

/// Counted in bytes since the beginning.
#[derive(Debug, Default)]
struct Notes {
    sent: usize,
    /// It was heard, or nobody will hear it any more.
    gone: usize,
    heard_at: Option<Instant>,
}

/// One channel, 16 bits for each sample.
#[derive(Debug)]
pub struct Speaker {
    orders: Sender<Order>,
    notes: Arc<Mutex<Notes>>,
    most: usize,
}

impl Speaker {
    /// `rate` is the number of samples in a second. Without speakers it is only
    /// silent, because the words are on the screen as well.
    pub fn new(rate: u32) -> Self {
        let (orders, inbox) = mpsc::channel();
        let notes = Arc::<Mutex<Notes>>::default();
        let theirs = notes.clone();
        // It ends with the last sender. If it cannot start, `play` fails.
        let _ = thread::Builder::new()
            .name("speaker".into())
            .spawn(move || {
                if let Ok(_com) = Com::start() {
                    run(rate, &inbox, &theirs);
                }
            });
        Self {
            orders,
            notes,
            most: rate as usize * SAMPLE * LONGEST,
        }
    }

    /// Plays this after everything before.
    pub fn play(&self, sound: Vec<u8>) {
        let length = sound.len();
        let mut notes = lock(&self.notes);
        let is_too_much = notes.sent - notes.gone + length > self.most;
        if length > 0 && !is_too_much && self.orders.send(Order::Play(sound)).is_ok() {
            notes.sent += length;
        }
    }

    /// Is silent at once, and forgets the rest.
    pub fn stop(&self) {
        let _ = self.orders.send(Order::Stop);
    }

    /// The same, and waits until a microphone can be opened.
    pub fn hush(&self) {
        if self.is_heard() {
            self.stop();
            thread::sleep(SHORT_ECHO);
        }
    }

    /// Whether a microphone could hear it now.
    pub fn is_heard(&self) -> bool {
        let notes = lock(&self.notes);
        // After a stop, only [`Self::hush`] waits for the echo.
        notes.sent > notes.gone || notes.heard_at.is_some_and(|at| at.elapsed() < ECHO)
    }
}

fn lock(notes: &Mutex<Notes>) -> MutexGuard<'_, Notes> {
    notes.lock().unwrap_or_else(PoisonError::into_inner)
}

fn run(rate: u32, inbox: &Receiver<Order>, notes: &Mutex<Notes>) {
    let head_start = rate as usize * SAMPLE * HEAD_START.as_millis() as usize / 1000;
    let mut queue = VecDeque::new();
    let mut received = 0;
    let mut output: Option<Output> = None;
    let mut begun_at = Instant::now();
    let mut heard_at = Instant::now();
    loop {
        // Without sound this waits for hours and costs nothing.
        let is_idle = queue.is_empty() && output.is_none();
        let order = if is_idle {
            inbox.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            inbox.recv_timeout(GLANCE)
        };
        match order {
            Ok(Order::Play(sound)) => {
                if is_idle {
                    begun_at = Instant::now();
                }
                received += sound.len();
                queue.extend(sound);
            }
            Ok(Order::Stop) => {
                queue.clear();
                // Dropping it is the only way to silence what Windows has.
                output = None;
                lock(notes).heard_at = None;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if output.is_none() && !queue.is_empty() {
            if queue.len() < head_start && begun_at.elapsed() < HEAD_START {
                continue;
            }
            output = Output::open(rate).ok();
        }
        let waiting = output.as_mut().map(|output| output.feed(&mut queue));
        let Some(Ok(waiting)) = waiting else {
            // It was stopped, or there are no speakers.
            queue.clear();
            output = None;
            lock(notes).gone = received;
            continue;
        };
        let left = queue.len() + waiting;
        if left > 0 {
            heard_at = Instant::now();
        } else if heard_at.elapsed() > GAP {
            output = None;
        }
        let mut notes = lock(notes);
        notes.gone = received - left;
        notes.heard_at = Some(heard_at);
    }
}

/// The open device.
struct Output {
    client: IAudioClient,
    render: IAudioRenderClient,
    /// How many samples Windows takes at most.
    size: u32,
}

impl Output {
    fn open(rate: u32) -> Result<Self> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * SAMPLE as u32,
            nBlockAlign: SAMPLE as u16,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // SAFETY: COM is ready on this thread, and `format` outlives the call.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER,
                0,
                &format,
                None,
            )?;
            let size = client.GetBufferSize()?;
            let render = client.GetService()?;
            client.Start()?;
            Ok(Self {
                client,
                render,
                size,
            })
        }
    }

    /// Gives Windows as much as it takes. Returns how many bytes it has not
    /// played yet.
    fn feed(&mut self, queue: &mut VecDeque<u8>) -> Result<usize> {
        // SAFETY: the client belongs to this thread and was started. Windows
        // owns the buffer again after `ReleaseBuffer`, and it has room for
        // `count` samples.
        unsafe {
            let waiting = self.client.GetCurrentPadding()?;
            let room = self.size.saturating_sub(waiting) as usize;
            let count = room.min(queue.len() / SAMPLE);
            if count == 0 {
                // Half a sample is left if a piece was cut badly.
                queue.truncate(queue.len() / SAMPLE * SAMPLE);
                return Ok(waiting as usize * SAMPLE);
            }
            let buffer = self.render.GetBuffer(count as u32)?;
            let buffer = std::slice::from_raw_parts_mut(buffer, count * SAMPLE);
            for (to, from) in buffer.iter_mut().zip(queue.drain(..count * SAMPLE)) {
                *to = from;
            }
            self.render.ReleaseBuffer(count as u32, 0)?;
            Ok((waiting as usize + count) * SAMPLE)
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: the client was started above.
        let _ = unsafe { self.client.Stop() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Microphone, Noticed};

    const RATE: u32 = 24_000;

    /// A quiet tone.
    fn tone(time: Duration) -> Vec<u8> {
        let samples = RATE as u128 * time.as_millis() / 1000;
        let wave = |at: u128| (at as f32 / RATE as f32 * 440.0 * std::f32::consts::TAU).sin();
        (0..samples)
            .flat_map(|at| ((wave(at) * 600.0) as i16).to_le_bytes())
            .collect()
    }

    /// Otherwise the model would take its own words for an order.
    #[test]
    #[ignore = "plays a quiet tone and opens the microphone, both for a second"]
    fn a_held_microphone_does_not_hear_it() {
        let microphone = Microphone::open_held().expect("a microphone");
        let speaker = Speaker::new(RATE);
        speaker.play(tone(Duration::from_millis(1500)));
        thread::sleep(Duration::from_millis(500));
        while speaker.is_heard() {
            assert_eq!(microphone.noticed(), Ok(Noticed::Covered));
            thread::sleep(GLANCE);
        }
        assert!(microphone.sound().try_iter().next().is_none());
    }

    #[test]
    #[ignore = "plays a quiet tone for a second"]
    fn it_knows_how_long_it_is_heard() {
        let speaker = Speaker::new(RATE);
        assert!(!speaker.is_heard());
        let begin = Instant::now();
        for _ in 0..10 {
            speaker.play(tone(Duration::from_millis(100)));
        }
        while speaker.is_heard() {
            assert!(begin.elapsed() < Duration::from_secs(5));
            thread::sleep(GLANCE);
        }
        let time = begin.elapsed();
        println!("heard for {time:?}, with the echo");
        assert!(time > Duration::from_millis(1500), "{time:?}");

        speaker.play(tone(Duration::from_secs(20)));
        thread::sleep(Duration::from_millis(400));
        assert!(speaker.is_heard());
        speaker.stop();
        thread::sleep(ECHO + Duration::from_millis(100));
        assert!(!speaker.is_heard(), "the rest is forgotten");
    }
}
