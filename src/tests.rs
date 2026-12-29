use super::*;
use crate::http::Pages;
use reqwest::Url;
use std::path::Path;

#[derive(Default)]
struct Fixtures {
    pages: HashMap<String, String>,
    anilist: Value,
    visited: Vec<String>,
}
impl Fixtures {
    fn page(&mut self, url: &str, body: impl ToString) {
        self.pages.insert(url.to_owned(), body.to_string());
    }
}
impl Pages for Fixtures {
    fn get(&mut self, url: &Url) -> Result<String> {
        self.visited.push(url.to_string());
        Ok(self
            .pages
            .get(url.as_str())
            .unwrap_or_else(|| panic!("Unexpected URL {url}"))
            .clone())
    }
    fn anilist(&self, _: &str) -> Result<Value> {
        Ok(self.anilist.clone())
    }
}
fn request(kind: &str, title: &str) -> Request {
    serde_json::from_value(json!({
        "version":1,"scope":if kind=="movie"{"movie"}else{"episode"},"name":title,
        "contentType":kind,"title":title,"year":2024,"targetDirectory":"library",
        "action":"releases","episodes":[{"season":1,"episode":2}]
    }))
    .unwrap()
}
fn magnet(c: char) -> String {
    format!(
        "magnet:?xt=urn:btih:{}&dn=Test%20Show",
        c.to_string().repeat(40)
    )
}
fn never(_: &[String], _: &Path, _: &Settings) -> Result<&'static str> {
    panic!("Unexpected download")
}
fn browse(f: &mut Fixtures, p: Provider, r: &Request) -> Result<Value> {
    execute(f, p, r, &Settings::default(), never)
}

