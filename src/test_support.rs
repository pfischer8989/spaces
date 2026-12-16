//! Test-only support: deterministic test signals, a multi-block render
//! helper, reverb measurements and a counting allocator.
//!
//! Compiled only under `cfg(test)`; nothing here reaches the plugin binary.
//! The signals are generated in code (no fixture files) and seeded, so every
//! run sees the same input. Tests assert properties of the output, not exact
//! samples, except where the plugin promises a bit-exact passthrough.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use aura::prelude::*;

// ---------------------------------------------------------------------------
// Signals
// ---------------------------------------------------------------------------

/// A seeded Karplus-Strong pluck at `freq` Hz, peak about 0.8: a noise burst
/// in a delay line of one period, averaged on every pass so it decays like a
/// string. Deterministic for a given seed.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
pub(crate) fn test_signal(freq: f32, sample_rate: f32, seconds: f32, seed: u32) -> Vec<f32> {
    let frames = (sample_rate * seconds).round() as usize;
    let period = ((sample_rate / freq).round() as usize).max(2);
    // xorshift32, never zero.
    let mut state = seed.max(1);
    let mut line: Vec<f32> = (0..period)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            0.8 * ((state as f32 / u32::MAX as f32) * 2.0 - 1.0)
        })
        .collect();
    let mut out = Vec::with_capacity(frames);
    let mut pos = 0;
    for _ in 0..frames {
        let next = (pos + 1) % period;
        let y = line[pos];
        line[pos] = 0.996 * 0.5 * (line[pos] + line[next]);
        out.push(y);
        pos = next;
    }
    out
}

/// A unit impulse at sample `at`, `frames` long.
pub(crate) fn impulse(frames: usize, at: usize) -> Vec<f32> {
    let mut x = vec![0.0; frames];
    x[at] = 1.0;
    x
}

/// A sine at `freq` Hz and peak `amp`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
pub(crate) fn sine(freq: f32, amp: f32, sample_rate: f32, seconds: f32) -> Vec<f32> {
    let frames = (sample_rate * seconds).round() as usize;
    (0..frames)
        .map(|n| amp * (std::f32::consts::TAU * freq * n as f32 / sample_rate).sin())
        .collect()
}

/// Seeded uniform white noise, peak `amp`.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn noise(frames: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut state = seed.max(1);
    (0..frames)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            amp * ((state as f32 / u32::MAX as f32) * 2.0 - 1.0)
        })
        .collect()
}

/// The largest absolute sample over every channel.
pub(crate) fn peak(channels: &[Vec<f32>]) -> f32 {
    channels.iter().flatten().fold(0.0f32, |m, s| m.max(s.abs()))
}

/// Root-mean-square level.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    let sum: f64 = x.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    #[allow(clippy::cast_possible_truncation)]
    let r = (sum / x.len() as f64).sqrt() as f32;
    r
}

/// The largest sample-to-sample step in `x[from..to]`, over every channel:
/// a click or zipper noise shows up as a step far above the signal's own.
pub(crate) fn max_step(channels: &[Vec<f32>], from: usize, to: usize) -> f32 {
    channels
        .iter()
        .map(|ch| {
            let to = to.min(ch.len());
            (from.max(1)..to).fold(0.0f32, |m, i| m.max((ch[i] - ch[i - 1]).abs()))
        })
        .fold(0.0, f32::max)
}

/// The correlation coefficient of `a` and `b` (−1 to 1).
pub(crate) fn correlation(a: &[f32], b: &[f32]) -> f32 {
    let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
    for (&x, &y) in a.iter().zip(b) {
        ab += f64::from(x) * f64::from(y);
        aa += f64::from(x) * f64::from(x);
        bb += f64::from(y) * f64::from(y);
    }
    #[allow(clippy::cast_possible_truncation)]
    let r = (ab / (aa * bb).sqrt().max(1e-30)) as f32;
    r
}

