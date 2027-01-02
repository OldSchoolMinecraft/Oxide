use super::*;
use crate::hydra::voice::Heard;

#[test]
fn voices_fade_with_distance_to_nothing_at_the_range() {
    assert_eq!(distance_gain(0., 48), 1.);
    assert_eq!(distance_gain(48. * NEAR, 48), 1., "full volume nearby");
    let mut before = 1.;
    for distance in [10., 20., 30., 40., 47.] {
        let gain = distance_gain(distance, 48);
        assert!(gain < before, "{distance} blocks: {gain}");
        before = gain;
    }
    assert_eq!(distance_gain(48., 48), 0.);
    assert_eq!(distance_gain(500., 48), 0.);
    assert_eq!(
        distance_gain(500., 0),
        1.,
        "a range of 0 is the whole world"
    );
}

fn packet() -> Vec<u8> {
    let mut encoder = codec::Encoder::new(24_000).unwrap();
    encoder.encode(&[0.1; codec::FRAME]).unwrap().to_vec()
}

#[test]
fn heard_voices_are_kept_by_speaker_and_muted_ones_are_not() {
    let speakers = Speakers::default();
    let opus = packet();
    let heard = |entity, seq| Heard {
        entity,
        seq,
        flags: 0,
        opus: opus.clone(),
    };
    speakers.heard(heard(4, 0));
    speakers.heard(heard(4, 1));
    speakers.heard(heard(9, 0));
    speakers.muted.lock().unwrap().insert(7);
    speakers.heard(heard(7, 0));
    let voices = speakers.voices.lock().unwrap();
    assert_eq!(voices.len(), 2, "the muted speaker is not decoded");
    assert_eq!(voices[&4].lock().unwrap().stats.received, 2);
    assert_eq!(voices[&9].lock().unwrap().stats.received, 1);
    drop(voices);
    speakers.clear();
    assert!(speakers.voices.lock().unwrap().is_empty());
}

/// Without a server nothing is opened: no microphone, no stream, nothing told.
#[test]
fn nothing_opens_without_a_server_with_voice_chat() {
    let mut voice = VoiceChat::default();
    let mut effects = Effects::new(None, None, false);
    let settings = Settings::default();
    voice.update(
        World {
            hydra: None,
            relay: None,
            speaker: &|_| (None, false),
            config: Some(VoiceConfig {
                available: true,
                may_speak: true,
                range: 48,
                max_bitrate: 24_000,
            }),
            players: Vec::new(),
            listener: DVec3::ZERO,
            push_to_talk: true,
        },
        &settings,
        &mut effects,
    );
    assert!(voice.capture.is_none());
    assert!(voice.link.is_none());
    assert!(
        voice.config().is_none(),
        "a config without its channel counts for nothing"
    );
    assert!(!voice.transmitting());
    assert_eq!(
        voice.status(&settings).line,
        "Not on a server with voice chat."
    );
    let off = Settings {
        voice_chat: false,
        ..Settings::default()
    };
    assert_eq!(voice.status(&off).line, "Voice chat is off.");
}

#[test]
fn a_missing_microphone_keeps_the_fallback_across_updates() {
    let now = Instant::now();
    let wanted = "Unplugged headset";
    let (capture, worker) = capture::Capture::pending(wanted, now);
    let mut voice = VoiceChat {
        capture: Some(capture),
        ..VoiceChat::default()
    };
    // Simulate a slow driver, then a successful open of the laptop's default device.
    for frame in 1..=600 {
        if frame == 20 {
            worker.send(Ok("Built-in microphone".into())).unwrap();
        }
        voice.update_capture(true, wanted, now + Duration::from_millis(frame * 10));
    }
    // The original worker must still own this capture, even past the opening deadline.
    worker.send(Err(anyhow::anyhow!("disconnected"))).unwrap();
    let failed = now + Duration::from_secs(7);
    voice.update_capture(true, wanted, failed);
    assert!(voice.capture.is_none());
    assert_eq!(voice.capture_failed, Some((failed, "disconnected".into())));
    voice.update_capture(true, wanted, failed + Duration::from_secs(1));
    assert!(
        voice.capture.is_none(),
        "retry delay applies to real failures"
    );
}

