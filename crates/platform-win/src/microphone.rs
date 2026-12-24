//! The microphone, or what the computer plays. It is open only while a
//! [`Microphone`] exists. A held one gives nothing until somebody speaks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_NOT_FOUND, POINT};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient,
    IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, eCapture,
    eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows::core::Result;

use crate::uia::Com;
use crate::voice::Gate;

/// One channel, 16 bits for each sample. Windows converts to it.
pub const SAMPLE_RATE: u32 = 16_000;
/// 80 ms, as Deepgram recommends.
const PIECE: usize = SAMPLE_RATE as usize * 2 * 80 / 1000;
/// What Windows keeps for us, in units of 100 ns. We look far more often.
const BUFFER: i64 = 10_000_000;
const GLANCE: Duration = Duration::from_millis(20);
/// While nobody speaks, for hours. It saves the battery.
const LAZY_GLANCE: Duration = Duration::from_millis(60);
/// The sound of the speakers reaches the microphone a little later.
const ECHO: Duration = Duration::from_millis(600);
/// The user can plug in headphones at any time.
const SPEAKERS_LAST: Duration = Duration::from_secs(5);
/// Quieter than this, nobody hears it. The loudest is 1.
const SILENT: f32 = 0.001;
/// The length of one piece.
const SILENCE: Duration = Duration::from_millis(80);
/// About 8 seconds. If nobody takes the sound, it is thrown away.
const WAITING: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MicrophoneError {
    #[error(
        "Windows does not allow the microphone. Turn it on in Settings, Privacy and security, Microphone, also for desktop apps"
    )]
    NotAllowed,
    #[error("no microphone was found, or it cannot be used")]
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundSource {
    Microphone,
    /// What comes out of the speakers, such as a video or a call.
    Computer,
}

/// What a held microphone notices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Noticed {
    Nothing,
    /// The computer plays something, or the screen is locked. A voice is not
    /// noticed now.
    Covered,
    /// Somebody speaks, and the sound comes out since just before that.
    Voice,
}

#[derive(Debug, Clone, Copy)]
struct Notes {
    noticed: Noticed,
    voice_at: Instant,
    is_speaking: bool,
    /// It should wait for the next voice.
    is_over: bool,
    /// It should not wait for a voice.
    is_let_in: bool,
}

#[derive(Debug)]
pub struct Microphone {
    source: SoundSource,
    is_open: Arc<AtomicBool>,
    /// Only for a held one.
    notes: Option<Arc<Mutex<Notes>>>,
    thread: Option<JoinHandle<()>>,
    sound: Receiver<Vec<u8>>,
}

impl Microphone {
    pub fn open(source: SoundSource) -> std::result::Result<Self, MicrophoneError> {
        Self::start(source, None, move |is_open, door, ready| {
            record(source, is_open, door, ready)
        })
    }

    /// The sound stays in this thread until somebody speaks. The older sound is
    /// thrown away.
    pub fn open_held() -> std::result::Result<Self, MicrophoneError> {
        let source = SoundSource::Microphone;
        Self::start(
            source,
            Some(Gate::default()),
            move |is_open, door, ready| record(source, is_open, door, ready),
        )
    }

    /// A held one that hears these pieces instead, one after another, for tests.
    #[doc(hidden)]
    pub fn pretend(pieces: Vec<Vec<u8>>) -> Self {
        let start = Self::start(
            SoundSource::Microphone,
            Some(Gate::default()),
            move |is_open, door, ready| {
                ready();
                let silence = std::iter::repeat_with(|| vec![0; PIECE]);
                for piece in pieces.into_iter().chain(silence) {
                    if !is_open.load(Ordering::SeqCst) {
                        break;
                    }
                    thread::sleep(SILENCE);
                    door.pass(piece, false);
                }
                Ok(())
            },
        );
        start.expect("it needs no device")
    }

