//! What the user has saved with Spotify: Liked Songs and followed artists.
use librespot_core::Session;
use protobuf::CodedInputStream;
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue};
use std::hash::{DefaultHasher, Hash, Hasher};

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
/// Names of the lists.
pub const SONGS: &str = "collection";
pub const ARTISTS: &str = "artist";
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
fn body(user: &str, set: &str, uri: &str, on: bool, now: u64) -> Vec<u8> {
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
    bytes(&mut out, 2, set.as_bytes());
    bytes(&mut out, 3, &item);
    bytes(&mut out, 4, format!("{:016x}", key(&format!("{uri}{on}{now}"))).as_bytes());
    out
}

async fn ask(s: &Session, what: &str, body: &[u8]) -> Res<Vec<u8>> {
    let mut h = HeaderMap::new();
    h.insert(CONTENT_TYPE, HeaderValue::from_static(KIND));
    h.insert(ACCEPT, HeaderValue::from_static(KIND));
    Ok(s.spclient().request(&reqwest::Method::POST, &format!("/collection/v2/{what}"), Some(h), Some(body)).await?.to_vec())
}

/// `PageResponse`: the addresses in it, and what to ask for the next page with.
fn page(b: &[u8]) -> protobuf::Result<(Vec<String>, String)> {
    let mut s = CodedInputStream::from_bytes(b);
    let (mut uris, mut next) = (vec![], String::new());
    while let Some(tag) = s.read_raw_tag_or_eof()? {
        match tag {
            10 => {
                let item = s.read_bytes()?;
                let mut i = CodedInputStream::from_bytes(&item);
                let (mut uri, mut gone) = (String::new(), false);
                while let Some(tag) = i.read_raw_tag_or_eof()? {
                    match tag {
                        10 => uri = i.read_string()?,
                        24 => gone = i.read_bool()?,
                        t => skip(&mut i, t)?,
                    }
                }
                if !gone {
                    uris.push(uri);
                }
            }
            18 => next = s.read_string()?,
            t => skip(&mut s, t)?,
        }
    }
    Ok((uris, next))
}

fn skip(s: &mut CodedInputStream, tag: u32) -> protobuf::Result<()> {
    protobuf::rt::skip_field_for_tag(tag, s)
}

/// Whether a list holds this address.
pub async fn holds(s: &Session, set: &str, uri: &str) -> Res<bool> {
    let mut token = String::new();
    for _ in 0..20 {
        let mut b = vec![];
        bytes(&mut b, 1, s.username().as_bytes());
        bytes(&mut b, 2, set.as_bytes());
        if !token.is_empty() {
            bytes(&mut b, 3, token.as_bytes());
        }
        b.push(4 << 3);
        varint(&mut b, 1000);
        let (uris, next) = page(&ask(s, "paging", &b).await?)?;
        if uris.iter().any(|u| u == uri) {
            return Ok(true);
        }
        if next.is_empty() {
            break;
        }
        token = next;
    }
    Ok(false)
}

pub async fn save(s: &Session, set: &str, uri: &str, on: bool) -> Res<()> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    ask(s, "write", &body(&s.username(), set, uri, on, now)).await.map(drop)
}

#[cfg(test)]
#[test]
fn write_requests_are_well_formed() {
    let b = body("me", SONGS, "spotify:track:x", true, 1_800_000_000);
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
    assert!(body("me", SONGS, "u", false, 1).windows(2).any(|w| w == [24, 1]));
}

#[cfg(test)]
#[test]
fn pages_are_read() {
    let item = |uri: &str, gone: bool| {
        let mut i = vec![];
        bytes(&mut i, 1, uri.as_bytes());
        i.extend([16, 5, 24, gone as u8]);
        bytes(&mut i, 4, b"from");
        i
    };
    let mut b = vec![];
    bytes(&mut b, 1, &item("a", false));
    bytes(&mut b, 1, &item("b", true));
    bytes(&mut b, 2, b"more");
    bytes(&mut b, 3, b"sync");
    assert_eq!(page(&b).unwrap(), (vec!["a".into()], "more".into()));
    assert_eq!(page(&[]).unwrap(), (vec![], String::new()));
    assert!(page(b"\x0a\xff").is_err());
}