/// The share of `x`'s energy above roughly `hz` (the energy of `x` minus a
/// one-pole lowpass of it, over the energy of `x`): higher is brighter.
pub(crate) fn brightness(x: &[f32], hz: f32, sample_rate: f32) -> f32 {
    let c = 1.0 - (-std::f32::consts::TAU * hz / sample_rate).exp();
    let mut low = 0.0f32;
    let (mut high_e, mut all_e) = (0.0f64, 0.0f64);
    for &s in x {
        low += c * (s - low);
        let high = s - low;
        high_e += f64::from(high) * f64::from(high);
        all_e += f64::from(s) * f64::from(s);
    }
    #[allow(clippy::cast_possible_truncation)]
    let share = (high_e / all_e.max(1e-30)) as f32;
    share
}

/// The low-frequency RT60 of an impulse response, in seconds: the response
/// lowpassed (three one-poles at 250 Hz, below every machine's damping),
/// Schroeder's backward-integrated energy decay curve, and its slope from
/// −5 dB to −25 dB extrapolated to 60 dB.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn rt60(ir: &[f32], sample_rate: f32) -> f32 {
    let c = 1.0 - (-std::f32::consts::TAU * 250.0 / sample_rate).exp();
    let mut stages = [0.0f64; 3];
    let energy: Vec<f64> = ir
        .iter()
        .map(|&s| {
            let mut v = f64::from(s);
            for st in &mut stages {
                *st += f64::from(c) * (v - *st);
                v = *st;
            }
            v * v
        })
        .collect();
    let mut edc = vec![0.0f64; energy.len()];
    let mut total = 0.0;
    for i in (0..energy.len()).rev() {
        total += energy[i];
        edc[i] = total;
    }
    let start = edc[0];
    assert!(start > 0.0, "rt60: silent impulse response");
    let at = |db: f64| {
        let level = start * 10f64.powf(db / 10.0);
        edc.iter().position(|&e| e <= level).unwrap_or_else(|| panic!("rt60: the response never fell {db} dB"))
    };
    let (i5, i25) = (at(-5.0), at(-25.0));
    3.0 * (i25 - i5) as f32 / sample_rate
}

/// The share of `x`'s energy (Hann-windowed, by a plain DFT) more than
/// `half_width` Hz away from `freq`: for a sine input, the harmonics,
/// grain and noise the path added around it. `x` should be a few thousand
/// samples; the DFT is O(n²).
#[allow(clippy::cast_precision_loss)]
pub(crate) fn off_band_share(x: &[f32], freq: f32, half_width: f32, sample_rate: f32) -> f32 {
    let n = x.len();
    let windowed: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, &s)| f64::from(s) * (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos()))
        .collect();
    let (mut near, mut all) = (0.0f64, 0.0f64);
    for k in 1..n / 2 {
        let w = std::f64::consts::TAU * k as f64 / n as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &s) in windowed.iter().enumerate() {
            let (sin, cos) = (w * i as f64).sin_cos();
            re += s * cos;
            im -= s * sin;
        }
        let energy = re * re + im * im;
        all += energy;
        if (k as f64 * f64::from(sample_rate) / n as f64 - f64::from(freq)).abs() <= f64::from(half_width) {
            near += energy;
        }
    }
    #[allow(clippy::cast_possible_truncation)]
    let share = ((all - near) / all.max(1e-30)) as f32;
    share
}

/// The share of `x`'s energy below `max_hz` (Hann-windowed, by a plain
/// DFT) that lies within `half_width` Hz of any of `freqs`: for a chord,
/// how much of it sits on frequencies its notes do not have, such as the
/// sums and differences a distortion makes of them. O(n²) like
/// [`off_band_share`], over the bins below `max_hz` only.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn share_near(x: &[f32], freqs: &[f32], half_width: f32, max_hz: f32, sample_rate: f32) -> f32 {
    let n = x.len();
    let windowed: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, &s)| f64::from(s) * (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos()))
        .collect();
    let (mut near, mut all) = (0.0f64, 0.0f64);
    for k in 1..n / 2 {
        let hz = k as f64 * f64::from(sample_rate) / n as f64;
        if hz >= f64::from(max_hz) {
            break;
        }
        let w = std::f64::consts::TAU * k as f64 / n as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &s) in windowed.iter().enumerate() {
            let (sin, cos) = (w * i as f64).sin_cos();
            re += s * cos;
            im -= s * sin;
        }
        let energy = re * re + im * im;
        all += energy;
        if freqs.iter().any(|&f| (hz - f64::from(f)).abs() <= f64::from(half_width)) {
            near += energy;
        }
    }
    #[allow(clippy::cast_possible_truncation)]
    let share = (near / all.max(1e-30)) as f32;
    share
}

