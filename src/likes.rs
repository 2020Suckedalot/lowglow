//! Saving songs to the user's Liked Songs.
use librespot_core::Session;
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue};
use std::hash::{DefaultHasher, Hash, Hasher};

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const KIND: &str = "application/vnd.collection-v2.spotify.proto";

/// Stands for a song in the set of likes: thousands of addresses would cost real memory.
pub fn key(uri: &str) -> u64 {
    let mut h = DefaultHasher::new();
    uri.hash(&mut h);
    h.finish()
}

/// Local files have no place in Liked Songs.
pub fn can(uri: &str) -> bool {
    uri.starts_with("spotify:track:") || uri.starts_with("demo:")
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v > 127 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}

fn bytes(out: &mut Vec<u8>, field: u8, b: &[u8]) {
    out.push(field << 3 | 2);
    varint(out, b.len() as u64);
    out.extend(b);
}

/// `WriteRequest` of collection2v2.proto, which librespot ships without building.
fn body(user: &str, uri: &str, on: bool, now: u64) -> Vec<u8> {
    let mut item = vec![];
    bytes(&mut item, 1, uri.as_bytes());
    if on {
        item.push(2 << 3);
        varint(&mut item, now);
    } else {
        item.extend([3 << 3, 1]);
    }
    let mut out = vec![];
    bytes(&mut out, 1, user.as_bytes());
    bytes(&mut out, 2, b"collection");
    bytes(&mut out, 3, &item);
    bytes(&mut out, 4, format!("{:016x}", key(&format!("{uri}{on}{now}"))).as_bytes());
    out
}

pub async fn save(s: &Session, uri: &str, on: bool) -> Res<()> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    let mut h = HeaderMap::new();
    h.insert(CONTENT_TYPE, HeaderValue::from_static(KIND));
    h.insert(ACCEPT, HeaderValue::from_static(KIND));
    let b = body(&s.username(), uri, on, now);
    s.spclient().request(&reqwest::Method::POST, "/collection/v2/write", Some(h), Some(&b)).await?;
    Ok(())
}

#[cfg(test)]
#[test]
fn write_requests_are_well_formed() {
    use protobuf::CodedInputStream;
    let b = body("me", "spotify:track:x", true, 1_800_000_000);
    let mut s = CodedInputStream::from_bytes(&b);
    let mut got = vec![];
    while let Some(tag) = s.read_raw_tag_or_eof().unwrap() {
        assert_eq!(tag & 7, 2);
        got.push((tag >> 3, s.read_bytes().unwrap()));
    }
    assert_eq!((got[0].0, got[0].1.as_slice(), got[1].1.as_slice(), got[3].0), (1, &b"me"[..], &b"collection"[..], 4));
    let mut i = CodedInputStream::from_bytes(&got[2].1);
    assert_eq!((i.read_raw_tag_or_eof().unwrap(), i.read_string().unwrap()), (Some(10), "spotify:track:x".into()));
    assert_eq!((i.read_raw_tag_or_eof().unwrap(), i.read_int32().unwrap()), (Some(16), 1_800_000_000));
    assert!(body("me", "u", false, 1).windows(2).any(|w| w == [24, 1]));
}
