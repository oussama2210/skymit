//! Notices that somebody speaks, and keeps all other sound back.
//!
//! There is no model in it, only sums: a voice is louder than the room, has a
//! tone between 80 and 400 Hz, and does not fade at once like the sound of a
//! key. It cannot tell who speaks or what is said.

use std::collections::VecDeque;

use crate::microphone::SAMPLE_RATE;

/// 40 ms, long enough for the tone of a deep voice.
const BLOCK: usize = SAMPLE_RATE as usize * 40 / 1000;
/// The time between two waves of a high and of a deep voice, in samples.
const HIGH: usize = SAMPLE_RATE as usize / 400;
const DEEP: usize = SAMPLE_RATE as usize / 80;
/// How much two waves have to be alike.
const TONE: f32 = 0.6;
/// The hiss of a room is far above the tone of a voice. The mean of so many
/// samples takes most of it away.
const SMOOTH: usize = 8;
/// How loud the quietest quarter of a block is, next to the loudest one.
const EVEN: f32 = 0.4;
/// About -45 dB. A quiet room stays below it.
const QUIET: f32 = 180.0;
/// How much louder than the room a voice is.
const ABOVE_ROOM: f32 = 2.5;
/// Three seconds. A voice has short breaks in them, so the quietest blocks are
/// the room.
const ROOM_BLOCKS: usize = 75;
/// One second. With less, the room is not known yet.
const FEWEST_BLOCKS: usize = 25;
/// So many of the last blocks must be a voice. A key or a door is shorter.
const NEEDED: usize = 3;
const RECENT: usize = 5;
/// 0.8 seconds from before the voice was noticed, so that no word is lost.
const KEPT: usize = 10;

/// Listens for a voice.
#[derive(Debug, Default)]
struct Ear {
    /// How loud the last blocks were.
    levels: VecDeque<f32>,
    /// Which of the last blocks were a voice.
    voices: VecDeque<bool>,
}

impl Ear {
    /// Whether there is a voice in this piece of sound.
    fn hear(&mut self, piece: &[u8]) -> bool {
        let samples: Vec<_> = piece
            .as_chunks::<2>()
            .0
            .iter()
            .map(|sample| f32::from(i16::from_le_bytes(*sample)))
            .collect();
        let mut is_voice = false;
        for block in samples.as_chunks::<BLOCK>().0 {
            let mean = block.iter().sum::<f32>() / BLOCK as f32;
            let block: Vec<_> = block.iter().map(|sample| sample - mean).collect();
            let level = loudness(&block);
            let is_loud = level > QUIET.max(self.room() * ABOVE_ROOM);
            keep(&mut self.levels, level, ROOM_BLOCKS);
            let has_voice = is_loud && is_even(&block) && tone(&block).is_some();
            keep(&mut self.voices, has_voice, RECENT);
            is_voice |= has_voice;
        }
        is_voice
    }

    fn room(&self) -> f32 {
        if self.levels.len() < FEWEST_BLOCKS {
            return 0.0;
        }
        let mut levels: Vec<_> = self.levels.iter().copied().collect();
        levels.sort_by(f32::total_cmp);
        levels[levels.len() / 10]
    }

    fn is_sure(&self) -> bool {
        self.voices.iter().filter(|is_voice| **is_voice).count() >= NEEDED
    }
}

fn keep<T>(last: &mut VecDeque<T>, new: T, most: usize) {
    if last.len() == most {
        last.pop_front();
    }
    last.push_back(new);
}

