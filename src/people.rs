//! Profiles: who made a playlist, what else they share, and whom they follow.
use crate::covers;
use librespot_core::Session;
use serde_json::Value;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const LISTS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    /// Account name, as in the address.
    pub user: String,
    pub name: String,
    /// Name of the picture; empty without one.
    pub art: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub who: Person,
    pub followers: Option<u64>,
    pub following: Option<u64>,
    /// Address, name and picture of each public playlist.
    pub lists: Vec<(String, String, String)>,
    pub follows: Vec<Person>,
    pub fans: Vec<Person>,
    /// The user follows them.
    pub mine: bool,
    pub loading: bool,
    pub failed: bool,
}

/// `spotify:user:name`, or a link to a profile, as an account name.
pub fn account(q: &str) -> Option<String> {
    let path = match q.trim().split_once("open.spotify.com/") {
        Some((_, p)) => p.split(['?', '#']).next()?.replace('/', ":"),
        None => q.trim().strip_prefix("spotify:")?.to_string(),
    };
    let mut p = path.split(':').filter(|s| !s.starts_with("intl-"));
    let name = (p.next()? == "user").then(|| p.next())??;
    // `spotify:user:name:collection` and the like are lists.
    (!name.is_empty() && p.next().is_none_or(str::is_empty)).then(|| decode(name))
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn page(user: &str) -> String {
    format!("https://open.spotify.com/user/{}", encode(user))
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn picture(v: &Value) -> String {
    // Pictures kept elsewhere (an old Facebook one, say) are left out.
    let u = v["image_url"].as_str().unwrap_or("");
    if let Some(hex) = u.strip_prefix("spotify:image:") {
        format!("img:{hex}")
    } else {
        Some(format!("url:{u}")).filter(|u| covers::known(u)).unwrap_or_default()
    }
}

fn person(v: &Value) -> Option<Person> {
    let user = account(v["uri"].as_str()?)?;
    let name = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&user).to_string();
    Some(Person { name, art: picture(v), user })
}

fn people(v: &Value) -> Vec<Person> {
    v["profiles"].as_array().map_or(vec![], |a| a.iter().filter_map(person).collect())
}

fn lists(v: &Value) -> Vec<(String, String, String)> {
    let one = |p: &Value| {
        let uri = p["uri"].as_str().filter(|u| u.contains(":playlist:"))?;
        // Older addresses carry their owner; everything else here uses the short form.
        let uri = format!("spotify:playlist:{}", uri.rsplit(':').next()?);
        let name = p["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Untitled");
        let art = Some(picture(p)).filter(|a| !a.is_empty()).unwrap_or_else(|| format!("pl:{uri}"));
        Some((uri, name.to_string(), art))
    };
    v["public_playlists"].as_array().map_or(vec![], |a| a.iter().filter_map(one).collect())
}

fn profile(user: &str, v: &Value) -> Profile {
    let mut who = person(v).unwrap_or_default();
    who.user = user.into();
    if who.name.is_empty() {
        who.name = v["name"].as_str().unwrap_or(user).into();
    }
    Profile { who, followers: v["followers_count"].as_u64(), following: v["following_count"].as_u64(), lists: lists(v), ..Default::default() }
}

/// Just the name and picture.
pub async fn meet(s: &Session, user: &str) -> Res<Person> {
    let v = serde_json::from_slice(&s.spclient().get_user_profile(&encode(user), Some(0), Some(0)).await?)?;
    Ok(profile(user, &v).who)
}

pub async fn visit(s: &Session, user: &str) -> Res<Profile> {
    let (name, api) = (encode(user), s.spclient());
    let (main, follows, fans) = tokio::join!(api.get_user_profile(&name, Some(LISTS as u32), Some(0)), api.get_user_following(&name), api.get_user_followers(&name));
    let v: Value = serde_json::from_slice(&main?)?;
    let mut p = profile(user, &v);
    // Some people keep these to themselves; the rest of the page still works.
    let read = |r: librespot_core::spclient::SpClientResult| r.ok().and_then(|b| serde_json::from_slice(&b).ok()).map_or(vec![], |v: Value| people(&v));
    (p.follows, p.fans) = (read(follows), read(fans));
    let me = s.username();
    p.mine = match v["is_following"].as_bool() {
        Some(on) => on,
        None if user == me => false,
        None => read(api.get_user_following(&encode(&me)).await).iter().any(|o| o.user == user),
    };
    Ok(p)
}

fn wish(uri: &str) -> String {
    serde_json::json!({ "target_uris": [uri] }).to_string()
}

pub async fn follow(s: &Session, user: &str, on: bool) -> Res<()> {
    follow_uri(s, &format!("spotify:user:{}", encode(user)), on).await
}

/// Follow someone, or stop following them.
pub async fn follow_uri(s: &Session, uri: &str, on: bool) -> Res<()> {
    use reqwest::{Method, header};
    let json = header::HeaderValue::from_static("application/json");
    let h = [(header::ACCEPT, json.clone()), (header::CONTENT_TYPE, json)].into_iter().collect();
    let how = if on { Method::POST } else { Method::DELETE };
    s.spclient().request(&how, "/socialgraph/v2/following?format=json", Some(h), Some(wish(uri).as_bytes())).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_lead_to_people() {
        for q in ["https://open.spotify.com/user/a%20b?si=1", "spotify:user:a%20b", "https://open.spotify.com/intl-de/user/a%20b"] {
            assert_eq!(account(q).as_deref(), Some("a b"), "{q}");
        }
        for q in ["spotify:user:me:collection", "spotify:playlist:x", "someone", "spotify:user:"] {
            assert_eq!(account(q), None, "{q}");
        }
        assert_eq!(encode("a b/é"), "a%20b%2F%C3%A9");
        assert_eq!(account(&page("a b/é")).as_deref(), Some("a b/é"));
        assert_eq!(wish("spotify:user:a%20b"), r#"{"target_uris":["spotify:user:a%20b"]}"#);
    }

    #[test]
    fn reads_a_profile() {
        let v = serde_json::json!({
            "uri": "spotify:user:31abc", "name": "Sam", "image_url": "https://i.scdn.co/image/ab",
            "followers_count": 12, "following_count": 3,
            "public_playlists": [
                { "uri": "spotify:playlist:1", "name": "gym", "image_url": "spotify:image:ff00" },
                { "uri": "spotify:user:31abc:playlist:2", "name": " ", "image_url": "spotify:mosaic:a:b:c:d" },
                { "uri": "spotify:album:3", "name": "no" }
            ]
        });
        let p = profile("31abc", &v);
        assert_eq!(p.who, Person { user: "31abc".into(), name: "Sam".into(), art: "url:https://i.scdn.co/image/ab".into() });
        assert_eq!((p.followers, p.following), (Some(12), Some(3)));
        let l = |u: &str, n: &str, a: &str| (u.to_string(), n.to_string(), a.to_string());
        assert_eq!(p.lists, [l("spotify:playlist:1", "gym", "img:ff00"), l("spotify:playlist:2", "Untitled", "pl:spotify:playlist:2")]);
        // Nameless and empty answers still make a page.
        assert_eq!(profile("x", &serde_json::json!({ "uri": "spotify:user:x" })).who.name, "x");
        assert_eq!(profile("x", &Value::Null).who.name, "x");
        assert_eq!(people(&serde_json::json!({ "profiles": [{ "uri": "spotify:user:y", "name": "Y" }, { "uri": "spotify:artist:z" }] })).len(), 1);
    }
}
