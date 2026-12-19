//! Music reads: one artist's or album's own record, and its children (an artist's albums, an
//! album's tracks); one playlist's record and its items. `docs/pms-api.md` §11 is the contract, and says which parts of it are assumed.
//!
//! The first two are the calls a video page already makes (`Client::metadata`, `Client::children_paged`).
//! They are spelled again here for two reasons. A music page keeps a refusal, an absence and a
//! failed read apart, which `Option` cannot say ([`MusicOutcome`]). And the item read is the plain
//! record: `includeChapters`, `includeMarkers` and `includeOnDeck`, which `Client::metadata` adds
//! for a video, ask for nothing an artist or an album has.

use super::client::{Client, JsonStatusOutcome};
use super::models::MediaContainer;
use super::paging::{paged_path, PageReq};

/// A music read keeps apart the answers a music page presents differently. Every other failure (no
/// response, an unexpected status, a malformed 2xx body) is one retryable `Transport`.
pub enum MusicOutcome {
    Ok(MediaContainer),
    /// HTTP 401 or 403: this account may not read the item.
    Denied,
    /// HTTP 404: the server holds no such item (deleted, or another server's key).
    Missing,
    Transport,
}

impl Client {
    /// `GET /library/metadata/{ratingKey}` for one artist's or album's own record
    /// (`.metadata[0]`). It is the item a viewer opened, so it sends no `skipRefresh`.
    pub fn music_item(&self, rating_key: &str) -> MusicOutcome {
        self.music_get(&format!("/library/metadata/{rating_key}"))
    }

    /// `GET /library/metadata/{ratingKey}/children` as one window: an artist's albums or an
    /// album's tracks, with `totalSize` the whole listing.
    pub fn music_children(&self, rating_key: &str, start: i64, size: i64) -> MusicOutcome {
        let path = paged_path(
            &format!("/library/metadata/{rating_key}/children"),
            PageReq::window(start, size),
        );
        self.music_get(&path)
    }

    /// `GET /playlists/{ratingKey}`: one playlist's own record (`.metadata[0]`).
    pub fn playlist_item(&self, rating_key: &str) -> MusicOutcome {
        self.music_get(&format!("/playlists/{rating_key}"))
    }

    /// `GET /playlists/{ratingKey}/items` as one window: what the playlist holds, in the playlist's
    /// own order, with `totalSize` the whole of it.
    pub fn playlist_items(&self, rating_key: &str, start: i64, size: i64) -> MusicOutcome {
        self.music_get(&paged_path(&format!("/playlists/{rating_key}/items"), PageReq::window(start, size)))
    }

    fn music_get(&self, path: &str) -> MusicOutcome {
        match self.get_json_status(path) {
            JsonStatusOutcome::Transport => MusicOutcome::Transport,
            JsonStatusOutcome::Response {
                status: 401 | 403, ..
            } => MusicOutcome::Denied,
            JsonStatusOutcome::Response { status: 404, .. } => MusicOutcome::Missing,
            JsonStatusOutcome::Response {
                status: 200..=299,
                parsed: Some(page),
            } => MusicOutcome::Ok(page),
            JsonStatusOutcome::Response { .. } => MusicOutcome::Transport,
        }
    }
}

#[cfg(test)]
mod tests {
    // Dev-only, for the reason `collections.rs` gives beside its own copy of this fixture: it drives
    // a plaintext loopback PMS with a real client, which a store build's credential policy refuses.
    #[cfg(feature = "devtriggers")]
    mod loopback {
        use super::super::*;
        use crate::plex::{Origin, ServerId};
        use std::io::{Read, Write};

