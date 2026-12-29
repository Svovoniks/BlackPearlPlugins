//! BlackPearl's stdin/stdout protocol. All four Sparrow providers use this binary.
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    io::{self, Read},
    path::PathBuf,
    process::ExitCode,
};

// Compile each constant pattern only once, including when matching large feeds.
macro_rules! re {
    ($pattern:literal) => {{
        static RE: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($pattern).unwrap());
        &*RE
    }};
}
mod acquire;
mod http;
mod matching;
mod providers;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
enum Provider {
    SubsPlease,
    #[serde(rename = "EZTV")]
    Eztv,
    TokyoToshokan,
    TheRARBG,
}

#[derive(Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Scope {
    Movie,
    Episode,
    Season,
}

#[derive(Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Action {
    Search,
    Releases,
    Acquire,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    version: u32,
    scope: Scope,
    content_type: String,
    title: String,
    original_title: Option<String>,
    name: String,
    year: Option<i32>,
    target_directory: PathBuf,
    season_directory: Option<PathBuf>,
    #[serde(default)]
    episodes: Vec<Episode>,
    provider_ids: Option<HashMap<String, String>>,
    action: Option<Action>,
    options: Option<Binding>,
    selected_releases: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Episode {
    season: i32,
    episode: i32,
    absolute_episode: Option<i32>,
    #[serde(default)]
    upcoming: bool,
}
impl Episode {
    fn label(&self) -> String {
        format!("S{:02}E{:02}", self.season, self.episode)
    }
    fn absolute(&self, b: &Binding) -> Option<i32> {
        if let Some(offset) = b.episode_offset {
            return self.episode.checked_add(offset);
        }
        if let Some(season) = b.season {
            return (self.season == season).then_some(self.episode);
        }
        self.absolute_episode
            .or_else(|| (self.season == 1).then_some(self.episode))
    }
}

// Older settings store some numeric choices as strings.
fn number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<i32>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Int(i32),
        Text(String),
    }
    Option::<Number>::deserialize(d)?
        .map(|v| match v {
            Number::Int(n) => Ok(n),
            Number::Text(s) => s.trim().parse().map_err(serde::de::Error::custom),
        })
        .transpose()
}

#[derive(Default, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Binding {
    #[serde(alias = "query")]
    title: Option<String>,
    #[serde(alias = "sourceUrl")]
    url: Option<String>,
    #[serde(deserialize_with = "number")]
    resolution: Option<i32>,
    filter: Option<String>,
    #[serde(deserialize_with = "number")]
    episode_offset: Option<i32>,
    #[serde(alias = "providerSeason", deserialize_with = "number")]
    season: Option<i32>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    downloader: Option<String>,
    qbittorrent: acquire::Qbit,
    #[serde(deserialize_with = "number")]
    resolution: Option<i32>,
    #[serde(deserialize_with = "number")]
    max_pages: Option<i32>,
    #[serde(deserialize_with = "number")]
    limit: Option<i32>,
    base_url: Option<String>,
    titles: HashMap<String, Binding>,
}
impl Settings {
    fn load() -> Result<Self> {
        let dir = ["BLACKPEARL_PLUGIN_DIR", "WATCHROOM_PLUGIN_DIR"]
            .into_iter()
            .filter_map(env::var_os)
            .find(|p| !p.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| ".".into());
        match fs::read_to_string(dir.join("settings.json")) {
            Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| {
                anyhow::anyhow!("Invalid settings.json. Check this provider’s settings.")
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).context("Could not read settings.json."),
        }
    }
    fn binding(&self, r: &Request) -> Binding {
        let mut b = self
            .titles
            .get(&r.title)
            .or_else(|| {
                self.titles
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(&r.title))
                    .map(|(_, v)| v)
            })
            .cloned()
            .unwrap_or_default();
        if let Some(o) = &r.options {
            b.title = o.title.clone().or(b.title);
            b.resolution = o.resolution.or(b.resolution);
            b.filter = o.filter.clone().or(b.filter);
            b.url = o
                .url
                .clone()
                .filter(|url| !url.trim().is_empty() && r.action != Some(Action::Search));
            // Clearing a picker control must also clear any previous numbering override.
            b.episode_offset = o.episode_offset;
            b.season = o.season;
        }
        b
    }
}

