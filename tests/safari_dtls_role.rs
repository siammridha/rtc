//! A later answer keeps the DTLS role that the first offer and answer agreed, as Safari does.

use rtc::peer_connection::RTCPeerConnection;
use rtc::peer_connection::RTCPeerConnectionBuilder;
use rtc::peer_connection::configuration::media_engine::MediaEngine;
use std::time::Instant;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn peer() -> Result<RTCPeerConnection> {
    let mut me = MediaEngine::default();
    me.register_default_codecs()?;
    let mut pc = RTCPeerConnectionBuilder::new()
        .with_media_engine(me)
        .build(Instant::now())?;
    pc.create_data_channel("app", None)?;
    Ok(pc)
}

/// One offer/answer exchange; returns the answer SDP text.
fn negotiate(offerer: &mut RTCPeerConnection, answerer: &mut RTCPeerConnection) -> Result<String> {
    let offer = offerer.create_offer(None)?;
    offerer.set_local_description(Instant::now(), offer.clone())?;
    answerer.set_remote_description(Instant::now(), offer)?;
    let answer = answerer.create_answer(None)?;
    answerer.set_local_description(Instant::now(), answer.clone())?;
    offerer.set_remote_description(Instant::now(), answer.clone())?;
    Ok(answer.sdp)
}

fn setup_roles(sdp: &str) -> Vec<&str> {
    sdp.lines()
        .filter_map(|line| line.strip_prefix("a=setup:"))
        .collect()
}

#[test]
fn the_first_offerer_answers_a_later_offer_as_the_dtls_server() -> Result<()> {
    let mut first = peer()?;
    let mut second = peer()?;
    let answer = negotiate(&mut first, &mut second)?;
    assert_eq!(setup_roles(&answer), ["active"]);

    let answer = negotiate(&mut second, &mut first)?;
    assert_eq!(setup_roles(&answer), ["passive"]);
    Ok(())
}

#[test]
fn the_first_answerer_keeps_the_dtls_client_role_in_later_answers() -> Result<()> {
    let mut first = peer()?;
    let mut second = peer()?;
    negotiate(&mut first, &mut second)?;
    negotiate(&mut second, &mut first)?;

    let answer = negotiate(&mut first, &mut second)?;
    assert_eq!(setup_roles(&answer), ["active"]);
    Ok(())
}