    fn start(
        source: SoundSource,
        gate: Option<Gate>,
        record: impl FnOnce(&AtomicBool, &mut Door, &mut dyn FnMut()) -> Result<()> + Send + 'static,
    ) -> std::result::Result<Self, MicrophoneError> {
        let is_open = Arc::new(AtomicBool::new(true));
        let (sender, sound) = mpsc::sync_channel(WAITING);
        let (ready, started) = mpsc::channel();
        let still_open = is_open.clone();
        let notes = gate.is_some().then(|| {
            Arc::new(Mutex::new(Notes {
                noticed: Noticed::Nothing,
                voice_at: Instant::now(),
                is_speaking: false,
                is_over: false,
                is_let_in: false,
            }))
        });
        let mut door = Door {
            sender,
            gate: gate.zip(notes.clone()),
        };
        let thread = thread::Builder::new()
            .name("microphone".into())
            .spawn(move || {
                let failed = record(&still_open, &mut door, &mut || {
                    let _ = ready.send(Ok(()));
                });
                if let Err(error) = failed {
                    let _ = ready.send(Err(if error.code() == E_ACCESSDENIED {
                        MicrophoneError::NotAllowed
                    } else {
                        MicrophoneError::Failed
                    }));
                }
            })
            .map_err(|_| MicrophoneError::Failed)?;
        let microphone = Self {
            source,
            is_open,
            notes,
            thread: Some(thread),
            sound,
        };
        started
            .recv()
            .unwrap_or(Err(MicrophoneError::Failed))
            .map(|()| microphone)
    }

    pub fn source(&self) -> SoundSource {
        self.source
    }

    /// Pieces of sound, 80 ms each. It ends if the microphone goes away.
    pub fn sound(&self) -> &Receiver<Vec<u8>> {
        &self.sound
    }

    /// Fails if the microphone went away. One that is not held gives its sound
    /// always.
    pub fn noticed(&self) -> std::result::Result<Noticed, MicrophoneError> {
        if self.thread.as_ref().is_none_or(JoinHandle::is_finished) {
            return Err(MicrophoneError::Failed);
        }
        Ok(self.notes().map_or(Noticed::Voice, |notes| notes.noticed))
    }

    /// How long nobody has spoken. Only a held one knows, and only if it noticed
    /// the voice itself.
    pub fn quiet_for(&self) -> Option<Duration> {
        let notes = self.notes().filter(|notes| !notes.is_let_in);
        notes.map(|notes| notes.voice_at.elapsed())
    }

    /// Whether somebody speaks at this moment, as far as this is known.
    pub fn is_speaking(&self) -> bool {
        self.notes().is_none_or(|notes| notes.is_speaking)
    }

    /// Gives all sound until the next [`Self::hold`], because the user has
    /// clicked and means it, however quiet the voice is.
    pub fn let_in(&self) {
        if let Some(notes) = &self.notes {
            let mut notes = notes.lock().unwrap_or_else(PoisonError::into_inner);
            (notes.is_let_in, notes.noticed) = (true, Noticed::Voice);
        }
    }

    /// Keeps the sound back again until the next voice. It still knows how loud
    /// the room is, so a hum does not open it twice.
    pub fn hold(&self) {
        if let Some(notes) = &self.notes {
            let mut notes = notes.lock().unwrap_or_else(PoisonError::into_inner);
            (notes.is_over, notes.noticed) = (true, Noticed::Nothing);
            notes.is_let_in = false;
        }
        self.sound.try_iter().for_each(drop);
    }

