//! Establish title identity first. Only then apply the requested episode, filter and
//! quality. Alternative qualities and unnumbered packs remain available for manual picks.
use crate::{Binding, Provider, Request, Scope, Settings, providers::Release};
use anyhow::{Result, ensure};
use regex::Regex;
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

pub fn key(text: &str) -> String {
    text.nfd()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn filter(text: &str) -> Result<Regex> {
    let mut pattern = String::from("(?i)^");
    let mut pos = 0;
    for token in re!(r"<<.*?>>").find_iter(text) {
        pattern.push_str(&regex::escape(&text[pos..token.start()]));
        if let Some(c) = re!(r"^<<(fix|max|max0):(s|d):([0-9]+)>>$").captures(token.as_str()) {
            let n: usize = c[3].parse()?;
            ensure!(n <= 1000, "Filter counts must be at most 1000.");
            pattern.push_str(if &c[2] == "d" { r"\d" } else { "." });
            let min = match &c[1] {
                "fix" => "",
                "max" => "1,",
                _ => "0,",
            };
            pattern.push_str(&format!("{{{min}{n}}}"));
        } else {
            pattern.push_str(".*")
        }
        pos = token.end();
    }
    pattern.push_str(&regex::escape(&text[pos..]));
    pattern.push('$');
    Ok(Regex::new(&pattern)?)
}

fn suggested(title: &str) -> String {
    let s = re!(r"(?i)\[[a-f0-9]{8}\]").replace_all(title, "[<<checksum>>]");
    let s = re!(r"(?i)S\d{1,2}E\d{1,3}|\d{1,2}x\d{1,3}").replace_all(&s, "<<episode_number>>");
    re!(r"(?i) - \d{1,4}(?:v\d+)?(\s|\[|\(|$)")
        .replace_all(&s, " - <<episode_number>>$1")
        .into_owned()
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub id: String,
    pub title: String,
    pub matches: bool,
    pub assignable: bool,
    pub episode: Option<String>,
    pub resolution: i32,
    pub detail: String,
    pub suggested_filter: String,
}

pub struct Matcher<'a> {
    provider: Provider,
    request: &'a Request,
    binding: &'a Binding,
    keys: Vec<String>,
    typed: String,
    filter: Option<Regex>,
    pub quality: i32,
}

struct Identity {
    episode: Option<String>,
    assignable: bool,
}

impl<'a> Matcher<'a> {
    pub fn new(
        provider: Provider,
        r: &'a Request,
        b: &'a Binding,
        settings: &Settings,
        alt: Option<&str>,
    ) -> Result<Self> {
        let mut keys: Vec<_> = [
            Some(r.title.as_str()),
            r.original_title.as_deref(),
            b.title.as_deref(),
            alt,
        ]
        .into_iter()
        .flatten()
        .map(key)
        .filter(|s| !s.is_empty())
        .collect();
        // The IMDb picker appends the year to the provider's display title.
        if provider == Provider::Eztv
            && let Some(name) = &b.title
        {
            keys.push(key(&re!(r"\s+\(\d{4}\)$").replace(name, "")));
        }
        let typed = b.title.as_deref().map(key).unwrap_or_default();
        let quality = b.resolution.or(settings.resolution).unwrap_or(1080);
        let filter = b
            .filter
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(filter)
            .transpose()?;
        Ok(Self {
            provider,
            request: r,
            binding: b,
            keys,
            typed,
            filter,
            quality,
        })
    }

    fn movie(&self, title: &str) -> bool {
        let Some(year) = self.request.year else {
            return false;
        };
        re!(r"(?:19|20)[0-9]{2}").find_iter(title).any(|m| {
            let prefix = &title[..m.start()];
            let suffix = &title[m.end()..];
            !prefix.ends_with(|c: char| c.is_ascii_digit())
                && !suffix.starts_with(|c: char| c.is_ascii_digit())
                && m.as_str().parse() == Ok(year)
                && self.keys.contains(&key(prefix))
                // Only inspect the suffix. A dash can introduce the film's year,
                // and a full resolution such as 1920x1080 is not an episode code.
                && !re!(r"(?i)(?:^|[^a-z0-9])(?:S\d+E\d+|\d{1,2}x\d{1,3}(?:\D|$))").is_match(suffix)
                && !(self.request.content_type == "anime"
                    && re!(r"(?i)\s+-\s+[0-9]{1,4}(?:v[0-9]+)?(?:[^a-z0-9]|$)").is_match(suffix))
        })
    }

    fn exact_name(&self, prefix: &str) -> bool {
        if self.keys.contains(&key(prefix)) {
            return true;
        }
        if self.provider != Provider::Eztv {
            return false;
        }
        // A correct IMDb ID is insufficient. EZTV sometimes returns "Breaking Brad"
        // for "Breaking Bad". Allow just a year or a regional suffix on an exact title.
        let clean = prefix.trim_end_matches(|c: char| !c.is_alphanumeric());
        let Some(suffix) = re!(r"(?i)[\s._(\-]+(19\d\d|20\d\d|US|UK|AU|CA|NZ)$").captures(clean)
        else {
            return false;
        };
        if let Ok(year) = suffix[1].parse::<i32>()
            && self.request.year.is_some_and(|y| year != y)
        {
            return false;
        }
        self.keys
            .contains(&key(&clean[..suffix.get(0).unwrap().start()]))
    }