impl Request {
    fn aired(&self) -> impl Iterator<Item = &Episode> {
        self.episodes.iter().filter(|e| !e.upcoming)
    }
    fn validate(&self, provider: Provider) -> Result<()> {
        ensure!(
            self.version == 1,
            "Unsupported acquisition protocol version."
        );
        let supported = match (provider, self.content_type.as_str()) {
            // BlackPearl uses "anime" for both films and series.
            (Provider::SubsPlease | Provider::TokyoToshokan, "anime") => true,
            (Provider::Eztv | Provider::TheRARBG, "show") => self.scope != Scope::Movie,
            (Provider::TheRARBG, "movie") => self.scope == Scope::Movie,
            _ => false,
        };
        ensure!(
            supported && !self.title.trim().is_empty(),
            "Unsupported content type or missing title."
        );
        if matches!(self.action, None | Some(Action::Acquire)) {
            ensure!(
                !self.target_directory.as_os_str().is_empty(),
                "Missing download destination."
            );
            ensure!(
                self.scope == Scope::Movie || self.aired().next().is_some(),
                "No aired missing episodes to acquire. Try again after the air date."
            );
            if self.action.is_some() || self.selected_releases.is_some() {
                ensure!(
                    self.selected_releases
                        .as_ref()
                        .is_some_and(|v| !v.is_empty() && v.iter().all(|s| !s.trim().is_empty())),
                    "Select at least one release before downloading."
                );
            }
        }
        Ok(())
    }
}

fn run() -> Result<Value> {
    let mut args = env::args().skip(1);
    ensure!(
        matches!(args.next().as_deref(), Some("--provider" | "-Provider")),
        "Expected --provider."
    );
    let provider = serde_json::from_value(Value::String(args.next().context("Missing provider.")?))
        .context("Unknown provider.")?;
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let r: Request = serde_json::from_str(input.trim_start_matches('\u{feff}'))
        .context("Invalid acquisition request.")?;
    let settings = Settings::load()?;
    let mut session = http::Session::new()?;
    execute(&mut session, provider, &r, &settings, acquire::send)
}

fn execute(
    session: &mut impl http::Pages,
    provider: Provider,
    r: &Request,
    settings: &Settings,
    send: impl FnOnce(&[String], &std::path::Path, &Settings) -> Result<&'static str>,
) -> Result<Value> {
    r.validate(provider)?;
    let binding = settings.binding(r);
    let query = binding.title.as_deref().unwrap_or(&r.title).trim();
    if matching::key(query).is_empty() {
        bail!("Enter a title to search for.")
    }
    let mut source = providers::Source::new(session, provider, r, settings, &binding, query)?;
    if r.action == Some(Action::Search) && matches!(provider, Provider::SubsPlease | Provider::Eztv)
    {
        let choices = source.search()?;
        return Ok(
            json!({"success":true,"stage":"shows","message":format!("Choose a title ({} found).",choices.len()),"choices":choices}),
        );
    }
    let rows = source.releases()?;
    let matcher = matching::Matcher::new(
        provider,
        r,
        &binding,
        settings,
        source.alternative.as_deref(),
    )?;
    let choices = matcher.choices(rows);
    if matches!(r.action, Some(Action::Search | Action::Releases)) {
        let count = choices.iter().filter(|c| c.matches).count();
        let message = if choices.is_empty() {
            format!(
                "No releases found for {}. Try another search title or provider.",
                r.name
            )
        } else {
            format!("Select releases to download ({count} match).")
        };
        return Ok(json!({"success":true,"stage":"releases","message":message,"choices":choices}));
    }
    let plan = acquire::select(r, &choices, matcher.quality)?;
    let magnets = acquire::magnets(&mut source, &plan)?;
    let message = send(&magnets, &acquire::destination(r), settings)?;
    Ok(json!({"success":true,"message":plan.summary(r,magnets.len(),message)}))
}

fn main() -> ExitCode {
    match run() {
        Ok(reply) => {
            println!("{reply}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            // Errors from HTTP requests may contain URLs or private downloader configuration.
            println!("{}", json!({"success":false,"message":e.to_string()}));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