    fn notes(&self) -> Option<Notes> {
        let notes = self.notes.as_ref()?;
        Some(*notes.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.is_open.store(false, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The only way for sound to leave this thread.
struct Door {
    sender: SyncSender<Vec<u8>>,
    gate: Option<(Gate, Arc<Mutex<Notes>>)>,
}

impl Door {
    fn is_held(&self) -> bool {
        self.gate.as_ref().is_some_and(|(gate, _)| !gate.is_open())
    }

    fn pass(&mut self, piece: Vec<u8>, is_covered: bool) {
        let sound = match &mut self.gate {
            None => vec![piece],
            Some((gate, notes)) => {
                let mut notes = notes.lock().unwrap_or_else(PoisonError::into_inner);
                if std::mem::take(&mut notes.is_over) {
                    gate.close();
                }
                if notes.is_let_in && !gate.is_open() {
                    for piece in gate.let_in() {
                        // Fails only if the sound is not wanted any more.
                        let _ = self.sender.try_send(piece);
                    }
                }
                let passed = gate.pass(piece, is_covered);
                notes.noticed = match (gate.is_open(), is_covered) {
                    (true, _) => Noticed::Voice,
                    (false, true) => Noticed::Covered,
                    (false, false) => Noticed::Nothing,
                };
                notes.is_speaking = gate.has_voice();
                if passed.has_voice {
                    notes.voice_at = Instant::now();
                }
                passed.sound
            }
        };
        for piece in sound {
            if let Err(TrySendError::Disconnected(_)) = self.sender.try_send(piece) {
                break;
            }
        }
    }
}

/// Knows whether the computer plays something now. A voice in a video must
/// never give orders.
struct Speakers {
    parts: Option<(IAudioMeterInformation, IAudioEndpointVolume)>,
    /// There is nothing that could play.
    are_missing: bool,
    found_at: Instant,
    heard_at: Option<Instant>,
}

impl Speakers {
    fn find(devices: &IMMDeviceEnumerator) -> Self {
        // SAFETY: COM is ready on this thread.
        let device = unsafe { devices.GetDefaultAudioEndpoint(eRender, eConsole) };
        let not_found = ERROR_NOT_FOUND.to_hresult();
        Self {
            are_missing: device.as_ref().is_err_and(|e| e.code() == not_found),
            // SAFETY: the same.
            parts: device.ok().and_then(|device| unsafe {
                Some((
                    device.Activate(CLSCTX_ALL, None).ok()?,
                    device.Activate(CLSCTX_ALL, None).ok()?,
                ))
            }),
            found_at: Instant::now(),
            heard_at: None,
        }
    }

    fn are_heard(&mut self, devices: &IMMDeviceEnumerator) -> bool {
        if self.found_at.elapsed() > SPEAKERS_LAST {
            let heard_at = self.heard_at;
            *self = Self::find(devices);
            self.heard_at = heard_at;
        }
        let is_playing = match &self.parts {
            // SAFETY: both belong to this thread.
            Some((meter, volume)) => unsafe {
                meter.GetPeakValue().map_or(true, |peak| peak > SILENT)
                    && !volume.GetMute().is_ok_and(|is_mute| is_mute.as_bool())
            },
            // If nobody knows, it could be a video.
            None => !self.are_missing,
        };
        if is_playing {
            self.heard_at = Some(Instant::now());
        }
        self.heard_at.is_some_and(|at| at.elapsed() < ECHO)
    }
}

/// Behind a locked screen, whoever speaks may not be the user.
fn is_locked() -> bool {
    let mut cursor = POINT::default();
    // SAFETY: `cursor` outlives the call. It fails while another desktop has
    // the input, such as the lock screen.
    unsafe { GetCursorPos(&mut cursor) }.is_err()
}

fn record(
    source: SoundSource,
    is_open: &AtomicBool,
    door: &mut Door,
    ready: &mut dyn FnMut(),
) -> Result<()> {
    let _com = Com::start()?;
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let (from, extra) = match source {
        SoundSource::Microphone => (eCapture, 0),
        SoundSource::Computer => (eRender, AUDCLNT_STREAMFLAGS_LOOPBACK),
    };
    // SAFETY: COM is ready on this thread, and `format` outlives the call.
    let (client, capture, devices) = unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(from, eConsole)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            extra | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            BUFFER,
            0,
            &format,
            None,
        )?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        (client, capture, devices)
    };
    ready();
    let mut speakers = door.gate.is_some().then(|| Speakers::find(&devices));
    let mut piece = Vec::with_capacity(PIECE * 2);
    let mut result = Ok(());
    let mut heard_at = Instant::now();
    while is_open.load(Ordering::SeqCst) {
        let is_held = door.is_held();
        thread::sleep(if is_held { LAZY_GLANCE } else { GLANCE });
        let before = piece.len();
        result = take(&capture, &mut piece);
        if result.is_err() {
            break;
        }
        // While nothing plays, Windows gives nothing at all. The speech service
        // needs the silence to know that a sentence is over.
        if piece.len() > before || source == SoundSource::Microphone {
            heard_at = Instant::now();
        } else if heard_at.elapsed() >= SILENCE {
            heard_at = Instant::now();
            piece.resize(before + PIECE, 0);
        }
        let is_covered =
            is_held && (is_locked() || speakers.as_mut().is_some_and(|s| s.are_heard(&devices)));
        while piece.len() >= PIECE {
            let rest = piece.split_off(PIECE);
            door.pass(std::mem::replace(&mut piece, rest), is_covered);
        }
    }
    // SAFETY: the client was started above.
    let _ = unsafe { client.Stop() };
    result
}

/// Moves everything that Windows has recorded into `piece`.
fn take(capture: &IAudioCaptureClient, piece: &mut Vec<u8>) -> Result<()> {
    // SAFETY: Windows owns the buffer until `ReleaseBuffer`, and it holds
    // `frames` samples of two bytes.
    unsafe {
        while capture.GetNextPacketSize()? > 0 {
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
            capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
            let bytes = frames as usize * 2;
            if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                piece.resize(piece.len() + bytes, 0);
            } else {
                piece.extend_from_slice(std::slice::from_raw_parts(data, bytes));
            }
            capture.ReleaseBuffer(frames)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps nothing and sends nothing.
    #[test]
    #[ignore = "opens the real microphone for a second"]
    fn the_microphone_gives_sound_and_closes() {
        let microphone = Microphone::open(SoundSource::Microphone).expect("a microphone");
        let pieces: Vec<_> = (0..10)
            .map(|_| microphone.sound().recv_timeout(Duration::from_secs(2)))
            .collect::<std::result::Result<_, _>>()
            .expect("sound");
        assert!(pieces.iter().all(|piece| piece.len() == PIECE));
        let loudest = pieces
            .concat()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|sample| i16::from_le_bytes(*sample).unsigned_abs())
            .max();
        println!("loudest sample: {loudest:?} of 32768");
        drop(microphone);
    }

    /// Only counts. Keeps nothing and sends nothing. It opens the microphone
    /// several times, because some give a noise at the start.
    #[test]
    #[ignore = "opens the real microphone for a minute"]
    fn a_held_microphone_waits_for_a_voice() {
        let begin = Instant::now();
        let mut microphone = Microphone::open_held().expect("a microphone");
        let mut opened_at = Instant::now();
        let mut last = None;
        while begin.elapsed() < Duration::from_secs(60) {
            if opened_at.elapsed() > Duration::from_secs(6) {
                drop(microphone);
                microphone = Microphone::open_held().expect("a microphone");
                (opened_at, last) = (Instant::now(), None);
            }
            thread::sleep(Duration::from_millis(100));
            let noticed = microphone.noticed().expect("still there");
            if last != Some(noticed) {
                println!("{:5.1} s {noticed:?}", begin.elapsed().as_secs_f32());
                last = Some(noticed);
            }
            if noticed != Noticed::Voice {
                assert!(microphone.sound().try_recv().is_err(), "nothing comes out");
            }
        }
    }

    /// Keeps nothing and sends nothing. Works also while nothing plays.
    #[test]
    #[ignore = "listens to what the computer plays for a second"]
    fn hears_the_computer_itself() {
        let speakers = Microphone::open(SoundSource::Computer).expect("speakers");
        let mut loudest = 0;
        for _ in 0..10 {
            let piece = speakers
                .sound()
                .recv_timeout(Duration::from_secs(2))
                .expect("a piece of sound");
            assert_eq!(piece.len(), PIECE);
            let samples = piece.as_chunks::<2>().0.iter();
            let peak = samples.map(|s| i16::from_le_bytes(*s).unsigned_abs()).max();
            loudest = loudest.max(peak.unwrap_or(0));
        }
        println!("loudest sample of the computer: {loudest}");
    }
}
