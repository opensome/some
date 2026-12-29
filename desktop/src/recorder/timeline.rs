//! When what was seen and heard belongs into the file. Everything is counted in samples of sound since
//! the recording began, so that the pictures and the sound can't drift apart, however long it is.

use std::{collections::VecDeque, ops::Range};

/// How many samples a second has.
pub const RATE: u32 = 48_000;

/// One moment of sound, for the left ear and the right one.
pub type Sample = [f32; 2];

/// How far a packet can be from where the last one ended and still go on from there. The clocks of
/// sound cards aren't exact, and a gap for each packet would be heard as a crackle.
const NEAR: u64 = RATE as u64 / 20;

/// The parts of the time since it began that are in the file: all but the pauses.
#[derive(Default)]
pub struct Timeline(Vec<Range<u64>>);

impl Timeline {
    /// Goes on at `now`, or begins.
    pub fn run(&mut self, now: u64) {
        if !self.is_running() {
            self.0.push(now..u64::MAX);
        }
    }

    pub fn pause(&mut self, now: u64) {
        if let Some(last) = self.0.last_mut().filter(|part| part.end == u64::MAX) {
            last.end = now.max(last.start);
        }
    }

    pub fn is_running(&self) -> bool {
        self.0.last().is_some_and(|part| part.end == u64::MAX)
    }

    /// How long the file is at `now`.
    pub fn length(&self, now: u64) -> u64 {
        let part = |part: &Range<u64>| part.end.min(now).saturating_sub(part.start);
        self.0.iter().map(part).sum()
    }

    /// What comes into the file after the first `written` samples of it, as far as it is before `until`
    /// and without a pause in it.
    pub fn next(&self, written: u64, until: u64) -> Option<Range<u64>> {
        let mut left = written;
        for part in &self.0 {
            let length = part.end - part.start;
            if left < length {
                let range = part.start + left..part.end.min(until);
                return (!range.is_empty()).then_some(range);
            }
            left -= length;
        }
        None
    }
}

/// The sound of one source, until it is mixed.
#[derive(Default)]
pub struct Track {
    /// Where the first of the samples belongs
    start: u64,
    samples: VecDeque<Sample>,
}

impl Track {
    fn end(&self) -> u64 {
        self.start + self.samples.len() as u64
    }

    /// Adds a packet that was heard from `at` on. Nothing comes while nothing plays, which is silence.
    pub fn put(&mut self, at: i64, packet: &[Sample]) {
        let end = self.end();
        let goes_on = !self.samples.is_empty() && at.abs_diff(end as i64) < NEAR;
        let at = if goes_on { end as i64 } else { at };
        // What is too late, or from before it began.
        let late = (end as i64 - at).max(0) as usize;
        let Some(packet) = packet.get(late..).filter(|packet| !packet.is_empty()) else {
            return;
        };
        let gap = (at + late as i64) as u64 - end;
        if self.samples.is_empty() {
            self.start += gap;
        } else {
            self.samples.extend((0..gap).map(|_| [0.; 2]));
        }
        self.samples.extend(packet);
    }

    /// Lets go of all that is before `until`, such as in a pause.
    pub fn forget(&mut self, until: u64) {
        let gone = until
            .saturating_sub(self.start)
            .min(self.samples.len() as u64);
        self.samples.drain(..gone as usize);
        self.start = self.start.max(until);
    }

    /// Adds what belongs at `range` to `mix`, and forgets all until its end.
    pub fn mix_into(&mut self, range: &Range<u64>, mix: &mut [Sample]) {
        while self.start < range.end {
            let Some([left, right]) = self.samples.pop_front() else {
                self.start = range.end;
                break;
            };
            if let Some(at) = self.start.checked_sub(range.start) {
                let sum = &mut mix[at as usize];
                *sum = [sum[0] + left, sum[1] + right];
            }
            self.start += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUD: Sample = [0.5; 2];

    #[test]
    fn pauses_are_left_out() {
        let mut time = Timeline::default();
        assert_eq!((time.length(50), time.next(0, 50)), (0, None));
        time.run(100);
        time.pause(300);
        time.run(1000);
        assert_eq!(time.length(900), 200);
        assert_eq!(time.length(1100), 300);
        assert_eq!(time.next(0, 250), Some(100..250));
        assert_eq!(time.next(150, 2000), Some(250..300));
        assert_eq!(time.next(200, 900), None, "it hasn't gone on yet");
        assert_eq!(time.next(200, 1100), Some(1000..1100));
        assert_eq!(time.next(300, 1100), None);
    }

    fn mixed(track: &mut Track, range: Range<u64>) -> Vec<f32> {
        let mut mix = vec![[0.; 2]; (range.end - range.start) as usize];
        track.mix_into(&range, &mut mix);
        mix.iter().map(|sample| sample[0]).collect()
    }

    #[test]
    fn what_was_not_heard_is_silent() {
        let mut track = Track::default();
        track.put(-2, &[LOUD; 4]);
        assert_eq!(mixed(&mut track, 0..4), [0.5, 0.5, 0., 0.]);
        // Long after the last one, so it is where it says.
        track.put(10_000, &[LOUD; 2]);
        track.put(20_000, &[LOUD; 1]);
        assert_eq!(mixed(&mut track, 9_999..10_003), [0., 0.5, 0.5, 0.]);
        assert_eq!(mixed(&mut track, 19_999..20_001), [0., 0.5]);
    }

    #[test]
    fn packets_that_are_a_little_off_join() {
        let mut track = Track::default();
        track.put(0, &[LOUD; 480]);
        track.put(500, &[LOUD; 480]);
        track.put(940, &[LOUD; 480]);
        assert!(mixed(&mut track, 0..1440).iter().all(|it| *it == 0.5));
        assert_eq!(mixed(&mut track, 1440..1441), [0.]);
    }

    #[test]
    fn what_comes_too_late_is_lost() {
        let mut track = Track::default();
        assert_eq!(mixed(&mut track, 0..4), [0.; 4]);
        track.put(2, &[LOUD; 4]);
        assert_eq!(mixed(&mut track, 4..7), [0.5, 0.5, 0.]);
    }

    #[test]
    fn what_was_heard_in_a_pause_is_not_kept() {
        let mut track = Track::default();
        track.put(0, &[LOUD; 4]);
        track.forget(2);
        assert_eq!(track.samples.len(), 2);
        track.forget(1);
        assert_eq!(mixed(&mut track, 2..5), [0.5, 0.5, 0.]);
        track.put(5, &[LOUD; 4]);
        track.forget(100);
        assert!(track.samples.is_empty());
        track.put(100, &[LOUD; 1]);
        assert_eq!(mixed(&mut track, 99..102), [0., 0.5, 0.]);
    }

    #[test]
    fn two_sources_add_up() {
        let (mut one, mut other) = (Track::default(), Track::default());
        one.put(0, &[LOUD; 2]);
        other.put(1, &[LOUD; 2]);
        let mut mix = [[0.; 2]; 3];
        one.mix_into(&(0..3), &mut mix);
        other.mix_into(&(0..3), &mut mix);
        assert_eq!(mix, [[0.5; 2], [1.; 2], [0.5; 2]]);
    }
}