/// The low-frequency RT60 of a long impulse response, in seconds, from the
/// slope of its level between `from` and `to` seconds (the response
/// lowpassed as in [`rt60`], its energy in quarter-second windows, a
/// least-squares line through their levels in dB). For decays too long to
/// render to −25 dB.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn slope_rt60(ir: &[f32], sample_rate: f32, from: f32, to: f32) -> f32 {
    let c = 1.0 - (-std::f32::consts::TAU * 250.0 / sample_rate).exp();
    let mut stages = [0.0f64; 3];
    let low: Vec<f64> = ir
        .iter()
        .map(|&s| {
            let mut v = f64::from(s);
            for st in &mut stages {
                *st += f64::from(c) * (v - *st);
                v = *st;
            }
            v
        })
        .collect();
    let window = (0.25 * sample_rate) as usize;
    let (start, end) = ((from * sample_rate) as usize, ((to * sample_rate) as usize).min(low.len()));
    let points: Vec<(f64, f64)> = (start..end)
        .step_by(window)
        .filter(|&i| i + window <= end)
        .map(|i| {
            let energy: f64 = low[i..i + window].iter().map(|v| v * v).sum();
            let t = (i + window / 2) as f64 / f64::from(sample_rate);
            (t, 10.0 * energy.max(1e-300).log10())
        })
        .collect();
    let m = points.len() as f64;
    let (sx, sy) = points.iter().fold((0.0, 0.0), |(a, b), &(t, y)| (a + t, b + y));
    let (sxx, sxy) = points.iter().fold((0.0, 0.0), |(a, b), &(t, y)| (a + t * t, b + t * y));
    let slope = (m * sxy - sx * sy) / (m * sxx - sx * sx);
    (-60.0 / slope) as f32
}

