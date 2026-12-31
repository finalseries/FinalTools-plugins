//! The frame a message crosses between the host and a plug-in in, both ways: a 4-byte little-endian length, the message as
//! UTF-8 JSON of that length, then the payload (the rest of the frame), which is empty for most messages and holds
//! the bytes of a file, an HTTP body or a picture for the few that carry one ([`crate::protocol`]). One frame, one
//! message. How frames follow each other on a pipe is [`crate::process`]'s.

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::protocol::{FromPlugin, ToPlugin};

/// The length prefix.
pub const HEADER: usize = 4;
/// Longest JSON part of a frame. A panel's tree with a thousand rows fits several times over.
pub const MAX_JSON: usize = 1 << 20;
/// Longest payload either side takes. The host may tighten it; it does not loosen it.
pub const MAX_PAYLOAD: usize = 256 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Fewer bytes than the header, or than the header says.
    Short,
    /// The JSON part is over [`MAX_JSON`] or the payload over [`MAX_PAYLOAD`].
    Oversize,
    /// The JSON part is not UTF-8.
    Utf8,
    /// The JSON part is not a message of the expected kind.
    Json,
}

/// A frame around any serialisable message and a payload.
pub fn encode<T: Serialize>(message: &T, payload: &[u8]) -> Vec<u8> {
    let json = serde_json::to_vec(message).unwrap_or_default();
    let mut out = Vec::with_capacity(HEADER + json.len() + payload.len());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(payload);
    out
}

/// Whether a frame made by [`encode`] is one the other side takes.
pub fn fits(frame: &[u8]) -> bool {
    let Some(json) = frame.first_chunk::<HEADER>().map(|head| u32::from_le_bytes(*head) as usize) else { return false };
    json <= MAX_JSON && frame.len().checked_sub(HEADER + json).is_some_and(|payload| payload <= MAX_PAYLOAD)
}

/// The message and the payload of a frame. Limits first, so a hostile length is never trusted.
pub fn decode<T: DeserializeOwned>(frame: &[u8]) -> Result<(T, &[u8]), Error> {
    let head: [u8; HEADER] = frame.get(..HEADER).and_then(|h| h.try_into().ok()).ok_or(Error::Short)?;
    let len = u32::from_le_bytes(head) as usize;
    if len > MAX_JSON {
        return Err(Error::Oversize);
    }
    let json = frame.get(HEADER..HEADER + len).ok_or(Error::Short)?;
    let payload = &frame[HEADER + len..];
    if payload.len() > MAX_PAYLOAD {
        return Err(Error::Oversize);
    }
    let text = std::str::from_utf8(json).map_err(|_| Error::Utf8)?;
    let message = serde_json::from_str(text).map_err(|_| Error::Json)?;
    Ok((message, payload))
}

/// A frame the host sends.
pub fn to_plugin(message: &ToPlugin, payload: &[u8]) -> Vec<u8> {
    encode(message, payload)
}

/// A frame the host received.
pub fn from_plugin(frame: &[u8]) -> Result<(FromPlugin, &[u8]), Error> {
    decode(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{FileId, FileOutcome, PictureId, RequestId};

    #[test]
    fn a_frame_is_length_json_payload_and_decodes_to_what_was_encoded() {
        let msg = ToPlugin::File { request: RequestId(1), outcome: FileOutcome::Data { size: 3 } };
        let frame = to_plugin(&msg, b"abc");
        let json = serde_json::to_vec(&msg).unwrap();
        assert_eq!(&frame[..HEADER], &(json.len() as u32).to_le_bytes());
        assert_eq!(&frame[HEADER..HEADER + json.len()], &json[..]);
        assert_eq!(&frame[HEADER + json.len()..], b"abc");
        let (back, payload): (ToPlugin, &[u8]) = decode(&frame).unwrap();
        assert_eq!(back, msg);
        assert_eq!(payload, b"abc");
    }

    #[test]
    fn an_empty_payload_is_the_usual_case() {
        let frame = encode(&FromPlugin::Picture { picture: PictureId(9) }, &[]);
        let (msg, payload) = from_plugin(&frame).unwrap();
        assert_eq!(msg, FromPlugin::Picture { picture: PictureId(9) });
        assert!(payload.is_empty());
        let frame = encode(&FromPlugin::Read { request: RequestId(1), file: FileId(2) }, &[]);
        assert_eq!(from_plugin(&frame).unwrap().0, FromPlugin::Read { request: RequestId(1), file: FileId(2) });
    }

    #[test]
    fn short_and_lying_frames_are_refused_before_anything_is_read() {
        assert_eq!(from_plugin(&[]).err(), Some(Error::Short));
        assert_eq!(from_plugin(&[5, 0, 0]).err(), Some(Error::Short));
        assert_eq!(from_plugin(&[5, 0, 0, 0, b'{', b'}']).err(), Some(Error::Short), "the length says five bytes, two follow");
        assert_eq!(from_plugin(&[0xff, 0xff, 0xff, 0xff]).err(), Some(Error::Oversize));
        let mut too_long = ((MAX_JSON + 1) as u32).to_le_bytes().to_vec();
        too_long.extend(std::iter::repeat_n(b' ', MAX_JSON + 1));
        assert_eq!(from_plugin(&too_long).err(), Some(Error::Oversize));
        assert!(!fits(&too_long) && fits(&encode(&FromPlugin::Close, b"x")));
        assert!(!fits(&[]) && !fits(&[5, 0, 0]) && !fits(&[5, 0, 0, 0, b'{', b'}']));
        let most = encode(&FromPlugin::Close, &vec![0; MAX_PAYLOAD]);
        assert!(fits(&most) && !fits(&[most, vec![0]].concat()));
    }

    #[test]
    fn the_json_part_must_be_utf8_and_a_message_of_the_expected_side() {
        let mut bad = (2u32).to_le_bytes().to_vec();
        bad.extend_from_slice(&[0xff, 0xfe]);
        assert_eq!(from_plugin(&bad).err(), Some(Error::Utf8));
        let frame = encode(&ToPlugin::Open { api: 1, record: None, app: None, account: None, answer: None }, &[]);
        assert_eq!(from_plugin(&frame).err(), Some(Error::Json), "a host message is not a plug-in message");
        let frame = encode(&FromPlugin::Close, &[]);
        assert_eq!(from_plugin(&frame).unwrap().0, FromPlugin::Close);
        let frame = encode(&serde_json::json!({"type": "close", "extra": 1}), &[]);
        assert_eq!(from_plugin(&frame).unwrap().0, FromPlugin::Close, "unknown fields are ignored");
    }
}
