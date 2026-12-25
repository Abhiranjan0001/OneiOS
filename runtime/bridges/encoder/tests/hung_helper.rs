// SPDX-License-Identifier: MIT
//! A helper that hangs in its open (test_encoder.c's test_hung_helper; the phone, 2026-11-23: MediaCodec's open never
//! came back, the vCPU that asked waited for ever with the device held, and a stackshot panicked the guest): the open
//! comes back within its limit with no session, the helper is killed, the next open starts a new one that works, and
//! after two hangs no helper is started and every open fails at once. A stop is not a hang. The stand-in's open hangs
//! with ONEIOS_ENCODER_STUB_HANG_OPEN=1 in the helper's environment, which the helper inherits from this process: a
//! test binary of its own, so no other test's stand-in or helper sees it.
//!
//! Issue #551: the open that hangs says [`Refusal::Hung`], a killed helper not gone yet [`Refusal::Busy`], each open
//! after the give-up [`Refusal::Off`] at once; the helper's HELLO carries the media services it found
//! (ONEIOS_ENCODER_STUB_SERVICES=`present/checked` for the stand-in), which the backend's refusal note names.
use oneencoder::backend::{Backend, EncoderConfig, Refusal, Session};
use oneencoder::backend_helper::{self, HelperBackend};
use oneencoder::proto::{MEDIA_PIXFMT_HEVC, MEDIA_PIXFMT_NV12};
use std::time::{Duration, Instant};

const HANG: &str = "ONEIOS_ENCODER_STUB_HANG_OPEN";
const SERVICES: &str = "ONEIOS_ENCODER_STUB_SERVICES";

fn ms_since(t: Instant) -> u64 {
    t.elapsed().as_millis() as u64
}

/// Opens until one call takes 250 ms or more (the hang) or one succeeds, for 5 s at most; that call's time (ms), or
/// None (a session when a hang was wanted, or neither came), and the session. A refusal is Hung for the hang and Busy
/// (a killed helper not gone yet) otherwise.
fn open_until(b: &HelperBackend, want_hang: bool) -> (Option<u64>, Option<Box<dyn Session>>) {
    let began = Instant::now();
    while ms_since(began) < 5000 {
        let t = Instant::now();
        let s = b.open_checked(MEDIA_PIXFMT_HEVC, MEDIA_PIXFMT_NV12, 64, 64, &EncoderConfig::default());
        let took = ms_since(t);
        match s {
            Ok(s) => return (if want_hang { None } else { Some(took) }, Some(s)),
            Err(why) if want_hang && took >= 250 => {
                assert_eq!(why, Refusal::Hung, "an open that hung says so");
                return (Some(took), None);
            }
            Err(why) => assert_eq!(why, Refusal::Busy, "only a killed helper not gone yet refuses here"),
        }
        // A killed helper is not gone yet: the next try, a moment later.
        std::thread::sleep(Duration::from_millis(2));
    }
    (None, None)
}

#[test]
fn hung_helper() {
    let log = xh_core::log::Capture::start();
    let b = HelperBackend::with_open_ms(env!("CARGO_BIN_EXE_oneios-encoder"), 300);
    // The helper's media services: all asked about, all there but media.resource_manager (bit 0).
    std::env::set_var(SERVICES, "14/15");
    // A helper that works (run()'s, in the C), then the stop: it goes, and a stop is not a hang.
    std::env::remove_var(HANG);
    let (took, s) = open_until(&b, false);
    assert!(took.is_some() && s.is_some(), "the first helper");
    let note = b.refusal_note().expect("a service missing: a note");
    assert!(note.contains("not registered when the helper started: media.resource_manager (no media.resource_manager"));
    assert!(!note.contains("media.player"), "only the missing ones: {note}");
    drop(s);
    backend_helper::stop();

    std::env::set_var(HANG, "1");
    let (took, s) = open_until(&b, true);
    assert!(took.is_some_and(|t| (250..1500).contains(&t)) && s.is_none(), "bounded: the vCPU is back ({took:?})");
    assert!(
        log.has("did not answer an open in 300 ms (state ")
            && log.has("): killed (1 of 2); the next open starts a new one")
    );
    std::env::remove_var(HANG);
    std::env::set_var(SERVICES, "15/15");
    let (took, s) = open_until(&b, false); // a new helper, after the killed one ended
    assert!(took.is_some_and(|t| t < 1000) && s.is_some(), "a new helper ({took:?})");
    assert_eq!(b.refusal_note(), None, "the new helper found every service");
    drop(s);

    std::env::set_var(HANG, "1");
    b.stop(); // this backend's own stop, the same
    let (took, s) = open_until(&b, true); // the second hang
    assert!(took.is_some_and(|t| (250..1500).contains(&t)) && s.is_none(), "the second hang ({took:?})");
    assert!(log.has("): killed (2 of 2); the next open starts a new one"));
    std::env::remove_var(HANG);
    std::env::remove_var(SERVICES);

    // Two hangs: no more helpers, every open fails at once, and says the encoder is off.
    let began = Instant::now();
    let (mut any, mut slow, mut off) = (false, false, 0);
    while ms_since(began) < 500 {
        let t = Instant::now();
        any |= b.open(MEDIA_PIXFMT_HEVC, MEDIA_PIXFMT_NV12, 64, 64).is_some();
        slow |= ms_since(t) > 100;
        let checked = b.open_checked(MEDIA_PIXFMT_HEVC, MEDIA_PIXFMT_NV12, 64, 64, &EncoderConfig::default());
        off += usize::from(checked.err() == Some(Refusal::Off));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!any && !slow && off > 0, "no more helpers (any {any}, slow {slow}, off {off})");
    let off_line =
        "encoder: the helper hung 2 times: no more helpers this session (VideoToolbox keeps its software encoder)";
    assert_eq!(log.texts().iter().filter(|l| l.contains(off_line)).count(), 1, "said once: {:?}", log.texts());
    assert_eq!(
        log.texts().iter().filter(|l| l.contains("killed (")).count(),
        2,
        "a stop is not a hang: {:?}",
        log.texts()
    );
    assert!(
        log.has("encoder: helper: media services: media.resource_manager=MISSING, media.player=up"),
        "the helper's own line: {:?}",
        log.texts()
    );
    b.stop();
}