const CATALOG: &str = "https://subsplease.org/shows/";
const SUB: &str = "https://subsplease.org/shows/test/";
const API: &str = "https://subsplease.org/api/?f=show&tz=UTC&sid=42";
fn subs() -> Fixtures {
    let mut f = Fixtures::default();
    f.page(
        CATALOG,
        r#"<div class="all-shows-link"><a href="test/" title="Test &amp; Show">Test</a></div>"#,
    );
    f.page(SUB, r#"<div id="show-release-table" sid="42"></div>"#);
    f.page(API,json!({"episode":{
        "Test & Show - 02":{"downloads":[{"res":"1080","magnet":magnet('a')},{"res":720,"magnet":magnet('b')}]},
        "Test & Show - 02.5":{"downloads":[{"res":"1080","magnet":magnet('c')}]},
        "03v2":{"downloads":[{"res":"1080p","magnet":magnet('d')}]}
    }}));
    f
}

#[test]
fn subs_catalog_api_and_fractional_specials() -> Result<()> {
    let mut f = subs();
    let mut r = request("anime", "Test & Show");
    r.action = Some(Action::Search);
    let shows = browse(&mut f, Provider::SubsPlease, &r)?;
    assert_eq!(shows["stage"], "shows");
    assert_eq!(shows["choices"][0]["id"], SUB);
    assert_eq!(f.visited, [CATALOG]);
    r.action = Some(Action::Releases);
    r.options = Some(Binding {
        url: Some(SUB.into()),
        ..Default::default()
    });
    let reply = browse(&mut f, Provider::SubsPlease, &r)?;
    let c = reply["choices"].as_array().unwrap();
    assert_eq!(f.visited, [CATALOG, SUB, API]);
    assert_eq!(c.len(), 4);
    assert_eq!(c[0]["title"], "Test & Show - 02 (1080p)");
    assert_eq!(c[0]["matches"], true);
    assert_eq!(c[1]["episode"], "S01E02");
    assert!(c[1]["detail"].as_str().unwrap().contains("another quality"));
    assert!(c[1..].iter().all(|v| v["matches"] == false));
    assert!(c.iter().any(|v| v["title"] == "Test & Show - 03v2 (1080p)"));
    Ok(())
}

#[test]
fn catalog_does_not_guess_between_titles() {
    let mut f = subs();
    f.page(CATALOG,r#"<div class="all-shows-link"><a href="a/" title="Test">Test</a><a href="b/" title="Test">Test</a></div>"#);
    for name in ["Test", "Missing"] {
        assert!(
            browse(&mut f, Provider::SubsPlease, &request("anime", name))
                .unwrap_err()
                .to_string()
                .contains("unique exact")
        );
    }
}

#[test]
fn settings_merge_and_interactive_reset() -> Result<()> {
    let s: Settings = serde_json::from_value(json!({"resolution":"720","titles":{"test":{
        "title":"Old","url":SUB,"episodeOffset":12,"season":2,"filter":"saved","resolution":"480"
    }}}))?;
    let mut r = request("anime", "Test");
    assert_eq!(s.binding(&r).resolution, Some(480));
    r.options = Some(serde_json::from_value(
        json!({"query":"New","sourceUrl":null,"resolution":0}),
    )?);
    let b = s.binding(&r);
    assert_eq!(b.title.as_deref(), Some("New"));
    assert_eq!(b.filter.as_deref(), Some("saved"));
    assert_eq!(b.resolution, Some(0));
    assert!(b.season.is_none() && b.episode_offset.is_none() && b.url.is_none());
    Ok(())
}

#[test]
fn numbering_and_season_destinations() {
    let mut r = request("anime", "Test");
    let e = &mut r.episodes[0];
    e.season = 2;
    let mut b = Binding::default();
    assert_eq!(e.absolute(&b), None);
    e.absolute_episode = Some(19);
    assert_eq!(e.absolute(&b), Some(19));
    b.season = Some(1);
    assert_eq!(e.absolute(&b), None);
    b.season = Some(2);
    assert_eq!(e.absolute(&b), Some(2));
    b.episode_offset = Some(12);
    assert_eq!(e.absolute(&b), Some(14));
    r.scope = Scope::Season;
    assert_eq!(acquire::destination(&r), Path::new("library/Season 02"));
    r.episodes[0].season = 0;
    assert_eq!(acquire::destination(&r), Path::new("library/Specials"));
    r.season_directory = Some("flat".into());
    assert_eq!(acquire::destination(&r), Path::new("flat"));
}

#[test]
fn stale_selections_are_atomic_and_upcoming_episodes_never_auto_queue() -> Result<()> {
    let mut f = subs();
    let mut r = request("anime", "Test & Show");
    r.scope = Scope::Season;
    r.action = Some(Action::Acquire);
    r.selected_releases = Some(vec![]);
    assert!(r.validate(Provider::SubsPlease).is_err());
    r.selected_releases = Some(vec![magnet('a'), magnet('f')]);
    assert!(
        browse(&mut f, Provider::SubsPlease, &r)
            .unwrap_err()
            .to_string()
            .contains("no longer listed")
    );
    r.selected_releases = Some(vec![magnet('a'), magnet('b')]);
    let msg = execute(
        &mut f,
        Provider::SubsPlease,
        &r,
        &Settings::default(),
        |jobs, path, _| {
            assert_eq!(jobs, [magnet('a'), magnet('b')]);
            assert_eq!(path, Path::new("library/Season 01"));
            Ok("Queued.")
        },
    )?;
    assert!(!msg["message"].as_str().unwrap().contains("Not selected"));
    r.action = None;
    r.selected_releases = None;
    r.episodes.push(Episode {
        season: 1,
        episode: 3,
        absolute_episode: None,
        upcoming: true,
    });
    r.episodes.push(Episode {
        season: 1,
        episode: 4,
        absolute_episode: None,
        upcoming: false,
    });
    let reply = execute(
        &mut f,
        Provider::SubsPlease,
        &r,
        &Settings::default(),
        |jobs, _, _| {
            assert_eq!(jobs, [magnet('a')]);
            Ok("Queued.")
        },
    )?;
    let msg = reply["message"].as_str().unwrap();
    assert!(msg.contains("S01E04") && msg.contains("Skipped 1"));
    for e in &mut r.episodes {
        e.upcoming = true
    }
    assert!(
        r.validate(Provider::SubsPlease)
            .unwrap_err()
            .to_string()
            .contains("No aired")
    );
    Ok(())
}

const IMDB: &str = "https://v3.sg.media-imdb.com/suggestion/x/Breaking%20Bad.json";
const EZTV: &str = "https://eztvx.to/api/get-torrents?imdb_id=0903747&limit=100&page=1";
#[test]
fn wrong_show_is_rejected_even_with_matching_imdb_and_any_quality() -> Result<()> {
    let mut f = Fixtures::default();
    f.page(
        IMDB,
        json!({"d":[{"l":"Breaking Bad","id":"tt0903747","qid":"tvSeries","y":2008},
        {"l":"Breaking Bad","id":"tt0000012","qid":"tvSeries","y":1990},
        {"l":"Breaking Bad","id":"tt0000013","qid":"movie","y":2008}]}),
    );
    let mut r = request("show", "Breaking Bad");
    r.year = None;
    r.action = Some(Action::Search);
    let titles = browse(&mut f, Provider::Eztv, &r)?;
    assert_eq!(titles["choices"].as_array().unwrap().len(), 2);
    r.action = Some(Action::Releases);
    assert!(browse(&mut f, Provider::Eztv, &r).is_err());
    r.year = Some(2008);
    f.page(EZTV, json!({"imdb_id":"0001234","torrents":[]}));
    assert!(browse(&mut f, Provider::Eztv, &r).is_err());
    r.options = Some(serde_json::from_value(
        json!({"query":"Breaking Bad (2008)","resolution":0,"sourceUrl":titles["choices"][0]["id"]}),
    )?);
    r.provider_ids = Some(HashMap::from([("imdb".into(), "tt9999999".into())]));
    let names = [
        "Breaking Brad S01E02 Pilot",
        "Breaking.Bad.2008.S01E02.720p EZTV",
        "Breaking Bad S01E02E03",
        "Breaking.Bad.S01E02-03",
        "Breaking.Bad.S01E020",
        "Breaking Bad 2012 S01E02",
    ];
    let torrents = names
        .iter()
        .enumerate()
        .map(|(i, t)| json!({"title":t,"magnet_url":magnet((b'a'+i as u8)as char)}))
        .collect::<Vec<_>>();
    f.page(EZTV, json!({"imdb_id":"0903747","torrents":torrents}));
    let reply = browse(&mut f, Provider::Eztv, &r)?;
    let choices = reply["choices"].as_array().unwrap();
    assert_eq!(choices.len(), 4);
    assert_eq!(choices[0]["title"], "Breaking.Bad.2008.S01E02.720p");
    assert_eq!(choices[0]["matches"], true);
    assert!(choices[1..].iter().all(|v| v["matches"] == false));
    r.action = Some(Action::Acquire);
    r.selected_releases = Some(vec![magnet('a')]);
    assert!(
        browse(&mut f, Provider::Eztv, &r)
            .unwrap_err()
            .to_string()
            .contains("no longer listed")
    );
    Ok(())
}

fn feed(rows: &[(&str, char)]) -> String {
    let items=rows.iter().map(|(title,id)|format!(r#"<item><title>{title}</title><description><![CDATA[<a href="{}">Magnet</a>]]></description></item>"#,magnet(*id).replace('&',"&amp;"))).collect::<String>();
    format!("<rss><channel>{items}</channel></rss>")
}

#[test]
fn anime_movies_require_the_exact_title_and_year_for_both_providers() -> Result<()> {
    let mut f = subs();
    let rows = [
        ("Test Show (2024) [1080p]", 'a'),
        ("Test Show (2023) [1080p]", 'b'),
        ("Test Show Again (2024) [1080p]", 'c'),
        ("Test Show (2024) S01E02 [1080p]", 'd'),
        ("Test Show (2024) - 02 [1080p]", 'e'),
        ("Test Show (2024) 1x02 [1080p]", 'f'),
        ("Test Show (2024) - 02v2 [1080p]", '1'),
        ("Test Show (2024) - 02.5 [1080p]", '2'),
        ("Test Show - 2024 [1920x1080] [1080p]", '3'),
    ];
    f.page(
        "https://www.tokyotosho.info/rss.php?filter=1&terms=Test%20Show",
        feed(&rows),
    );
    let episodes = rows.map(|(title, id)| {
        (
            title,
            json!({"downloads":[{"res":1080,"magnet":magnet(id)}]}),
        )
    });
    f.page(API, json!({"episode":HashMap::from(episodes)}));
    for provider in [Provider::TokyoToshokan, Provider::SubsPlease] {
        let mut r: Request = serde_json::from_value(json!({
            "version":1, "scope":"movie", "contentType":"anime", "episodes":[],
            "name":"Test Show (2024)", "title":"Test Show", "year":2024,
            "targetDirectory":"library", "action":"releases"
        }))?;
        let reply = browse(&mut f, provider, &r)?;
        let choices = reply["choices"].as_array().unwrap();
        assert_eq!(choices.len(), 2, "{provider:?} {choices:?}");
        assert_eq!(choices[0]["id"], magnet('a'));
        assert_eq!(choices[1]["id"], magnet('3'));
        for choice in choices {
            assert_eq!(choice["episode"], "Movie");
            assert_eq!(choice["matches"], true);
        }
        r.action = Some(Action::Acquire);
        r.selected_releases = Some(vec![magnet('e')]);
        assert!(
            browse(&mut f, provider, &r)
                .unwrap_err()
                .to_string()
                .contains("no longer listed")
        );
        r.selected_releases = Some(vec![magnet('a')]);
        execute(
            &mut f,
            provider,
            &r,
            &Settings::default(),
            |jobs, dir, _| {
                assert_eq!(jobs, [magnet('a')]);
                assert_eq!(dir, Path::new("library"));
                Ok("Sent.")
            },
        )?;
    }
    Ok(())
}

#[test]
fn tokyo_rss_deduplication_filters_and_manual_packs() -> Result<()> {
    let mut r = request("anime", "Test & Show");
    let mut f = Fixtures::default();
    let url = "https://www.tokyotosho.info/rss.php?filter=1&terms=Test%20%26%20Show";
    let body = feed(&[
        ("[Group] Test &amp; Show - 02 (1080p) [ABCDEF12].mkv", 'a'),
        ("Test Show [Batch 01-12]", 'b'),
        ("Other [OVA]", 'c'),
        ("Test Show X 01 [1080p]", 'd'),
        ("Test Show - 03 [720p]", 'e'),
    ]);
    f.page(url, &body);
    f.page(&format!("{url}%2002"), body);
    let reply = browse(&mut f, Provider::TokyoToshokan, &r)?;
    let c = reply["choices"].as_array().unwrap();
    assert_eq!(c.len(), 3);
    assert_eq!(c[0]["id"], magnet('a'));
    assert_eq!(
        c[0]["suggestedFilter"],
        "[Group] Test & Show - <<episode_number>> (1080p) [<<checksum>>].mkv"
    );
    assert_eq!(c.iter().filter(|v| v["assignable"] == true).count(), 1);
    for (pattern, matches) in [
        (
            "[Group] Test & Show - <<fix:d:2>> (1080p) [<<checksum>>].mkv",
            true,
        ),
        ("[Other]<<tail>>", false),
        (
            "<<max:s:8>>Test & Show - <<max:d:2>> (1080p)<<tail>>.mkv<<max0:d:3>>",
            true,
        ),
    ] {
        r.options = Some(Binding {
            filter: Some(pattern.into()),
            ..Default::default()
        });
        let result = browse(&mut f, Provider::TokyoToshokan, &r)?;
        assert_eq!(result["choices"][0]["matches"], matches);
    }
    r.action = Some(Action::Acquire);
    r.selected_releases = Some(vec![magnet('b'), magnet('e')]);
    let result = execute(
        &mut f,
        Provider::TokyoToshokan,
        &r,
        &Settings::default(),
        |jobs, _, _| {
            assert_eq!(jobs.len(), 2);
            assert!(jobs.contains(&magnet('b')) && jobs.contains(&magnet('e')));
            Ok("Sent.")
        },
    )?;
    assert!(
        result["message"]
            .as_str()
            .unwrap()
            .contains("Not selected: S01E02")
    );
    Ok(())
}

#[test]
fn tokyo_romaji_and_empty_feeds() -> Result<()> {
    let mut f = Fixtures {
        anilist: json!({"data":{"Page":{"media":[{"title":{"english":"English!","romaji":"Romaji..."}}]}}}),
        ..Default::default()
    };
    for term in ["English%21", "English%21%2002", "Romaji%2002"] {
        f.page(
            &format!("https://www.tokyotosho.info/rss.php?filter=1&terms={term}"),
            "</channel>\n</rss>",
        );
    }
    f.page(
        "https://www.tokyotosho.info/rss.php?filter=1&terms=Romaji",
        feed(&[("Romaji - 02 [1080p]", 'a'), ("Romaji [OVA]", 'b')]),
    );
    let result = browse(
        &mut f,
        Provider::TokyoToshokan,
        &request("anime", "English!"),
    )?;
    assert_eq!(result["choices"][0]["matches"], true);
    assert_eq!(result["choices"][1]["assignable"], true);
    assert_eq!(result["choices"][1]["matches"], false);
    Ok(())
}

#[test]
fn rarbg_movie_year_pagination_and_magnet_revalidation() -> Result<()> {
    let mut f = Fixtures::default();
    let mut r = request("movie", "2001 A Space Odyssey");
    r.year = Some(1968);
    let base = "https://therarbg.com/get-posts/keywords:2001%20A%20Space%20Odyssey:category:Movies:category:TV/";
    f.page(base,r#"<table><tr class="list-entry odd"><td><a href="/a">2001.A.Space.Odyssey.1968.1080p</a></td></tr>
    <tr class="list-entry"><td><a href="/b">2001.A.Space.Odyssey.2024.1080p</a></td></tr></table><a href="?page=2">More</a>"#);
    f.page(&format!("{base}?page=2"),r#"<table><tr class="list-entry"><td><a href="/c">2001.A.Space.Odyssey.1968.720p</a></td></tr></table>"#);
    let reply = browse(&mut f, Provider::TheRARBG, &r)?;
    let c = reply["choices"].as_array().unwrap();
    assert_eq!(c.len(), 2);
    assert_eq!(c[0]["matches"], true);
    assert_eq!(c[1]["matches"], false);
    assert!(
        c[1]["detail"]
            .as_str()
            .unwrap()
            .contains("Different quality")
    );
    assert_eq!(f.visited.len(), 2);
    r.action = Some(Action::Acquire);
    r.selected_releases = Some(vec![
        "https://therarbg.com/a".into(),
        "https://therarbg.com/c".into(),
    ]);
    f.page(
        "https://therarbg.com/a",
        format!(
            r##"<button onclick="copy('{}','#copy_magnet')">copy</button>"##,
            magnet('a').replace('&', "&amp;")
        ),
    );
    f.page("https://therarbg.com/c", r#"<a href="magnet:?bad">bad</a>"#);
    assert!(browse(&mut f, Provider::TheRARBG, &r).is_err());
    f.page(
        "https://therarbg.com/c",
        format!(r#"<a href="{}">magnet</a>"#, magnet('a')),
    );
    execute(
        &mut f,
        Provider::TheRARBG,
        &r,
        &Settings::default(),
        |jobs, dir, _| {
            assert_eq!(jobs, [magnet('a')]);
            assert_eq!(dir, Path::new("library"));
            Ok("Sent.")
        },
    )?;
    Ok(())
}

#[test]
fn qbit_accepts_http_only_on_loopback() -> Result<()> {
    let settings: Settings = serde_json::from_value(
        json!({"downloader":"qbittorrent","qbittorrent":{"url":"http://remote.invalid:8080"}}),
    )?;
    let err = acquire::send(&[magnet('a')], Path::new("."), &settings).unwrap_err();
    assert!(err.to_string().contains("HTTPS"));
    Ok(())
}

#[test]
fn qbit_login_and_handoff_are_scoped_to_the_configured_web_ui() -> Result<()> {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
        time::Duration,
    };
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let origin = format!("http://{}", listener.local_addr()?);
    let settings: Settings = serde_json::from_value(json!({"downloader":"qbittorrent",
        "qbittorrent":{"url":format!("{origin}/web"),"username":"test","password":"test & spaces"}}))?;
    let server = thread::spawn(move || {
        for route in ["auth/login", "torrents/add"] {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), format!("POST /web/api/v2/{route} HTTP/1.1"));
            let mut headers = HashMap::new();
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line.trim().is_empty() {
                    break;
                }
                let (name, value) = line.split_once(':').unwrap();
                headers.insert(name.to_ascii_lowercase(), value.trim().to_string());
            }
            assert_eq!(headers["origin"], origin);
            assert_eq!(headers["referer"], format!("{origin}/web/"));
            let mut data = vec![0; headers["content-length"].parse().unwrap()];
            reader.read_exact(&mut data).unwrap();
            let mut query = Url::parse("http://localhost/").unwrap();
            query.set_query(Some(std::str::from_utf8(&data).unwrap()));
            let fields: HashMap<_, _> = query.query_pairs().into_owned().collect();
            if route == "auth/login" {
                assert_eq!(fields["username"], "test");
                assert_eq!(fields["password"], "test & spaces");
            } else {
                assert_eq!(headers["cookie"], "SID=sample");
                assert_eq!(fields["urls"], magnet('b'));
                assert_eq!(fields["savepath"], ".");
                assert_eq!(fields["autoTMM"], "false");
            }
            stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 3\r\nSet-Cookie: SID=sample; Path=/web\r\n\r\nOk.").unwrap();
        }
    });
    acquire::send(&[magnet('b')], Path::new("."), &settings)?;
    server.join().unwrap();
    Ok(())
}
