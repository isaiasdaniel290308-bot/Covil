//! Lê playlists, álbuns e músicas do Spotify (só os nomes).
//!
//! O áudio do Spotify é protegido, então o Covil faz como os bots do Discord:
//! lê a lista de músicas da página pública de "embed" do Spotify e procura
//! cada uma no YouTube na hora de tocar. Não precisa de conta nem de chave de API.

use anyhow::{anyhow, Context, Result};
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Playlist,
    Album,
    Track,
}

impl Kind {
    fn path(self) -> &'static str {
        match self {
            Kind::Playlist => "playlist",
            Kind::Album => "album",
            Kind::Track => "track",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpotifyTrack {
    pub title: String,
    pub artists: String,
    pub duration_ms: u64,
}

pub fn parse_link(input: &str) -> Option<(Kind, String)> {
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| {
        Regex::new(r"(?:open\.spotify\.com/(?:intl-[a-zA-Z-]+/)?(?:embed/)?|spotify:)(playlist|album|track)[/:]([A-Za-z0-9]{10,40})").unwrap()
    });
    let c = re.captures(input.trim())?;
    let kind = match &c[1] {
        "playlist" => Kind::Playlist,
        "album" => Kind::Album,
        _ => Kind::Track,
    };
    Some((kind, c[2].to_string()))
}

/// Baixa a página de embed e devolve (nome da lista, músicas).
pub fn fetch(kind: Kind, id: &str) -> Result<(String, Vec<SpotifyTrack>)> {
    let url = format!("https://open.spotify.com/embed/{}/{}", kind.path(), id);
    let html = ureq::get(&url)
        .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36")
        .set("Accept-Language", "pt-BR,pt;q=0.9,en;q=0.8")
        .call()
        .map_err(|e| anyhow!("o Spotify não respondeu: {e}"))?
        .into_string()?;
    parse_embed(&html, kind)
}

pub fn parse_embed(html: &str, kind: Kind) -> Result<(String, Vec<SpotifyTrack>)> {
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| {
        Regex::new(r#"(?s)<script[^>]*id="__NEXT_DATA__"[^>]*>(.*?)</script>"#).unwrap()
    });
    let json = re
        .captures(html)
        .map(|c| c[1].to_string())
        .context("não achei a lista de músicas na página do Spotify (a playlist é pública?)")?;
    let v: Value =
        serde_json::from_str(&json).context("formato inesperado da página do Spotify")?;
    let entity = find_key(&v, "entity").unwrap_or(&v);
    let name = entity
        .get("name")
        .or_else(|| entity.get("title"))
        .and_then(|x| x.as_str())
        .unwrap_or("Spotify")
        .to_string();

    let mut tracks = Vec::new();
    if let Some(list) = find_key(entity, "trackList").and_then(|x| x.as_array()) {
        for t in list {
            let title = t
                .get("title")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let artists = t
                .get("subtitle")
                .and_then(|x| x.as_str())
                .map(|s| s.replace('\u{a0}', " "))
                .unwrap_or_default();
            let duration_ms = t.get("duration").and_then(|x| x.as_u64()).unwrap_or(0);
            if !title.is_empty() {
                tracks.push(SpotifyTrack {
                    title,
                    artists,
                    duration_ms,
                });
            }
        }
    } else if kind == Kind::Track {
        let artists = entity
            .get("artists")
            .and_then(|a| a.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.get("name").and_then(|n| n.as_str()))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .or_else(|| {
                entity
                    .get("subtitle")
                    .and_then(|x| x.as_str())
                    .map(String::from)
            })
            .unwrap_or_default();
        let duration_ms = entity.get("duration").and_then(|x| x.as_u64()).unwrap_or(0);
        tracks.push(SpotifyTrack {
            title: name.clone(),
            artists,
            duration_ms,
        });
    }
    if tracks.is_empty() {
        return Err(anyhow!("essa lista do Spotify veio vazia (ela é pública?)"));
    }
    Ok((name, tracks))
}

fn find_key<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(m) => {
            if let Some(x) = m.get(key) {
                return Some(x);
            }
            m.values().find_map(|x| find_key(x, key))
        }
        Value::Array(a) => a.iter().find_map(|x| find_key(x, key)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        assert_eq!(
            parse_link("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=abc"),
            Some((Kind::Playlist, "37i9dQZF1DXcBWIGoYBM5M".into()))
        );
        assert_eq!(
            parse_link("https://open.spotify.com/intl-pt/track/4cOdK2wGLETKBW3PvgPWqT"),
            Some((Kind::Track, "4cOdK2wGLETKBW3PvgPWqT".into()))
        );
        assert_eq!(
            parse_link("spotify:album:1DFixLWuPkv3KT3TnV35m3").map(|x| x.0),
            Some(Kind::Album)
        );
        assert_eq!(parse_link("https://youtu.be/dQw4w9WgXcQ"), None);
    }

    #[test]
    fn parses_embed_json() {
        let html = r#"<html><body><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"type":"playlist","name":"Today's Top Hits","trackList":[{"uri":"spotify:track:1","title":"Housewife","subtitle":"Tate McRae","duration":208000},{"uri":"spotify:track:2","title":"BbY WOW","subtitle":"KAROL G, Judeline","duration":225000}]}}}}}}</script></body></html>"#;
        let (name, t) = parse_embed(html, Kind::Playlist).unwrap();
        assert_eq!(name, "Today's Top Hits");
        assert_eq!(t.len(), 2);
        assert_eq!(t[1].artists, "KAROL G, Judeline");
        assert_eq!(t[0].duration_ms, 208000);
    }
}