/// Writes `channels` (one buffer each, equal lengths) as a 32-bit float WAV
/// file at `sample_rate`.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn write_wav(path: &std::path::Path, channels: &[Vec<f32>], sample_rate: u32) {
    let count = channels.len() as u16;
    let frames = channels.first().map_or(0, Vec::len);
    let data_bytes = (frames * channels.len() * 4) as u32;
    let mut bytes = Vec::with_capacity(44 + data_bytes as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * u32::from(count) * 4).to_le_bytes());
    bytes.extend_from_slice(&(count * 4).to_le_bytes());
    bytes.extend_from_slice(&32u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..frames {
        for ch in channels {
            bytes.extend_from_slice(&ch[i].to_le_bytes());
        }
    }
    std::fs::write(path, bytes).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

/// Panics on the first non-finite sample.
pub(crate) fn assert_finite(channels: &[Vec<f32>], what: &str) {
    for (c, ch) in channels.iter().enumerate() {
        if let Some(i) = ch.iter().position(|s| !s.is_finite()) {
            panic!("{what}: non-finite sample {} at ch={c} i={i}", ch[i]);
        }
    }
}

// ---------------------------------------------------------------------------
// Multi-block rendering
// ---------------------------------------------------------------------------

/// Calls `f(block_index, start, len)` for consecutive blocks of at most
/// `block_size` frames covering `frames`. The last block may be short.
pub(crate) fn for_each_block(frames: usize, block_size: usize, mut f: impl FnMut(usize, usize, usize)) {
    assert!(block_size > 0, "block size must be at least 1");
    let mut start = 0;
    let mut index = 0;
    while start < frames {
        let len = block_size.min(frames - start);
        f(index, start, len);
        start += len;
        index += 1;
    }
}

/// Renders a plugin offline over many blocks, at any sample rate and block
/// size, the way a host would: smoother sample rate, smoothers snapped to
/// their values (as on activation), `init`, `reset`, then one `process`
/// call per block.
///
/// `layout_index` picks the bus layout from `L::bus_layouts()`. Input
/// channels missing from `input` are fed silence. Returns one output buffer
/// per main output channel, `frames` long.
pub(crate) fn render_plugin<L: PluginLogic>(
    params: &L::Params,
    sample_rate: f64,
    block_size: usize,
    layout_index: usize,
    input: &[Vec<f32>],
    frames: usize,
) -> Vec<Vec<f32>> {
    render_plugin_with::<L>(params, sample_rate, block_size, layout_index, input, frames, |_, _, _| {})
}

/// [`render_plugin`], calling `before_block(block_index, start_frame,
/// params)` before each block so a test can automate parameters.
pub(crate) fn render_plugin_with<L: PluginLogic>(
    params: &L::Params,
    sample_rate: f64,
    block_size: usize,
    layout_index: usize,
    input: &[Vec<f32>],
    frames: usize,
    mut before_block: impl FnMut(usize, usize, &L::Params),
) -> Vec<Vec<f32>> {
    let layout = L::bus_layouts()[layout_index];
    let ch_in = layout.main_input_channels() as usize;
    let ch_out = layout.main_output_channels() as usize;

    params.set_sample_rate(sample_rate);
    params.snap_smoothers();
    let mut state = L::init(params, sample_rate);
    #[allow(clippy::cast_possible_truncation)]
    let config = AudioConfig::new(sample_rate, block_size).with_channels(ch_in as u32, ch_out as u32);
    L::reset(&mut state, params, &config);

    let owned_in: Vec<Vec<f32>> = (0..ch_in)
        .map(|c| {
            let mut ch = input.get(c).cloned().unwrap_or_default();
            ch.resize(frames, 0.0);
            ch
        })
        .collect();
    let mut owned_out = vec![vec![0.0f32; frames]; ch_out];

    for_each_block(frames, block_size, |index, start, len| {
        before_block(index, start, params);
        let in_refs: Vec<&[f32]> = owned_in.iter().map(|c| &c[start..start + len]).collect();
        let mut out_refs: Vec<&mut [f32]> = owned_out.iter_mut().map(|c| &mut c[start..start + len]).collect();
        let mut ctx = ProcessContext::new(sample_rate, len).with_process_mode(ProcessMode::Realtime);
        let mut buffer = AudioBuffer::from_slices_checked(&in_refs, &mut out_refs, len);
        let status = L::process(&mut state, params, &mut buffer, &mut ctx);
        assert!(
            matches!(status, ProcessStatus::Continue | ProcessStatus::TailFinished),
            "process returned an error at block {index} (sr={sample_rate}, block={block_size})"
        );
    });
    owned_out
}

// ---------------------------------------------------------------------------
// Counting allocator
// ---------------------------------------------------------------------------

/// Global allocator for the test binary that forwards to `System` and, on
/// threads that opted in, counts every allocation. Counting is per thread,
/// so tests running in parallel never see each other's allocations.
pub(crate) struct CountingAllocator;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

fn note_allocation() {
    // `try_with`: the allocator can run while thread-locals are torn down.
    let counting = COUNTING.try_with(Cell::get).unwrap_or(false);
    if counting {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
    }
}

// SAFETY: every call forwards unchanged to `System`; the counting touches
// only const-initialised thread-locals, which never allocate.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note_allocation();
        // SAFETY: same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

/// Runs `f` and returns its result with the number of heap allocations
/// (including reallocations) it made on this thread.
pub(crate) fn count_allocations<R>(f: impl FnOnce() -> R) -> (R, usize) {
    ALLOCATIONS.with(|n| n.set(0));
    COUNTING.with(|c| c.set(true));
    let result = f();
    COUNTING.with(|c| c.set(false));
    (result, ALLOCATIONS.with(Cell::get))
}

// ---------------------------------------------------------------------------
// Self-tests for the kit
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_signal_is_deterministic_finite_and_bounded() {
        let a = test_signal(196.0, 48_000.0, 0.5, 7);
        assert_eq!(a, test_signal(196.0, 48_000.0, 0.5, 7), "not deterministic for a fixed seed");
        assert_ne!(a, test_signal(196.0, 48_000.0, 0.5, 8), "different seeds should differ");
        assert_eq!(a.len(), 24_000);
        assert_finite(std::slice::from_ref(&a), "test_signal");
        let peak = a.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak <= 0.8 && peak > 1e-3, "peak {peak}");
    }

    #[test]
    fn measurements_measure() {
        let sr = 8_000.0;
        // An exponential decay of exactly 60 dB per second.
        #[allow(clippy::cast_precision_loss)]
        let ir: Vec<f32> = noise(16_000, 1.0, 3)
            .iter()
            .enumerate()
            .map(|(n, s)| s * 10f32.powf(-3.0 * n as f32 / sr))
            .collect();
        let t = rt60(&ir, sr);
        assert!((t - 1.0).abs() < 0.1, "rt60 of a 1 s decay measured {t}");

        let a = noise(4_000, 1.0, 5);
        assert!((correlation(&a, &a) - 1.0).abs() < 1e-6);
        assert!(correlation(&a, &noise(4_000, 1.0, 6)).abs() < 0.1);
        assert!(brightness(&a, 1_000.0, sr) > brightness(&sine(100.0, 1.0, sr, 0.5), 1_000.0, sr));
        assert!((rms(&[1.0, -1.0]) - 1.0).abs() < 1e-6);
        assert_eq!(peak(&[vec![0.5, -0.75]]), 0.75);
        assert_eq!(max_step(&[vec![0.0, 0.5, 0.25]], 0, 3), 0.5);
        assert_eq!(impulse(4, 2), vec![0.0, 0.0, 1.0, 0.0]);

        // The slope-fitted RT60 of the same 1 s decay.
        let t = slope_rt60(&ir, sr, 0.1, 1.5);
        assert!((t - 1.0).abs() < 0.1, "slope_rt60 of a 1 s decay measured {t}");
        // A pure sine sits inside its band; a square wave's odd harmonics do not.
        let pure = sine(500.0, 1.0, sr, 0.512);
        assert!(off_band_share(&pure, 500.0, 40.0, sr) < 1e-4);
        let square: Vec<f32> = pure.iter().map(|s| s.signum()).collect();
        let share = off_band_share(&square, 500.0, 40.0, sr);
        assert!(share > 0.15 && share < 0.25, "a square wave's harmonics hold {share} of its energy");
        // A square wave's third harmonic holds about a ninth of its energy
        // below 2 kHz (fundamental 1, third 1/9, all in power ratios); a
        // pure sine has none there.
        let third = share_near(&square, &[1_500.0], 40.0, 2_000.0, sr);
        assert!(third > 0.08 && third < 0.12, "a square wave's third harmonic holds {third} below 2 kHz");
        assert!(share_near(&pure, &[1_500.0], 40.0, 2_000.0, sr) < 1e-4);
    }

    #[test]
    fn for_each_block_covers_every_frame_once() {
        for &(frames, block) in &[(0usize, 1usize), (1, 1), (10, 3), (4096, 4096), (5000, 4096)] {
            let mut covered = 0;
            let mut next = 0;
            for_each_block(frames, block, |_, start, len| {
                assert_eq!(start, next);
                assert!(len >= 1 && len <= block);
                next = start + len;
                covered += len;
            });
            assert_eq!(covered, frames);
        }
    }

    #[test]
    fn counting_allocator_sees_allocations() {
        let (_, none) = count_allocations(|| std::hint::black_box(1 + 1));
        assert_eq!(none, 0);
        let (v, some) = count_allocations(|| std::hint::black_box(vec![0u8; 64]));
        assert_eq!(v.len(), 64);
        assert!(some >= 1, "a Vec allocation was not counted");
    }
}