        /// One call against a server that answers `status` and `body` to the request line `expect`.
        fn outcome_for(
            expect: &'static str,
            status: &str,
            body: &'static str,
            call: impl FnOnce(&Client) -> MusicOutcome,
        ) -> Option<MusicOutcome> {
            use plx_base::testnet::{self, CLIENT_WAIT};
            // The agent sandbox denies loopback binds; the ordinary host suite runs this branch.
            let Ok(listener) = std::net::TcpListener::bind("127.0.0.1:0") else {
                return None;
            };
            let port = listener.local_addr().unwrap().port();
            let status = status.to_string();
            let server = testnet::serve_once(listener, CLIENT_WAIT, move |mut socket| {
                let mut request = [0u8; 4096];
                let n = socket.read(&mut request).expect("read music request");
                let request = String::from_utf8_lossy(&request[..n]);
                assert!(request.starts_with(expect), "{request}");
                assert!(request.contains("Accept: application/json"));
                write!(
                    socket,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .expect("write music response");
            });
            let client = Client::new(
                ServerId::UNSET,
                "fixture",
                Origin::http("127.0.0.1", port as i32),
                "",
                "cid",
            );
            let outcome = call(&client);
            server.join().unwrap();
            Some(outcome)
        }

        // The client appends its token parameter to every path, so each line is pinned up to it:
        // nothing else follows the path the call built.
        const CHILDREN: &str =
            "GET /library/metadata/931101/children?X-Plex-Container-Start=60&X-Plex-Container-Size=60&X-Plex-Token=";
        const EMPTY: &str = r#"{"MediaContainer":{}}"#;

        fn children(status: &str, body: &'static str) -> Option<MusicOutcome> {
            outcome_for(CHILDREN, status, body, |client| client.music_children("931101", 60, 60))
        }

        /// The item read is the plain record with no parameter of its own, and the children read is
        /// one window.
        #[test]
        fn the_item_read_is_the_plain_record_and_the_children_read_is_a_window() {
            let page = r#"{"MediaContainer":{"size":1,"totalSize":14,"Metadata":[{"type":"track","ratingKey":"935123"}]}}"#;
            let Some(window) = children("200 OK", page) else {
                return;
            };
            let MusicOutcome::Ok(window) = window else {
                panic!("a 2xx page is the page");
            };
            assert_eq!((window.total_size, window.metadata.len()), (14, 1));

            let record = r#"{"MediaContainer":{"size":1,"Metadata":[{"type":"album","ratingKey":"931101"}]}}"#;
            let item = outcome_for("GET /library/metadata/931101?X-Plex-Token=", "200 OK", record, |client| {
                client.music_item("931101")
            });
            let Some(MusicOutcome::Ok(item)) = item else {
                panic!("a 2xx record is the record");
            };
            assert_eq!(item.metadata[0].kind, "album");
        }

        /// A playlist is asked for under `/playlists`, its record plain and its items a window.
        #[test]
        fn a_playlists_record_and_its_items_are_read_under_playlists() {
            let items = r#"{"MediaContainer":{"size":1,"totalSize":70,"Metadata":[{"type":"track","ratingKey":"935123"}]}}"#;
            let expect = "GET /playlists/938001/items?X-Plex-Container-Start=60&X-Plex-Container-Size=60&X-Plex-Token=";
            let Some(window) = outcome_for(expect, "200 OK", items, |client| client.playlist_items("938001", 60, 60)) else {
                return;
            };
            let MusicOutcome::Ok(window) = window else { panic!("a 2xx page is the page") };
            assert_eq!((window.total_size, window.metadata.len()), (70, 1));

            let record = r#"{"MediaContainer":{"size":1,"Metadata":[{"type":"playlist","ratingKey":"938001","composite":"/playlists/938001/composite/1"}]}}"#;
            let item = outcome_for("GET /playlists/938001?X-Plex-Token=", "200 OK", record, |client| client.playlist_item("938001"));
            let Some(MusicOutcome::Ok(item)) = item else { panic!("a 2xx record is the record") };
            assert_eq!((item.metadata[0].kind.as_str(), item.metadata[0].composite.as_str()), ("playlist", "/playlists/938001/composite/1"));
        }

        #[test]
        fn a_refusal_an_absence_and_a_bad_body_keep_their_meanings() {
            let Some(denied) = children("403 Forbidden", EMPTY) else {
                return;
            };
            assert!(matches!(denied, MusicOutcome::Denied));
            assert!(matches!(
                children("401 Unauthorized", EMPTY),
                Some(MusicOutcome::Denied)
            ));
            assert!(matches!(
                children("404 Not Found", EMPTY),
                Some(MusicOutcome::Missing)
            ));
            assert!(matches!(
                children("500 Internal Server Error", EMPTY),
                Some(MusicOutcome::Transport)
            ));
            assert!(matches!(
                children("200 OK", "not json"),
                Some(MusicOutcome::Transport)
            ));
        }
    }
}