#[test]
fn pending_microphone_times_out_or_can_be_cancelled() {
    let now = Instant::now();
    let mut voice = VoiceChat::default();
    let (capture, worker) = capture::Capture::pending("", now);
    voice.capture = Some(capture);
    voice.update_capture(true, "", now + Duration::from_secs(4));
    assert!(voice.capture.is_some());
    voice.update_capture(true, "", now + Duration::from_secs(5));
    assert!(voice.capture.is_none());
    assert!(voice.capture_failed.is_some());
    assert!(worker.send(Ok("Late device".into())).is_err());

    voice.update_capture(false, "", now + Duration::from_secs(6));
    assert!(voice.capture_failed.is_none());
    let (capture, worker) = capture::Capture::pending("", now);
    voice.capture = Some(capture);
    voice.update_capture(false, "", now);
    assert!(voice.capture.is_none());
    assert!(worker.send(Ok("Cancelled device".into())).is_err());
}

/// The bitrate is the Quality setting's, no more than the server allows.
#[test]
fn the_bitrate_follows_quality_and_the_server() {
    use std::sync::atomic::Ordering::Relaxed;
    let mut voice = VoiceChat::default();
    let now = Instant::now();
    let mut settings = Settings::default();
    voice.update_controls(&settings, false, false, now);
    assert_eq!(voice.controls.bitrate.load(Relaxed), codec::BITRATES[1]);
    settings.voice_quality = 2;
    voice.config = Some(VoiceConfig {
        available: true,
        may_speak: true,
        range: 48,
        max_bitrate: 20_000,
    });
    voice.update_controls(&settings, true, false, now);
    assert_eq!(voice.controls.bitrate.load(Relaxed), 20_000);
    assert!(
        !voice.controls.held.load(Relaxed),
        "the key does nothing while nothing may be sent"
    );
    voice.update_controls(&settings, true, true, now);
    assert!(voice.controls.held.load(Relaxed));
    assert_eq!(voice.controls.level_db(), dsp::FLOOR_DB);
}

/// The players on a voice relay are matched to their entities by name, heard from where they
/// are, and as loud as the place they sent makes them.
#[test]
fn a_relays_speakers_are_placed_and_named() {
    let voice = |at: DVec3, speaker: u8| voip::Heard {
        speaker: [speaker; 16],
        at,
        opus: packet(),
    };
    let relay = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let offer = voip::Offer::read(&serde_json::json!({
        "sender": "11111111-2222-3333-4444-555555555555",
        "code": "code",
        "voipIP": "127.0.0.1",
        "voipPort": relay.local_addr().unwrap().port(),
        "compatabilityVersion": 1,
    }))
    .unwrap();
    let mut chat = VoiceChat::default();
    let mut effects = Effects::new(None, None, false);
    let settings = Settings {
        voice_chat: true,
        voice_mic_muted: true,
        ..Settings::default()
    };
    let head = DVec3::new(30., 0., 0.);
    let speaker = |uuid: &Uuid| match uuid[0] {
        1 => (Some("Seen".to_owned()), false),
        2 => (Some("Party".to_owned()), true),
        _ => (None, false),
    };
    let world = || World {
        hydra: None,
        config: None,
        relay: Some((&offer, true)),
        speaker: &speaker,
        players: vec![(7, "Seen".into(), head)],
        listener: DVec3::ZERO,
        push_to_talk: false,
    };
    chat.update(world(), &settings, &mut effects);
    assert!(matches!(&chat.link, Some((Route::Relay(_), _))));
    assert_eq!(chat.config().map(|config| config.range), Some(128));

    chat.speakers.relayed(voice(DVec3::X * 64., 1));
    chat.speakers.relayed(voice(DVec3::X * 900., 2));
    chat.speakers.relayed(voice(DVec3::X * 32., 3));
    let speakers = chat.whereabouts(&world());
    let find = |name: &str| {
        let (id, speaker) = speakers.iter().find(|(_, s)| s.name == name).unwrap();
        assert!(*id < 0 && *id != LOOPBACK);
        (speaker.entity, speaker.position, speaker.distance)
    };
    assert_eq!(find("Seen"), (Some(7), Some(head), 0.5));
    assert_eq!(find("Party"), (None, None, 1.));
    assert_eq!(find(""), (None, Some(DVec3::X * 32.), 0.75));

    // The offer is gone, as when the server took the privilege back.
    chat.update(
        World {
            relay: None,
            ..world()
        },
        &settings,
        &mut effects,
    );
    assert!(chat.link.is_none() && chat.config().is_none());
}
