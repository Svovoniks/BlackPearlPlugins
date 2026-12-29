use crate::{Binding, Provider, Request, Settings, http::Pages, matching::key};
use anyhow::{Context, Result, bail, ensure};
use reqwest::Url;
use scraper::{Html, Selector};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

mod eztv;
mod subsplease;
mod therarbg;
mod tokyo;

#[derive(Serialize)]
pub struct Show {
    id: String,
    title: String,
    detail: &'static str,
    matches: bool,
    #[serde(skip)]
    name: String,
    #[serde(skip)]
    year: Option<i32>,
}

pub struct Release {
    pub title: String,
    pub id: String,
    // SubsPlease supplies explicit quality and episode fields.
    pub quality: Option<i32>,
    pub episode: Option<i32>,
}

impl Release {
    fn new(title: String, id: String) -> Self {
        Self {
            title,
            id,
            quality: None,
            episode: None,
        }
    }
}

pub struct Source<'a, T> {
    session: &'a mut T,
    provider: Provider,
    request: &'a Request,
    binding: &'a Binding,
    query: &'a str,
    base: Url,
    limit: usize,
    max_pages: usize,
    pub alternative: Option<String>,
}

fn encode(s: &str) -> String {
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
    const ESCAPE: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    utf8_percent_encode(s, ESCAPE).to_string()
}

fn https(s: &str) -> Result<Url> {
    let url = Url::parse(s).context("Invalid provider URL.")?;
    ensure!(
        url.scheme() == "https" && url.host_str().is_some(),
        "Provider URLs must use HTTPS."
    );
    Ok(url)
}

fn string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn selector(s: &str) -> Selector {
    Selector::parse(s).expect("constant selector")
}

fn magnet_link(html: &Html) -> Option<String> {
    html.select(&selector("a[href]"))
        .filter_map(|a| a.attr("href"))
        .find(|v| v.starts_with("magnet:?"))
        .map(str::to_owned)
}

impl<'a, T: Pages> Source<'a, T> {
    pub fn new(
        session: &'a mut T,
        provider: Provider,
        request: &'a Request,
        settings: &Settings,
        binding: &'a Binding,
        query: &'a str,
    ) -> Result<Self> {
        let default = match provider {
            Provider::SubsPlease => "https://subsplease.org/",
            Provider::Eztv => "https://eztvx.to/",
            Provider::TokyoToshokan => "https://www.tokyotosho.info/",
            Provider::TheRARBG => "https://therarbg.com/",
        };
        let base = https(
            settings
                .base_url
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(default),
        )?;
        Ok(Self {
            session,
            provider,
            request,
            binding,
            query,
            base,
            limit: settings.limit.unwrap_or(200).clamp(1, 1000) as usize,
            max_pages: settings.max_pages.unwrap_or(10).clamp(1, 20) as usize,
            alternative: None,
        })
    }

    fn catalog(&mut self) -> Result<Vec<Show>> {
        match self.provider {
            Provider::SubsPlease => self.subs_catalog(),
            Provider::Eztv => self.imdb_search(self.query),
            _ => bail!("This provider searches releases directly."),
        }
    }

    pub fn search(&mut self) -> Result<Vec<Show>> {
        let mut entries = self.catalog()?;
        if self.provider == Provider::SubsPlease {
            let needle = key(self.query);
            entries.retain(|s| key(&s.name).contains(&needle));
            entries.sort_by_cached_key(|s| (key(&s.name) != needle, s.name.to_lowercase()));
        }
        entries.truncate(100);
        Ok(entries)
    }

    pub fn releases(&mut self) -> Result<Vec<Release>> {
        match self.provider {
            Provider::SubsPlease => self.subs_releases(),
            Provider::Eztv => self.eztv(),
            Provider::TokyoToshokan => self.tokyo(),
            Provider::TheRARBG => self.rarbg(),
        }
    }
    pub fn magnet(&mut self, id: &str) -> Result<String> {
        if self.provider == Provider::TheRARBG {
            self.detail(id)
        } else {
            Ok(id.to_owned())
        }
    }
}
