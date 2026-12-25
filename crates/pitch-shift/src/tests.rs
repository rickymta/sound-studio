use super::*;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

const RATE: usize = 48_000;
const BLOCK: usize = 480;

/// Interleaved stereo sine, the right channel at half the level.
fn sine(freq: f32, amplitude: f32, frames: usize) -> Vec<f32> {
    let step = freq as f64 / RATE as f64;
    (0..frames)
        .flat_map(|i| {
            let phase = (i as f64 * step).fract() as f32;
            let s = amplitude * (phase * TAU).sin();
            [s, s * 0.5]
        })
        .collect()
}

fn run(shifter: &mut PitchShifter, input: &[f32]) -> Vec<f32> {
    let mut output = vec![f32::NAN; input.len()];
    for (i, o) in input.chunks(BLOCK * 2).zip(output.chunks_mut(BLOCK * 2)) {
        shifter.process(i, o);
    }
    output
}

fn channel(stereo: &[f32], index: usize) -> Vec<f32> {
    stereo.iter().skip(index).step_by(2).copied().collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
}

/// Frequency from the first and last rising zero crossings, placed between samples.
fn frequency(x: &[f32]) -> f32 {
    let crossings: Vec<f64> = x
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 + (-w[0] / (w[1] - w[0])) as f64)
        .collect();
    let periods = (crossings.len() - 1) as f64;
    (periods * RATE as f64 / (crossings[crossings.len() - 1] - crossings[0])) as f32
}

fn largest_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn pitch_accuracy() {
    let input = sine(440.0, 0.5, 2 * RATE);
    for n in -6..=6 {
        let mut shifter = PitchShifter::new();
        shifter.set_semitones(n);
        let output = run(&mut shifter, &input);
        let expected = 440.0 * 2f32.powf(n as f32 / 12.0);
        for (index, level) in [(0, 0.5), (1, 0.25)] {
            let steady = &channel(&output, index)[RATE..];
            let got = frequency(steady);
            assert!(
                (got / expected - 1.0).abs() < 0.005,
                "key {n}, channel {index}: {got} Hz instead of {expected} Hz"
            );
            let gain = rms(steady) / (level / 2f32.sqrt());
            assert!(
                (0.89..1.12).contains(&gain),
                "key {n}, channel {index}: level changed by a factor of {gain}"
            );
        }
    }
}

#[test]
fn latency_limit() {
    let mut shifter = PitchShifter::new();
    assert_eq!(shifter.latency_frames(), 0, "key 0 must add nothing");
    for n in [-6, -1, 1, 6] {
        shifter.set_semitones(n);
        let latency = shifter.latency_frames();
        assert!((1..=4800).contains(&latency), "key {n}: {latency} frames");
    }
}

/// The reported latency is where the sound really comes out.
#[test]
fn latency_is_reported_correctly() {
    let mut shifter = PitchShifter::new();
    shifter.set_semitones(1);
    let centre = RATE as f32;
    let mut input = sine(440.0, 0.5, 2 * RATE);
    for (i, frame) in input.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let x = (i as f32 - centre) / 2400.0;
        let envelope = (-x * x).exp();
        frame.iter_mut().for_each(|s| *s *= envelope);
    }
    let output = channel(&run(&mut shifter, &input), 0);
    let energy: f64 = output.iter().map(|s| (s * s) as f64).sum();
    let moment: f64 = output
        .iter()
        .enumerate()
        .map(|(i, s)| i as f64 * (s * s) as f64)
        .sum();
    let measured = moment / energy - centre as f64;
    let reported = shifter.latency_frames() as f64;
    assert!(
        (measured - reported).abs() < 240.0,
        "measured {measured}, reported {reported}"
    );
}

#[test]
fn pitch_toggle_no_click() {
    let input = sine(440.0, 0.5, 3 * RATE);
    let second = RATE * 2;
    let mut shifter = PitchShifter::new();
    let mut output = run(&mut shifter, &input[..second]);
    shifter.set_semitones(3);
    output.extend(run(&mut shifter, &input[second..2 * second]));
    shifter.set_semitones(0);
    output.extend(run(&mut shifter, &input[2 * second..]));

    assert_eq!(
        output[..second],
        input[..second],
        "key 0 must not touch the music"
    );
    let after = 2 * second + 2 * 2400;
    assert_eq!(output[after..], input[after..], "back at key 0 after 50 ms");

    let left = channel(&output, 0);
    let shifted = frequency(&left[RATE + RATE / 2..2 * RATE]);
    assert!((shifted / 523.25 - 1.0).abs() < 0.005, "{shifted} Hz");

    // The steepest slope of the shifted sine is 0.034 a sample.
    let step = largest_step(&left);
    assert!(step < 0.045, "jump of {step}");
    for (i, part) in left.chunks(RATE / 50).enumerate() {
        let level = rms(part);
        assert!(level > 0.12, "hole in the music at {} ms: {level}", i * 20);
    }
}

