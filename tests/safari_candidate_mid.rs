//! A local ICE candidate names the bundled media line it belongs to, as Safari's does.

use rtc::peer_connection::RTCPeerConnection;
use rtc::peer_connection::RTCPeerConnectionBuilder;
use rtc::peer_connection::configuration::media_engine::MediaEngine;
use rtc::peer_connection::event::RTCPeerConnectionEvent;
use rtc::peer_connection::transport::RTCIceCandidateInit;
use rtc::rtp_transceiver::rtp_sender::RtpCodecKind;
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

fn negotiate(offerer: &mut RTCPeerConnection, answerer: &mut RTCPeerConnection) -> Result<()> {
    let offer = offerer.create_offer(None)?;
    offerer.set_local_description(Instant::now(), offer.clone())?;
    answerer.set_remote_description(Instant::now(), offer)?;
    let answer = answerer.create_answer(None)?;
    answerer.set_local_description(Instant::now(), answer.clone())?;
    offerer.set_remote_description(Instant::now(), answer)?;
    Ok(())
}

/// Adds a gathered host candidate and returns what its `icecandidate` event signals.
fn gathered(pc: &mut RTCPeerConnection, port: u16) -> Result<RTCIceCandidateInit> {
    while pc.poll_event().is_some() {}
    pc.add_local_candidate(RTCIceCandidateInit {
        candidate: format!("candidate:1 1 udp 2130706431 192.168.1.10 {port} typ host"),
        ..Default::default()
    })?;
    while let Some(event) = pc.poll_event() {
        if let RTCPeerConnectionEvent::OnIceCandidateEvent(event) = event {
            return Ok(event.candidate.to_json()?);
        }
    }
    Err("no icecandidate event".into())
}

#[test]
fn a_candidate_names_the_first_bundled_line() -> Result<()> {
    let mut pc = peer()?;
    pc.add_transceiver_from_kind(RtpCodecKind::Video, None)?;
    pc.create_data_channel("app", None)?;
    let offer = pc.create_offer(None)?;
    pc.set_local_description(Instant::now(), offer)?;

    let init = gathered(&mut pc, 50000)?;
    assert_eq!(init.sdp_mid.as_deref(), Some("0"));
    assert_eq!(init.sdp_mline_index, Some(0));
    Ok(())
}

#[test]
fn a_candidate_skips_a_stopped_first_line() -> Result<()> {
    let mut offerer = peer()?;
    let mut answerer = peer()?;
    let slot = offerer.add_transceiver_from_kind(RtpCodecKind::Video, None)?;
    offerer.create_data_channel("app", None)?;
    negotiate(&mut offerer, &mut answerer)?;

    offerer.rtp_transceiver(slot).unwrap().stop()?;
    negotiate(&mut offerer, &mut answerer)?;

    let init = gathered(&mut offerer, 50001)?;
    assert_eq!(init.sdp_mid.as_deref(), Some("1"));
    assert_eq!(init.sdp_mline_index, Some(1));
    Ok(())
}
