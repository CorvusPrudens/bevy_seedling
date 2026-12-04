//! The node's output must not depend on how the stream is split into blocks.

use std::{num::NonZeroU32, time::Duration};

use firewheel::{
    StreamInfo,
    clock::InstantSamples,
    dsp::{buffer::ConstSequentialBuffer, declick::DeclickValues},
    log::{RealtimeLoggerConfig, realtime_logger},
    mask::{ConnectedMask, ConstantMask, SilenceMask},
    node::{
        AudioNode, AudioNodeProcessor, ConstructProcessorContext, NodeID, ProcBuffers, ProcExtra,
        ProcInfo, ProcStore, ProcessStatus, StreamStatus,
    },
};
use firewheel_ircam_hrtf::{HrtfConfig, HrtfNode};
use glam::Vec3;

const SAMPLE_RATE: u32 = 48_000;
const MAX_BLOCK_FRAMES: usize = 1024;
const TOTAL_FRAMES: usize = 8_192;

/// Block size sequences, each cycled. Only 512 is a multiple of the
/// default slice length.
const BLOCK_SIZES: &[&[usize]] = &[&[512], &[682], &[100], &[682, 37, 512, 1, 300]];

/// Deterministic white noise in `[-0.5, 0.5]`.
fn noise(seed: u32, len: usize) -> Vec<f32> {
    let mut state = seed;

    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / (1 << 24) as f32 - 0.5
        })
        .collect()
}

/// Renders [`TOTAL_FRAMES`] of noise, cycling through `block_sizes`.
///
/// Unwritten output frames are left as NaN.
fn render(block_sizes: &[usize]) -> (Vec<f32>, Vec<f32>) {
    let sample_rate = NonZeroU32::new(SAMPLE_RATE).unwrap();
    let stream_info = StreamInfo {
        sample_rate,
        sample_rate_recip: (SAMPLE_RATE as f64).recip(),
        prev_sample_rate: sample_rate,
        max_block_frames: NonZeroU32::new(MAX_BLOCK_FRAMES as u32).unwrap(),
        ..Default::default()
    };

    let node = HrtfNode {
        offset: Vec3::new(2.0, 0.5, -1.0),
        ..Default::default()
    };
    let mut custom_state = None;
    let mut processor = node
        .construct_processor(
            &HrtfConfig::default(),
            ConstructProcessorContext::new(NodeID::DANGLING, &stream_info, &mut custom_state),
        )
        .unwrap();

    let (logger, _logger_main_thread) = realtime_logger(RealtimeLoggerConfig::default());
    let mut extra = ProcExtra {
        scratch_buffers: ConstSequentialBuffer::new(MAX_BLOCK_FRAMES),
        declick_values: DeclickValues::new(stream_info.declick_frames),
        logger,
        store: ProcStore::with_capacity(0),
    };

    let input_left = noise(1, TOTAL_FRAMES);
    let input_right = noise(2, TOTAL_FRAMES);
    let mut output_left = Vec::with_capacity(TOTAL_FRAMES);
    let mut output_right = Vec::with_capacity(TOTAL_FRAMES);

    let mut start = 0;
    for &block_size in block_sizes.iter().cycle() {
        let frames = block_size.min(TOTAL_FRAMES - start);
        if frames == 0 {
            break;
        }
        let end = start + frames;

        let mut left = vec![f32::NAN; frames];
        let mut right = vec![f32::NAN; frames];

        let info = ProcInfo {
            frames,
            in_silence_mask: SilenceMask::NONE_SILENT,
            out_silence_mask: SilenceMask::NONE_SILENT,
            in_constant_mask: ConstantMask::NONE_CONSTANT,
            out_constant_mask: ConstantMask::NONE_CONSTANT,
            in_connected_mask: ConnectedMask::STEREO_CONNECTED,
            out_connected_mask: ConnectedMask::STEREO_CONNECTED,
            sample_rate,
            sample_rate_recip: stream_info.sample_rate_recip,
            clock_samples: InstantSamples(start as i64),
            total_cpu_seconds_recip: SAMPLE_RATE as f64 / frames as f64,
            duration_since_stream_start: Duration::from_secs_f64(start as f64 / SAMPLE_RATE as f64),
            stream_status: StreamStatus::empty(),
            dropped_frames: 0,
            process_to_playback_delay: None,
            did_just_unbypass: false,
        };

        let status = processor.process(
            &info,
            ProcBuffers {
                inputs: &[&input_left[start..end], &input_right[start..end]],
                outputs: &mut [&mut left, &mut right],
            },
            &mut extra,
        );

        match status {
            ProcessStatus::OutputsModified | ProcessStatus::OutputsModifiedWithMask(_) => {}
            other => panic!("the input isn't silent, but the node returned {other:?}"),
        }

        output_left.extend_from_slice(&left);
        output_right.extend_from_slice(&right);
        start = end;
    }

    (output_left, output_right)
}

fn peak(samples: &[f32]) -> f32 {
    samples
        .iter()
        .fold(0.0, |peak, sample| peak.max(sample.abs()))
}

fn max_difference(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());

    a.iter()
        .zip(b)
        .fold(0.0, |max, (a, b)| max.max((a - b).abs()))
}

/// Blocks must be written in full, whatever their size.
#[test]
fn every_output_frame_is_written() {
    for block_sizes in BLOCK_SIZES {
        let (left, right) = render(block_sizes);

        let unwritten = left
            .iter()
            .zip(&right)
            .filter(|(left, right)| left.is_nan() || right.is_nan())
            .count();

        assert_eq!(
            unwritten, 0,
            "{unwritten} frames were left unwritten with block sizes {block_sizes:?}"
        );
    }
}

/// One slice per block needs no padding, so it serves as the reference.
/// Other block sizes must produce the same samples at the same positions.
#[test]
fn output_is_independent_of_block_size() {
    let slice_len = HrtfConfig::default().fft_size.slice_len;
    let (reference_left, reference_right) = render(&[slice_len]);

    let reference_peak = peak(&reference_left).max(peak(&reference_right));
    assert!(reference_peak > 0.01, "the reference rendering is silent");

    for block_sizes in BLOCK_SIZES {
        let (left, right) = render(block_sizes);

        let difference =
            max_difference(&left, &reference_left).max(max_difference(&right, &reference_right));
        assert!(
            difference <= reference_peak * 1e-5,
            "block sizes {block_sizes:?} differ from the reference by {difference} \
             (peak {reference_peak})"
        );
    }
}