/// Dragging the key back and forth faster than the crossfade.
#[test]
fn quick_key_changes_do_not_click() {
    let input = sine(440.0, 0.5, 2 * RATE);
    let mut shifter = PitchShifter::new();
    let mut output = vec![0.0; input.len()];
    let keys = [0, 2, 0, 1, 2, 3, 0, 3, 0, 0, -2, 0];
    for (i, (from, to)) in input
        .chunks(BLOCK * 2)
        .zip(output.chunks_mut(BLOCK * 2))
        .enumerate()
    {
        // Hold for 30 ms at first, then for 170 ms.
        let hold = if i < 60 { 3 } else { 17 };
        shifter.set_semitones(keys[i / hold % keys.len()]);
        shifter.process(from, to);
    }
    let step = largest_step(&channel(&output, 0));
    assert!(step < 0.06, "jump of {step}");
}

/// One bad sample from a driver must not stay in the phase memory for good.
#[test]
fn recovers_from_broken_samples() {
    let mut shifter = PitchShifter::new();
    shifter.set_semitones(2);
    let mut input = sine(440.0, 0.5, 2 * RATE);
    input[20_000] = f32::NAN;
    input[20_101] = f32::INFINITY;
    input[20_202] = 1.0e30;
    let output = run(&mut shifter, &input);
    assert!(output[24_000..].iter().all(|s| s.is_finite()));
    let steady = &channel(&output, 0)[RATE..];
    assert!((frequency(steady) / 493.88 - 1.0).abs() < 0.005);
    assert!((0.3..0.4).contains(&rms(steady)), "{}", rms(steady));
}

/// WASAPI hands over whatever it has, not neat 10 ms blocks.
#[test]
fn any_block_size_gives_the_same_pitch() {
    let mut shifter = PitchShifter::new();
    shifter.set_semitones(-3);
    let input = sine(440.0, 0.5, 2 * RATE);
    let mut output = vec![0.0; input.len()];
    let mut at = 0;
    for frames in [1, 0, 441, 1056, 7, 5000, 479].into_iter().cycle() {
        let end = (at + frames * 2).min(input.len());
        shifter.process(&input[at..end], &mut output[at..end]);
        at = end;
        if at == input.len() {
            break;
        }
    }
    let left = &channel(&output, 0)[RATE..];
    assert!((frequency(left) / 369.99 - 1.0).abs() < 0.005);
    assert!(largest_step(left) < 0.03);
}

#[test]
fn key_is_limited_to_six() {
    let mut shifter = PitchShifter::new();
    shifter.set_semitones(40);
    let output = run(&mut shifter, &sine(440.0, 0.5, 2 * RATE));
    let got = frequency(&channel(&output, 0)[RATE..]);
    assert!((got / 622.25 - 1.0).abs() < 0.005, "{got} Hz");
}

/// `cargo test -p pitch-shift --release -- --ignored --nocapture`
#[test]
#[ignore = "timing, only meaningful in release"]
fn block_time() {
    // Broadband music-like input, then a fade into very quiet samples.
    let mut seed = 1u32;
    let mut noise = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed as f32 / u32::MAX as f32 - 0.5
    };
    for (name, level) in [("music", 0.5f32), ("almost silent", 1.0e-19)] {
        let input: Vec<f32> = sine(440.0, 0.5, 20 * RATE)
            .into_iter()
            .map(|s| (s + noise()) * level)
            .collect();
        for n in [-6, 6] {
            let mut shifter = PitchShifter::new();
            shifter.set_semitones(n);
            let mut output = vec![0.0; BLOCK * 2];
            let mut times: Vec<Duration> = input
                .chunks(BLOCK * 2)
                .map(|block| {
                    let start = Instant::now();
                    shifter.process(block, &mut output);
                    start.elapsed()
                })
                .collect();
            times.sort();
            let mean = times.iter().sum::<Duration>() / times.len() as u32;
            let p99 = times[times.len() * 99 / 100];
            let max = times[times.len() - 1];
            println!("{name}, key {n}: mean {mean:?}, 99 % {p99:?}, max {max:?}");
            assert!(p99 < Duration::from_millis(3));
        }
    }
}
