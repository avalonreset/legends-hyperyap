// Hermetic hardening tests for WAV decoding and resampling (BL-049).
// Synthetic WAV files are written to temp dirs with hound; the microphone is never opened.
use super::*;

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{}-{}", prefix, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp audio dir");
        Self(dir)
    }
    fn file(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_i16_wav(path: &Path, channels: u16, sample_rate: u32, samples: &[i16]) {
    let spec = WavSpec {
        channels,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for s in samples {
        w.write_sample(*s).unwrap();
    }
    w.finalize().unwrap();
}

#[test]
fn mono_16k_wav_is_normalized_without_resampling() {
    let tmp = TempDir::new("hyperyap-wav-mono");
    let path = tmp.file("mono.wav");
    write_i16_wav(&path, 1, 16000, &[0, i16::MAX, -i16::MAX, 16384]);
    let out = read_wav_samples(&path).unwrap();
    assert_eq!(out.len(), 4);
    assert_eq!(out[0], 0.0);
    assert!((out[1] - 1.0).abs() < 1e-6);
    assert!((out[2] + 1.0).abs() < 1e-6);
    assert!((out[3] - 0.5).abs() < 1e-3);
}

#[test]
fn stereo_wav_is_downmixed_by_averaging() {
    let tmp = TempDir::new("hyperyap-wav-stereo");
    let path = tmp.file("stereo.wav");
    // Frames: (1000, 3000) -> 2000, (-4000, 0) -> -2000, (i16::MAX, i16::MAX) -> MAX
    write_i16_wav(&path, 2, 16000, &[1000, 3000, -4000, 0, i16::MAX, i16::MAX]);
    let out = read_wav_samples(&path).unwrap();
    assert_eq!(out.len(), 3);
    assert!((out[0] - 2000.0 / i16::MAX as f32).abs() < 1e-6);
    assert!((out[1] + 2000.0 / i16::MAX as f32).abs() < 1e-6);
    assert!((out[2] - 1.0).abs() < 1e-6);
}

#[test]
fn non_16k_wav_is_resampled_to_16k() {
    let tmp = TempDir::new("hyperyap-wav-48k");
    let path = tmp.file("48k.wav");
    write_i16_wav(&path, 1, 48000, &vec![8192i16; 4800]); // 100 ms
    let out = read_wav_samples(&path).unwrap();
    // 100 ms at 16 kHz (allow the ceil() rounding of the resampler).
    assert!(out.len() == 1600 || out.len() == 1601, "len {}", out.len());
    assert!(out
        .iter()
        .all(|s| (s - 8192.0 / i16::MAX as f32).abs() < 1e-5));
}

#[test]
fn wrong_bit_depth_and_float_formats_are_rejected() {
    let tmp = TempDir::new("hyperyap-wav-formats");

    let p8 = tmp.file("8bit.wav");
    let spec8 = WavSpec {
        channels: 1,
        sample_rate: 16000,
        bits_per_sample: 8,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(&p8, spec8).unwrap();
    w.write_sample(10i8).unwrap();
    w.finalize().unwrap();
    let err = read_wav_samples(&p8).unwrap_err().to_string();
    assert!(
        err.contains("Expected 16 bits per sample, found 8"),
        "{err}"
    );

    let pf = tmp.file("float.wav");
    let specf = WavSpec {
        channels: 1,
        sample_rate: 16000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&pf, specf).unwrap();
    w.write_sample(0.25f32).unwrap();
    w.finalize().unwrap();
    let err = read_wav_samples(&pf).unwrap_err().to_string();
    assert!(
        err.contains("Expected 16 bits per sample, found 32"),
        "{err}"
    );
}

#[test]
fn missing_or_garbage_wav_is_an_error_not_a_panic() {
    let tmp = TempDir::new("hyperyap-wav-garbage");
    assert!(read_wav_samples(&tmp.file("does-not-exist.wav")).is_err());
    let junk = tmp.file("junk.wav");
    std::fs::write(&junk, b"<html>not audio</html>").unwrap();
    assert!(read_wav_samples(&junk).is_err());
    let empty = tmp.file("empty.wav");
    std::fs::write(&empty, b"").unwrap();
    assert!(read_wav_samples(&empty).is_err());
}

#[test]
fn empty_but_valid_wav_yields_no_samples() {
    let tmp = TempDir::new("hyperyap-wav-empty-valid");
    let path = tmp.file("silence.wav");
    write_i16_wav(&path, 1, 44100, &[]);
    assert!(read_wav_samples(&path).unwrap().is_empty());
}

#[test]
fn resample_linear_degenerate_inputs() {
    assert!(resample_linear(&[], 48000, 16000).is_empty());
    assert!(resample_linear(&[0.5], 0, 16000).is_empty());
    assert!(resample_linear(&[0.5], 48000, 0).is_empty());
    assert_eq!(resample_linear(&[0.1, 0.2], 16000, 16000), vec![0.1, 0.2]);
}

#[test]
fn resample_linear_upsamples_with_interpolation() {
    let out = resample_linear(&[0.0, 1.0], 8000, 16000);
    assert_eq!(out.len(), 4);
    assert!((out[0] - 0.0).abs() < 1e-6);
    assert!((out[1] - 0.5).abs() < 1e-6);
    assert!((out[2] - 1.0).abs() < 1e-6);
    // Past the last input sample the value is held, not extrapolated.
    assert!((out[3] - 1.0).abs() < 1e-6);
}

#[test]
fn resample_linear_never_indexes_out_of_bounds_for_common_rates() {
    for src in [
        8000usize, 11025, 22050, 24000, 32000, 44100, 48000, 88200, 96000,
    ] {
        for n in [1usize, 2, 3, 7, 160, 441, 1000, 4410, 44100, 48000] {
            let input = vec![0.25f32; n];
            let out = resample_linear(&input, src, 16000);
            let expected = ((n as f64) * (16000.0 / src as f64)).ceil() as usize;
            assert_eq!(out.len(), expected, "src {src} n {n}");
            assert!(out.iter().all(|s| (s - 0.25).abs() < 1e-6));
        }
    }
}