fn loudness(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

fn is_even(block: &[f32]) -> bool {
    let quarters = block.as_chunks::<{ BLOCK / 4 }>().0;
    let quarters = quarters.iter().map(|quarter| loudness(quarter));
    let (low, high) = quarters.fold((f32::MAX, 0.0_f32), |(low, high), level| {
        (low.min(level), high.max(level))
    });
    low >= high * EVEN
}

/// How many samples there are between two waves, if the sound repeats itself as
/// often as a voice does.
fn tone(block: &[f32]) -> Option<usize> {
    let block: Vec<_> = block
        .windows(SMOOTH)
        .map(|samples| samples.iter().sum::<f32>())
        .collect();
    let length = block.len() - DEEP - 1;
    let alike = |distance: usize| {
        let (mut both, mut first, mut second) = (0.0, 1.0, 1.0);
        for (a, b) in block[..length].iter().zip(&block[distance..]) {
            both += a * b;
            first += a * a;
            second += b * b;
        }
        both / (first * second).sqrt()
    };
    let (mut before, mut here) = (alike(HIGH - 1), alike(HIGH));
    for distance in HIGH + 1..=DEEP + 1 {
        let after = alike(distance);
        if here > TONE && here >= before && here >= after {
            return Some(distance - 1);
        }
        (before, here) = (here, after);
    }
    None
}

/// Keeps the sound of the room back until somebody speaks.
#[derive(Debug, Default)]
pub(crate) struct Gate {
    ear: Ear,
    kept: VecDeque<Vec<u8>>,
    is_open: bool,
}

/// What passed the gate.
#[derive(Debug, Default)]
pub(crate) struct Passed {
    pub sound: Vec<Vec<u8>>,
    pub has_voice: bool,
}

impl Gate {
    /// `is_covered` means that a voice now would not be the user, such as while
    /// the computer plays a video.
    pub(crate) fn pass(&mut self, piece: Vec<u8>, is_covered: bool) -> Passed {
        let has_voice = self.ear.hear(&piece);
        if self.is_open {
            return Passed {
                sound: vec![piece],
                has_voice,
            };
        }
        if is_covered {
            self.kept.clear();
            self.ear.voices.clear();
            return Passed::default();
        }
        keep(&mut self.kept, piece, KEPT);
        if !self.ear.is_sure() {
            return Passed::default();
        }
        self.is_open = true;
        Passed {
            sound: self.kept.drain(..).collect(),
            has_voice: true,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.is_open
    }

    /// Whether somebody speaks now, also if it is open.
    pub(crate) fn has_voice(&self) -> bool {
        self.ear.is_sure()
    }

    /// Lets everything through, also a voice that is too quiet to notice.
    /// Returns the last sound from before.
    pub(crate) fn let_in(&mut self) -> Vec<Vec<u8>> {
        self.is_open = true;
        self.kept.drain(..).collect()
    }

    /// The sentence is over.
    pub(crate) fn close(&mut self) {
        self.is_open = false;
        self.ear.voices.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    const RATE: f32 = SAMPLE_RATE as f32;
    const PIECE_SAMPLES: usize = BLOCK * 2;

    /// Numbers that look random but are always the same.
    struct Noise(u32);

    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / 8_388_608.0 - 1.0
        }
    }

    /// Makes sound of so many seconds. `wave` gets the time.
    fn sound(seconds: f32, mut wave: impl FnMut(f32) -> f32) -> Vec<Vec<u8>> {
        let samples: Vec<_> = (0..(seconds * RATE) as usize)
            .map(|at| wave(at as f32 / RATE) as i16)
            .collect();
        samples
            .as_chunks::<PIECE_SAMPLES>()
            .0
            .iter()
            .map(|piece| piece.iter().flat_map(|s| s.to_le_bytes()).collect())
            .collect()
    }

    fn room(seconds: f32, level: f32) -> Vec<Vec<u8>> {
        let mut noise = Noise(7);
        sound(seconds, |_| noise.next() * level)
    }

    /// Syllables of 180 ms with breaks of 70 ms, with many tones on top of each
    /// other as in a throat.
    fn voice(seconds: f32, pitch: f32, level: f32) -> Vec<Vec<u8>> {
        let mut noise = Noise(9);
        sound(seconds, |time| {
            let syllable = (time % 0.25 / 0.18).min(1.0);
            let shape = (syllable * TAU / 2.0).sin();
            let tones: f32 = (1..12)
                .map(|n| (TAU * pitch * n as f32 * time).sin() / n as f32)
                .sum();
            tones * shape * level + noise.next() * 60.0
        })
    }

    /// When the gate opens, in seconds, and how much came out of it.
    fn opens(gate: &mut Gate, pieces: Vec<Vec<u8>>) -> Option<(f32, usize)> {
        for (number, piece) in pieces.into_iter().enumerate() {
            let passed = gate.pass(piece, false);
            if !passed.sound.is_empty() {
                return Some(((number + 1) as f32 * 0.08, passed.sound.len()));
            }
        }
        None
    }

    #[test]
    fn a_voice_opens_it_at_once_and_nothing_is_lost() {
        for pitch in [90.0, 120.0, 220.0, 330.0] {
            let mut gate = Gate::default();
            assert_eq!(opens(&mut gate, room(3.0, 80.0)), None);
            let (after, pieces) = opens(&mut gate, voice(2.0, pitch, 2_000.0)).expect("a voice");
            assert!(after <= 0.4, "{pitch} Hz took {after} s");
            assert_eq!(pieces, KEPT);
        }
    }

    #[test]
    fn a_voice_is_noticed_in_a_loud_room_and_right_after_the_start() {
        let mut gate = Gate::default();
        assert_eq!(opens(&mut gate, room(4.0, 700.0)), None);
        let hiss = room(2.0, 700.0);
        let both = voice(2.0, 130.0, 1_500.0).into_iter().zip(hiss);
        let both = both.map(|(voice, hiss)| {
            let sample = |piece: &[u8], at: usize| i16::from_le_bytes([piece[at], piece[at + 1]]);
            (0..voice.len())
                .step_by(2)
                .flat_map(|at| (sample(&voice, at) + sample(&hiss, at)).to_le_bytes())
                .collect()
        });
        let (after, _) = opens(&mut gate, both.collect()).expect("a voice");
        assert!(after <= 0.4, "it took {after} s");
        assert!(opens(&mut Gate::default(), voice(1.0, 130.0, 2_000.0)).is_some());
    }

    #[test]
    fn noises_do_not_open_it() {
        let mut noise = Noise(3);
        // Wind, a shower, a loud fan.
        let hiss = sound(5.0, |_| noise.next() * 6_000.0);
        assert_eq!(opens(&mut Gate::default(), hiss), None);
        // Keys: short clicks with a ring, eight a second.
        let mut noise = Noise(5);
        let keys = sound(5.0, |time| {
            let since = time % 0.12;
            let ring = (TAU * 260.0 * since).sin() * 5_000.0 * (-since * 60.0).exp();
            noise.next() * 9_000.0 * (-since * 150.0).exp() + ring
        });
        assert_eq!(opens(&mut Gate::default(), keys), None);
        // A door: deep and short.
        let door = sound(2.0, |time| {
            (TAU * 45.0 * time).sin() * 12_000.0 * (-time * 12.0).exp()
        });
        assert_eq!(opens(&mut Gate::default(), door), None);
        // The hum of a power supply.
        let hum = sound(5.0, |time| (TAU * 50.0 * time).sin() * 3_000.0);
        assert_eq!(opens(&mut Gate::default(), hum), None);
        // A short beep.
        let mut gate = Gate::default();
        let beep = sound(0.08, |time| (TAU * 300.0 * time).sin() * 8_000.0);
        assert_eq!(opens(&mut gate, beep), None);
        assert_eq!(opens(&mut gate, room(1.0, 50.0)), None);
    }

    #[test]
    fn a_tone_that_stays_becomes_a_part_of_the_room() {
        let mut gate = Gate::default();
        let tone = |seconds| sound(seconds, |time| (TAU * 200.0 * time).sin() * 3_000.0);
        assert!(opens(&mut gate, tone(1.0)).is_some());
        for piece in tone(4.0) {
            gate.pass(piece, false);
        }
        gate.close();
        assert_eq!(opens(&mut gate, tone(3.0)), None);
    }

    #[test]
    fn what_the_computer_plays_does_not_open_it() {
        let mut gate = Gate::default();
        for piece in voice(3.0, 130.0, 3_000.0) {
            assert!(gate.pass(piece, true).sound.is_empty());
        }
        // Nothing of it is sent later either.
        let mut pieces = room(0.16, 60.0);
        pieces.extend(voice(1.0, 130.0, 9_000.0));
        let (after, sent) = opens(&mut gate, pieces).expect("the user");
        assert!(sent as f32 * 0.08 <= after + 0.01);
    }

    #[test]
    fn it_stays_open_until_it_is_closed() {
        let mut gate = Gate::default();
        assert!(opens(&mut gate, voice(1.0, 130.0, 2_000.0)).is_some());
        for piece in room(1.0, 60.0) {
            let passed = gate.pass(piece, true);
            assert_eq!((passed.sound.len(), passed.has_voice), (1, false));
        }
        gate.close();
        assert_eq!(opens(&mut gate, room(1.0, 60.0)), None);
    }

    /// Prints what a real recording does. It is never sent anywhere.
    #[test]
    #[ignore = "needs a recording in SKYMITT_SOUND: 16 bit, one channel, 16,000 samples a second"]
    fn a_recording() {
        let path = std::env::var("SKYMITT_SOUND").expect("a recording");
        let sound = std::fs::read(path).expect("a file");
        let mut gate = Gate::default();
        let mut quiet = 0;
        let pieces = sound[44..].as_chunks::<{ PIECE_SAMPLES * 2 }>().0;
        for (number, piece) in pieces.iter().enumerate() {
            let at = (number + 1) as f32 * 0.08;
            let was_open = gate.is_open();
            let passed = gate.pass(piece.to_vec(), false);
            quiet = if passed.has_voice { 0 } else { quiet + 1 };
            if gate.is_open() && !was_open {
                println!("{at:6.2} s opens with {} pieces", passed.sound.len());
            } else if was_open && quiet == 12 {
                println!("{at:6.2} s closes");
                gate.close();
            }
        }
    }

    /// What the detector sees in this room, in numbers. The sound is not kept.
    #[test]
    #[ignore = "opens the real microphone for 25 seconds"]
    fn what_the_room_is_like() {
        use crate::microphone::{Microphone, SoundSource};
        let begin = std::time::Instant::now();
        let microphone = Microphone::open(SoundSource::Microphone).expect("a microphone");
        println!("open after {:?}", begin.elapsed());
        let mut ear = Ear::default();
        for second in 0..25 {
            let (mut loudest, mut loud, mut even, mut voices) = (0.0_f32, 0, 0, 0);
            let mut pitches = Vec::new();
            for piece in microphone.sound().iter().take(12) {
                let room = ear.room();
                voices += u32::from(ear.hear(&piece));
                let samples = piece.as_chunks::<2>().0.iter();
                let samples: Vec<_> = samples.map(|s| f32::from(i16::from_le_bytes(*s))).collect();
                for block in samples.as_chunks::<BLOCK>().0 {
                    let mean = block.iter().sum::<f32>() / BLOCK as f32;
                    let block: Vec<_> = block.iter().map(|s| s - mean).collect();
                    let level = loudness(&block);
                    loudest = loudest.max(level);
                    if level > QUIET.max(room * ABOVE_ROOM) {
                        loud += 1;
                        even += u32::from(is_even(&block));
                        pitches.extend(tone(&block).map(|at| SAMPLE_RATE as usize / at));
                    }
                }
            }
            println!(
                "{second:3} s: room {:5.0}, loudest {loudest:6.0}, loud {loud:2}, even {even:2}, voices {voices:2}, tones {pitches:?}",
                ear.room()
            );
        }
    }
}
