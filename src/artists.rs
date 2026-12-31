//! Artist pages: top songs, releases and similar artists.
use crate::likes;
use crate::people::{self, Person};
use librespot_core::{Session, SpotifyId};
use librespot_protocol::extended_metadata::{BatchedEntityRequest, EntityRequest, ExtensionQuery};
use librespot_protocol::extension_kind::ExtensionKind;
use librespot_protocol::metadata as pb;
use protobuf::{EnumOrUnknown, Message};
use std::collections::HashMap;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const RELEASES: usize = 75;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub uri: String,
    pub name: String,
    pub year: String,
    pub art: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Artist {
    /// `user` holds the artist's address.
    pub who: Person,
    pub top: Vec<String>,
    /// The user's own likes among their songs.
    pub liked: Vec<String>,
    pub albums: Vec<Release>,
    pub singles: Vec<Release>,
    pub similar: Vec<Person>,
    /// The user follows them.
    pub mine: bool,
    pub loading: bool,
    pub failed: bool,
}

fn uri(kind: &str, gid: &[u8]) -> Option<String> {
    Some(format!("spotify:{kind}:{}", SpotifyId::from_raw(gid).ok()?.to_base62().ok()?))
}

/// The picture closest to 300 pixels wide.
fn art(group: &pb::ImageGroup, loose: &[pb::Image]) -> String {
    let i = group.image.iter().chain(loose).filter(|i| !i.file_id().is_empty()).min_by_key(|i| i.width().abs_diff(300));
    i.map_or(String::new(), |i| format!("img:{}", i.file_id().iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

/// Details of many things in one request each fifty.
async fn batch<M: Message>(s: &Session, kind: ExtensionKind, uris: &[String]) -> Res<HashMap<String, M>> {
    let mut out = HashMap::new();
    for part in uris.chunks(50) {
        let one = |u: &String| EntityRequest {
            entity_uri: u.clone(),
            query: vec![ExtensionQuery { extension_kind: EnumOrUnknown::new(kind), ..Default::default() }],
            ..Default::default()
        };
        let req = BatchedEntityRequest { entity_request: part.iter().map(one).collect(), ..Default::default() };
        for d in s.spclient().get_extended_metadata(req).await?.extended_metadata.into_iter().flat_map(|m| m.extension_data) {
            if let Some(v) = d.extension_data.as_ref().filter(|v| !v.value.is_empty()) {
                out.insert(d.entity_uri.clone(), M::parse_from_bytes(&v.value)?);
            }
        }
    }
    Ok(out)
}

/// Each release once, in its current edition.
fn releases(g: &[pb::AlbumGroup]) -> Vec<String> {
    g.iter().filter_map(|g| uri("album", g.album.first()?.gid())).take(RELEASES).collect()
}

fn shelf(uris: &[String], known: &HashMap<String, pb::Album>) -> Vec<Release> {
    let mut v: Vec<_> = uris.iter().filter_map(|u| Some((u, known.get(u)?))).collect();
    v.sort_by_key(|(_, a)| {
        let d = a.date.get_or_default();
        std::cmp::Reverse((d.year(), d.month(), d.day()))
    });
    let one = |(u, a): (&String, &pb::Album)| Release {
        uri: u.clone(),
        name: a.name().into(),
        year: Some(a.date.get_or_default().year()).filter(|y| *y > 0).map_or(String::new(), |y| y.to_string()),
        art: art(a.cover_group.get_or_default(), &a.cover),
    };
    v.into_iter().map(one).collect()
}

fn top(a: &pb::Artist, country: &str) -> Vec<String> {
    let of = |c: &str| a.top_track.iter().find(|t| t.country() == c && !t.track.is_empty());
    let t = of(country).or_else(|| of("")).or(a.top_track.iter().find(|t| !t.track.is_empty()));
    t.map_or(vec![], |t| t.track.iter().filter_map(|t| uri("track", t.gid())).take(10).collect())
}

pub async fn visit(s: &Session, address: &str, user: &str) -> Res<Artist> {
    let mut got: HashMap<String, pb::Artist> = batch(s, ExtensionKind::ARTIST_V4, &[address.to_string()]).await?;
    let a = got.remove(address).ok_or("no such artist")?;
    let (albums, singles) = (releases(&a.album_group), releases(&a.single_group));
    let all: Vec<String> = albums.iter().chain(&singles).cloned().collect();
    let similar: Vec<String> = a.related.iter().filter_map(|r| uri("artist", r.gid())).take(12).collect();
    let id = address.rsplit(':').next().unwrap_or("");
    let mine = format!("spotify:user:{user}:collection:artist:{id}");
    let (discs, others, liked, mine) = tokio::join!(
        batch::<pb::Album>(s, ExtensionKind::ALBUM_V4, &all),
        batch::<pb::Artist>(s, ExtensionKind::ARTIST_V4, &similar),
        crate::engine::songs(s, &mine),
        likes::holds(s, likes::ARTISTS, address),
    );
    // Each of these is a part of the page that can be missing.
    let discs = discs.inspect_err(|e| log::warn!("releases: {e}")).unwrap_or_default();
    let others = others.inspect_err(|e| log::warn!("similar artists: {e}")).unwrap_or_default();
    let liked = liked.inspect_err(|e| log::info!("liked songs of an artist: {e}")).unwrap_or_default();
    let mine = mine.inspect_err(|e| log::warn!("followed artists: {e}")).unwrap_or_default();
    let mut top = top(&a, &s.country());
    if top.is_empty() {
        top = crate::engine::songs(s, address).await.unwrap_or_default();
        top.truncate(10);
    }
    let person = |u: &str, a: &pb::Artist| Person { user: u.into(), name: a.name().into(), art: art(a.portrait_group.get_or_default(), &a.portrait) };
    Ok(Artist {
        who: person(address, &a),
        top,
        liked,
        mine,
        albums: shelf(&albums, &discs),
        singles: shelf(&singles, &discs),
        similar: similar.iter().filter_map(|u| Some(person(u, others.get(u)?))).collect(),
        ..Default::default()
    })
}

/// Follow an artist, or stop. Spotify has kept these in two places over time, so look whether it worked.
pub async fn follow(s: &Session, uri: &str, on: bool) -> Res<()> {
    let settled = async || {
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        likes::holds(s, likes::ARTISTS, uri).await.map(|now| now == on)
    };
    match likes::save(s, likes::ARTISTS, uri, on).await {
        // Not being able to look is no reason to doubt it.
        Ok(()) if settled().await.unwrap_or(true) => return Ok(()),
        Ok(()) => log::info!("following an artist had no effect; trying the other way"),
        Err(e) => log::info!("following an artist: {e}; trying the other way"),
    }
    people::follow_uri(s, uri, on).await?;
    if settled().await? { Ok(()) } else { Err("it had no effect".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_artist() {
        let gid = |n: u8| Some(vec![n; 16]);
        let track = |n| pb::Track { gid: gid(n), ..Default::default() };
        let tops = |c: &str, n| pb::TopTracks { country: Some(c.into()), track: vec![track(n)], ..Default::default() };
        let a = pb::Artist { top_track: vec![tops("", 1), tops("DE", 2), pb::TopTracks { country: Some("FR".into()), ..Default::default() }], ..Default::default() };
        assert_eq!(top(&a, "DE"), [uri("track", &[2; 16]).unwrap()]);
        assert_eq!(top(&a, "FR"), [uri("track", &[1; 16]).unwrap()]);
        assert!(top(&pb::Artist::default(), "DE").is_empty() && uri("track", b"").is_none());

        let img = |w, b| pb::Image { file_id: Some(vec![b; 2]), width: Some(w), ..Default::default() };
        assert_eq!(art(&pb::ImageGroup::default(), &[img(64, 1), img(320, 0xab), img(640, 3)]), "img:abab");
        assert_eq!(art(&pb::ImageGroup::default(), &[]), "");

        let album = |n, y| pb::Album { gid: gid(n), name: Some(format!("{y}")), date: protobuf::MessageField::some(pb::Date { year: Some(y), ..Default::default() }), ..Default::default() };
        let groups = [pb::AlbumGroup { album: vec![album(1, 2001), album(9, 1999)], ..Default::default() }, pb::AlbumGroup { album: vec![album(2, 2020)], ..Default::default() }];
        let uris = releases(&groups);
        let known = uris.iter().cloned().zip([album(1, 2001), album(2, 2020)]).collect();
        assert_eq!(shelf(&uris, &known).iter().map(|r| r.year.as_str()).collect::<Vec<_>>(), ["2020", "2001"]);
    }
}
