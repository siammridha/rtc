//! Media slots (transceivers) added and stopped during a call behave as they do in Safari.
//!
//! Each test drives two sans-IO peer connections through offer/answer exchanges and checks the
//! SDP and transceiver state that WebKit produces for the same steps.

use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::RTCPeerConnection;
use rtc::peer_connection::RTCPeerConnectionBuilder;
use rtc::peer_connection::configuration::media_engine::{MIME_TYPE_VP8, MediaEngine};
use rtc::peer_connection::event::RTCPeerConnectionEvent;
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind,
};
use rtc::rtp_transceiver::{RTCRtpTransceiverDirection, RTCRtpTransceiverInit};
use rtc::sansio::Protocol;
use std::time::Instant;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn peer() -> Result<RTCPeerConnection> {
    let mut me = MediaEngine::default();
    me.register_default_codecs()?;
    Ok(RTCPeerConnectionBuilder::new()
        .with_media_engine(me)
        .build(Instant::now())?)
}

/// A peer with a data channel, as the app always has one.
fn peer_with_channel() -> Result<RTCPeerConnection> {
    let mut pc = peer()?;
    pc.create_data_channel("app", None)?;
    Ok(pc)
}

fn video_track(track_id: &str) -> MediaStreamTrack {
    MediaStreamTrack::new(
        "stream".to_owned(),
        track_id.to_owned(),
        track_id.to_owned(),
        RtpCodecKind::Video,
        vec![RTCRtpEncodingParameters {
            rtp_coding_parameters: RTCRtpCodingParameters {
                ssrc: Some(rand::random::<u32>()),
                ..Default::default()
            },
            codec: RTCRtpCodec {
                mime_type: MIME_TYPE_VP8.to_owned(),
                clock_rate: 90000,
                ..Default::default()
            },
            ..Default::default()
        }],
    )
}

/// One offer/answer exchange; returns the offer and answer SDP text.
fn negotiate(
    offerer: &mut RTCPeerConnection,
    answerer: &mut RTCPeerConnection,
) -> Result<(String, String)> {
    let offer = offerer.create_offer(None)?;
    offerer.set_local_description(Instant::now(), offer.clone())?;
    answerer.set_remote_description(Instant::now(), offer.clone())?;
    let answer = answerer.create_answer(None)?;
    answerer.set_local_description(Instant::now(), answer.clone())?;
    offerer.set_remote_description(Instant::now(), answer.clone())?;
    Ok((offer.sdp, answer.sdp))
}

/// The audio and video sections, skipping the data channel's.
fn media_sections(sdp: &str) -> impl Iterator<Item = &str> {
    sdp.split("\r\nm=")
        .skip(1)
        .filter(|section| !section.starts_with("application"))
}