    fn absolute(&self, n: Option<i32>) -> Option<String> {
        let n = n?;
        self.request
            .aired()
            .find(|e| e.absolute(self.binding) == Some(n))
            .map(|e| e.label())
    }

    fn identify(&self, row: &Release, filtered: bool) -> Option<Identity> {
        let title = re!(r"^\s*(?:\[[^\]]+\]\s*)+").replace(&row.title, "");
        let mut id = Identity {
            episode: None,
            assignable: false,
        };
        if self.request.scope == Scope::Movie {
            id.episode = Some("Movie".into());
            return self.movie(&title).then_some(id);
        }
        if self.provider == Provider::SubsPlease {
            id.episode = self.absolute(row.episode);
            return Some(id);
        }
        let code=re!(r"(?i)(?:^|[^a-z0-9])(?:S([0-9]{1,2})E([0-9]{1,3})|([0-9]{1,2})x([0-9]{1,3}))(?:[^0-9]|$)").captures(&title);
        let absolute =
            re!(r"(?i)^(.+?)\s+-\s+([0-9]{1,4})(?:v[0-9]+)?(?:\s|\[|\(|$)").captures(&title);
        let prefix = if let Some(c) = code {
            let i = if c.get(1).is_some() { 1 } else { 3 };
            let season: i32 = c[i].parse().ok()?;
            let number: i32 = c[i + 1].parse().ok()?;
            let suffix = &title[c.get(i + 1)?.end()..];
            if !re!(r"(?i)^(?:E\d|[-+]\s*E?\d)").is_match(suffix) {
                id.episode = self
                    .request
                    .aired()
                    .find(|e| e.season == season && e.episode == number)
                    .map(|e| e.label());
            }
            &title[..c.get(0)?.start()]
        } else if self.request.content_type == "anime"
            && let Some(c) = absolute
        {
            id.episode = self.absolute(c[2].parse().ok());
            c.get(1)?.as_str()
        } else {
            let name = title.split(['[', '(']).next()?.trim();
            if re!(r"(?i)\s+[0-9]{1,4}(?:v\d+)?$").is_match(name) {
                return None;
            }
            let name = key(name);
            if !self.keys.iter().any(|k| name.starts_with(k)) {
                return None;
            }
            id.assignable = true;
            return Some(id);
        };
        if !self.exact_name(prefix) {
            if self.provider == Provider::Eztv
                || self.typed.is_empty()
                || !key(prefix).starts_with(&self.typed)
            {
                return None;
            }
            // A partial romaji search lists alternatives. Only an explicit filter
            // can make the longer name an automatic match.
            if !filtered {
                id.episode = None
            }
        }
        Some(id)
    }

    fn choice(&self, row: Release) -> Option<Choice> {
        let pass = self.filter.as_ref().is_none_or(|f| f.is_match(&row.title));
        let id = self.identify(&row, pass && self.filter.is_some())?;
        let resolution = row
            .quality
            .or_else(|| {
                re!(r"(?i)(?:^|[^0-9])(2160|1080|720|480)p?\b").captures(&row.title)?[1]
                    .parse()
                    .ok()
            })
            .unwrap_or_default();
        let right_quality = self.quality == 0 || self.quality == resolution;
        let matches = id.episode.is_some() && right_quality && pass;
        let mut detail = if let Some(ep) = &id.episode {
            if matches {
                format!("Requested: {ep}")
            } else if !right_quality && ep == "Movie" {
                format!("Different quality (selected {}p)", self.quality)
            } else if !right_quality {
                format!("{ep} in another quality (selected {}p)", self.quality)
            } else {
                format!("{ep}, left out by the release filter")
            }
        } else if id.assignable {
            let label = if re!(r"(?i)\b(?:OVA|OAD|ONA|Special|SP)\b").is_match(&row.title) {
                "Special"
            } else {
                "Season pack or batch"
            };
            format!("{label} with no episode number: tick it to download it")
        } else {
            "Not one of the missing episodes".to_owned()
        };
        if resolution > 0 {
            detail.push_str(&format!(" | {resolution}p"))
        }
        let (title, suggested_filter) = if self.provider == Provider::SubsPlease {
            (format!("{} ({resolution}p)", row.title), String::new())
        } else {
            let suggested = suggested(&row.title);
            (row.title, suggested)
        };
        Some(Choice {
            id: row.id,
            title,
            matches,
            assignable: id.assignable,
            episode: id.episode,
            resolution,
            detail,
            suggested_filter,
        })
    }

    pub fn choices(&self, rows: Vec<Release>) -> Vec<Choice> {
        let mut choices: Vec<_> = rows
            .into_iter()
            .filter(|r| !r.id.trim().is_empty())
            .filter_map(|r| self.choice(r))
            .collect();
        choices.sort_by_cached_key(|c| {
            (
                !c.matches,
                c.episode.is_none(),
                c.episode.clone(),
                c.title.to_lowercase(),
            )
        });
        choices
    }
}
