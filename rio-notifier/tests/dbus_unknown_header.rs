//! A D-Bus connection stays usable when a message has a header field code or a header flag
//! that zbus does not know, as the D-Bus specification requires (RUSTSEC-2026-0724).
//! `third-party/zbus/UPSTREAM.md` describes the local fix that these tests guard.
#![cfg(all(unix, not(target_os = "macos")))]

use std::{
    collections::HashMap, io::Write, os::unix::net::UnixStream, sync::mpsc,
    time::Duration,
};

use async_io::Async;
use zbus::{
    blocking::{connection, MessageIterator},
    message::Flags,
    zvariant::{serialized::Context, to_bytes, Value, NATIVE_ENDIAN},
    Guid, Message,
};

/// Appends one header field to an encoded message, as a bus that passes such fields on would.
fn with_field(message: &[u8], code: u8, value: Value<'_>) -> Vec<u8> {
    // The header's field array starts at byte 16; its length is the u32 before it.
    let length = u32::from_ne_bytes(message[12..16].try_into().unwrap()) as usize;
    let end = 16 + length;
    let start = end.next_multiple_of(8);
    let field =
        to_bytes(Context::new_dbus(NATIVE_ENDIAN, start), &(code, value)).unwrap();

    let mut changed = message[..end].to_vec();
    changed.resize(start, 0);
    changed.extend_from_slice(&field);
    let length = u32::try_from(changed.len() - 16).unwrap();
    changed[12..16].copy_from_slice(&length.to_ne_bytes());
    changed.resize(changed.len().next_multiple_of(8), 0);
    changed.extend_from_slice(&message[start..]);
    changed
}

/// Writes `frames` to a peer-to-peer connection and returns what it reads from them.
fn receive(frames: &[Vec<u8>]) -> Vec<zbus::Result<Message>> {
    let (ours, mut peer) = UnixStream::pair().unwrap();
    let connection = connection::Builder::authenticated_socket(
        Async::new(ours).unwrap(),
        Guid::generate(),
    )
    .unwrap()
    .p2p()
    .build()
    .unwrap();
    let messages = MessageIterator::from(&connection);
    for frame in frames {
        peer.write_all(frame).unwrap();
    }

    let expected = frames.len();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || sender.send(messages.take(expected).collect()));
    receiver
        .recv_timeout(Duration::from_secs(30))
        .expect("the connection stopped delivering messages")
}

fn signal() -> Vec<u8> {
    let message =
        Message::signal("/org/example/Object", "org.example.Interface", "Changed")
            .unwrap()
            .build(&7_u32)
            .unwrap();
    message.data().bytes().to_vec()
}

#[test]
fn unknown_header_fields_are_skipped_and_the_connection_stays_usable() {
    let dictionary = HashMap::from([("key", Value::from(1_u32))]);
    let values = [
        Value::from(7_u32),
        Value::from("text"),
        Value::from(vec![1_u8, 2, 3]),
        Value::from((1_u32, "nested")),
        Value::from(dictionary),
    ];
    let mut frames: Vec<_> = values
        .into_iter()
        .map(|value| with_field(&signal(), 200, value))
        .collect();
    // The first code after the known ones, then an ordinary message.
    frames.push(with_field(&signal(), 10, Value::from(0_u32)));
    frames.push(signal());

    let received = receive(&frames);
    assert_eq!(received.len(), frames.len());
    for message in received {
        let message = message.expect("an unknown header field was rejected");
        let header = message.header();
        assert_eq!(header.member().unwrap().as_str(), "Changed");
        assert_eq!(
            header.interface().unwrap().as_str(),
            "org.example.Interface"
        );
        assert_eq!(header.path().unwrap().as_str(), "/org/example/Object");
        assert_eq!(message.body().deserialize::<u32>().unwrap(), 7);
    }
}

#[test]
fn unknown_header_flags_are_ignored() {
    let call = Message::method_call("/org/example/Object", "Ping")
        .unwrap()
        .with_flags(Flags::NoReplyExpected)
        .unwrap()
        .build(&())
        .unwrap();
    let mut frame = call.data().bytes().to_vec();
    // The third byte of a message holds its flags; 0x80 is not one the specification defines.
    frame[2] |= 0x80;

    let received = receive(&[frame, signal()]);
    let first = received[0].as_ref().expect("an unknown flag was rejected");
    assert_eq!(first.primary_header().flags(), Flags::NoReplyExpected);
    assert!(received[1].is_ok());
}

#[test]
fn header_field_code_zero_is_still_rejected() {
    let received = receive(&[with_field(&signal(), 0, Value::from(0_u32))]);
    assert!(received[0].is_err());
}