/// The direction attribute of each media section, in order.
fn directions(sdp: &str) -> Vec<String> {
    media_sections(sdp)
        .map(|section| {
            ["sendrecv", "sendonly", "recvonly", "inactive"]
                .into_iter()
                .find(|d| section.contains(&format!("\r\na={d}")))
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

/// The port and kind of each media section, in order.
fn sections(sdp: &str) -> Vec<String> {
    media_sections(sdp)
        .map(|section| {
            let mut words = section.split_whitespace();
            let kind = words.next().unwrap_or_default();
            let port = words.next().unwrap_or_default();
            format!("{kind} {port}")
        })
        .collect()
}

fn negotiation_needed(pc: &mut RTCPeerConnection) -> usize {
    let mut count = 0;
    while let Some(event) = pc.poll_event() {
        if matches!(event, RTCPeerConnectionEvent::OnNegotiationNeededEvent) {
            count += 1;
        }
    }
    count
}

#[test]
fn inactive_offer_is_answered_inactive_every_time() -> Result<()> {
    let mut offerer = peer()?;
    let mut answerer = peer()?;
    let slot = offerer.add_transceiver_from_kind(RtpCodecKind::Video, None)?;
    answerer.add_track(video_track("camera"))?;
    let (_, answer) = negotiate(&mut offerer, &mut answerer)?;
    assert_eq!(directions(&answer), ["sendonly"]);

    for round in 1..=3 {
        offerer
            .rtp_transceiver(slot)
            .unwrap()
            .set_direction(RTCRtpTransceiverDirection::Inactive);
        let (offer, answer) = negotiate(&mut offerer, &mut answerer)?;
        assert_eq!(directions(&offer), ["inactive"], "offer in round {round}");
        assert_eq!(directions(&answer), ["inactive"], "answer in round {round}");

        offerer
            .rtp_transceiver(slot)
            .unwrap()
            .set_direction(RTCRtpTransceiverDirection::Recvonly);
        let (_, answer) = negotiate(&mut offerer, &mut answerer)?;
        assert_eq!(
            directions(&answer),
            ["sendonly"],
            "the slot comes back in round {round}"
        );
    }

    let answerer_slot = answerer.get_transceivers().next().unwrap();
    let answerer_slot = answerer.rtp_transceiver(answerer_slot).unwrap();
    assert_eq!(
        answerer_slot.direction(),
        RTCRtpTransceiverDirection::Sendrecv,
        "an offer never changes the answerer's own direction",
    );
    assert_eq!(
        answerer_slot.current_direction(),
        RTCRtpTransceiverDirection::Sendonly
    );
    Ok(())
}

#[test]
fn add_transceiver_can_make_an_inactive_slot() -> Result<()> {
    let mut offerer = peer()?;
    let mut answerer = peer()?;
    let slot = offerer.add_transceiver_from_kind(
        RtpCodecKind::Video,
        Some(RTCRtpTransceiverInit {
            direction: RTCRtpTransceiverDirection::Inactive,
            streams: vec![],
            send_encodings: vec![],
        }),
    )?;
    let (offer, answer) = negotiate(&mut offerer, &mut answerer)?;
    assert_eq!(directions(&offer), ["inactive"]);
    assert_eq!(directions(&answer), ["inactive"]);

    let mut slot = offerer.rtp_transceiver(slot).unwrap();
    assert!(
        slot.receiver().is_some(),
        "every slot has a receiver, as in Safari"
    );
    slot.set_direction(RTCRtpTransceiverDirection::Recvonly);
    let (offer, _) = negotiate(&mut offerer, &mut answerer)?;
    assert_eq!(directions(&offer), ["recvonly"]);
    Ok(())
}

#[test]
fn stopping_a_slot_rejects_its_line_on_both_sides() -> Result<()> {
    let mut offerer = peer_with_channel()?;
    let mut answerer = peer()?;
    let slot = offerer.add_transceiver_from_kind(RtpCodecKind::Video, None)?;
    answerer.add_track(video_track("camera"))?;
    negotiate(&mut offerer, &mut answerer)?;
    negotiation_needed(&mut offerer);
    negotiation_needed(&mut answerer);

    offerer.rtp_transceiver(slot).unwrap().stop()?;
    assert_eq!(
        negotiation_needed(&mut offerer),
        1,
        "stop() asks to renegotiate"
    );

    let (offer, answer) = negotiate(&mut offerer, &mut answerer)?;
    assert_eq!(sections(&offer), ["video 0"]);
    assert_eq!(sections(&answer), ["video 0"]);
    assert_eq!(
        offerer.get_transceivers().count(),
        0,
        "the stopped slot is removed"
    );
    assert_eq!(
        answerer.get_transceivers().count(),
        0,
        "the remote stop removes it too"
    );
    assert_eq!(negotiation_needed(&mut offerer), 0);
    assert_eq!(negotiation_needed(&mut answerer), 0);
    Ok(())
}

#[test]
fn a_stopped_line_keeps_the_ice_details() -> Result<()> {
    let mut offerer = peer()?;
    let mut answerer = peer()?;
    let slot = offerer.add_transceiver_from_kind(RtpCodecKind::Video, None)?;
    answerer.add_track(video_track("camera"))?;
    negotiate(&mut offerer, &mut answerer)?;

    offerer.rtp_transceiver(slot).unwrap().stop()?;
    let (offer, answer) = negotiate(&mut offerer, &mut answerer)?;
    for sdp in [&offer, &answer] {
        assert_eq!(sections(sdp), ["video 0"]);
        assert!(sdp.contains("a=fingerprint:"), "{sdp}");
        for section in media_sections(sdp) {
            for attribute in ["a=ice-ufrag:", "a=ice-pwd:", "a=setup:"] {
                assert!(
                    section.contains(attribute),
                    "{attribute} missing in {section}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_new_slot_reuses_a_dead_line() -> Result<()> {
    let mut offerer = peer_with_channel()?;
    let mut answerer = peer()?;
    let first = offerer.add_transceiver_from_kind(RtpCodecKind::Video, None)?;
    negotiate(&mut offerer, &mut answerer)?;
    offerer.rtp_transceiver(first).unwrap().stop()?;
    negotiate(&mut offerer, &mut answerer)?;

    for round in 1..=3 {
        let slot = offerer.add_transceiver_from_kind(RtpCodecKind::Video, None)?;
        let (offer, answer) = negotiate(&mut offerer, &mut answerer)?;
        assert_eq!(sections(&offer), ["video 9"], "offer in round {round}");
        assert_eq!(directions(&answer), ["inactive"], "answer in round {round}");
        assert_eq!(answerer.get_transceivers().count(), 1, "round {round}");

        offerer.rtp_transceiver(slot).unwrap().stop()?;
        let (offer, _) = negotiate(&mut offerer, &mut answerer)?;
        assert_eq!(sections(&offer), ["video 0"], "stop in round {round}");
    }
    Ok(())
}

#[test]
fn the_answerer_can_reuse_a_line_the_offerer_rejected() -> Result<()> {
    let mut a = peer_with_channel()?;
    let mut b = peer()?;
    let slot = a.add_transceiver_from_kind(RtpCodecKind::Video, None)?;
    negotiate(&mut a, &mut b)?;
    a.rtp_transceiver(slot).unwrap().stop()?;
    negotiate(&mut a, &mut b)?;

    b.add_track(video_track("camera"))?;
    let (offer, answer) = negotiate(&mut b, &mut a)?;
    assert_eq!(sections(&offer), ["video 9"]);
    assert_eq!(directions(&offer), ["sendrecv"]);
    assert_eq!(directions(&answer), ["recvonly"]);
    Ok(())
}

#[test]
fn a_change_during_an_offer_asks_again_once_stable() -> Result<()> {
    let mut a = peer()?;
    let mut b = peer()?;
    a.add_transceiver_from_kind(RtpCodecKind::Video, None)?;
    negotiate(&mut a, &mut b)?;
    negotiation_needed(&mut b);

    let offer = a.create_offer(None)?;
    a.set_local_description(Instant::now(), offer.clone())?;
    b.set_remote_description(Instant::now(), offer)?;
    b.add_transceiver_from_kind(RtpCodecKind::Audio, None)?;
    assert_eq!(
        negotiation_needed(&mut b),
        0,
        "not while an offer is pending"
    );

    let answer = b.create_answer(None)?;
    b.set_local_description(Instant::now(), answer.clone())?;
    a.set_remote_description(Instant::now(), answer)?;
    assert_eq!(negotiation_needed(&mut b), 1, "asks once stable again");
    Ok(())
}

#[test]
fn a_rolled_back_offer_asks_again() -> Result<()> {
    let mut a = peer()?;
    let mut b = peer()?;
    a.add_transceiver_from_kind(RtpCodecKind::Video, None)?;
    negotiate(&mut a, &mut b)?;

    b.add_transceiver_from_kind(RtpCodecKind::Audio, None)?;
    assert_eq!(negotiation_needed(&mut b), 1);
    let offer = b.create_offer(None)?;
    b.set_local_description(Instant::now(), offer)?;
    b.set_local_description(Instant::now(), RTCSessionDescription::rollback(None)?)?;
    assert_eq!(
        negotiation_needed(&mut b),
        1,
        "the change is still not negotiated"
    );
    Ok(())
}

#[test]
fn an_ice_restart_asks_to_renegotiate() -> Result<()> {
    let mut a = peer_with_channel()?;
    let mut b = peer()?;
    let (before, _) = negotiate(&mut a, &mut b)?;
    negotiation_needed(&mut a);

    a.restart_ice();
    assert_eq!(
        negotiation_needed(&mut a),
        1,
        "restart_ice() asks to renegotiate"
    );

    let (after, _) = negotiate(&mut a, &mut b)?;
    let ufrag = |sdp: &str| {
        sdp.lines()
            .find(|l| l.starts_with("a=ice-ufrag"))
            .map(str::to_owned)
    };
    assert_ne!(ufrag(&after), ufrag(&before), "the offer restarts ICE");
    assert_eq!(
        negotiation_needed(&mut a),
        0,
        "done once the restart is negotiated"
    );
    Ok(())
}

#[test]
fn a_rolled_back_ice_restart_stays_pending() -> Result<()> {
    let mut a = peer_with_channel()?;
    let mut b = peer()?;
    let (before, _) = negotiate(&mut a, &mut b)?;
    negotiation_needed(&mut a);

    a.restart_ice();
    assert_eq!(negotiation_needed(&mut a), 1);
    let offer = a.create_offer(None)?;
    a.set_local_description(Instant::now(), offer)?;
    a.set_local_description(Instant::now(), RTCSessionDescription::rollback(None)?)?;
    assert_eq!(
        negotiation_needed(&mut a),
        1,
        "the rolled-back restart asks to renegotiate"
    );
    let ufrag = |sdp: &str| {
        sdp.lines()
            .find(|l| l.starts_with("a=ice-ufrag"))
            .map(str::to_owned)
    };

    let (_, answer) = negotiate(&mut b, &mut a)?;
    assert_eq!(
        ufrag(&answer),
        ufrag(&before),
        "the rollback goes back to the old ICE details"
    );
    assert_eq!(
        negotiation_needed(&mut a),
        1,
        "the restart still waits once stable"
    );

    let (after, _) = negotiate(&mut a, &mut b)?;
    assert_ne!(ufrag(&after), ufrag(&before), "the next offer restarts ICE");
    assert_eq!(
        negotiation_needed(&mut a),
        0,
        "done once the restart is negotiated"
    );
    Ok(())
}

#[test]
fn the_data_section_keeps_its_creation_order() -> Result<()> {
    let mut a = peer_with_channel()?;
    let mut b = peer()?;
    a.add_transceiver_from_kind(RtpCodecKind::Audio, None)?;
    let (offer, _) = negotiate(&mut a, &mut b)?;
    let kinds = |sdp: &str| -> Vec<String> {
        sdp.split("\r\nm=")
            .skip(1)
            .map(|s| s.split(' ').next().unwrap_or_default().to_owned())
            .collect()
    };
    let mids = |sdp: &str| -> Vec<String> {
        sdp.lines()
            .filter_map(|l| l.strip_prefix("a=mid:"))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        kinds(&offer),
        ["application", "audio"],
        "made first, offered first"
    );
    assert_eq!(mids(&offer), ["0", "1"]);

    a.add_transceiver_from_kind(RtpCodecKind::Video, None)?;
    let (offer, _) = negotiate(&mut a, &mut b)?;
    assert_eq!(kinds(&offer), ["application", "audio", "video"]);
    assert_eq!(mids(&offer), ["0", "1", "2"], "no mid is used twice");

    b.add_transceiver_from_kind(RtpCodecKind::Audio, None)?;
    let (offer, _) = negotiate(&mut b, &mut a)?;
    assert_eq!(
        mids(&offer),
        ["0", "1", "2", "3"],
        "the answerer's new slot gets a fresh mid"
    );
    Ok(())
}
