use anyhow::{Context, Result, bail, ensure};
use reqwest::{
    Url,
    blocking::{Client, Response},
    header::RETRY_AFTER,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::Read,
    thread,
    time::{Duration, Instant},
};

pub trait Pages {
    fn get(&mut self, url: &Url) -> Result<String>;
    fn anilist(&self, title: &str) -> Result<Value>;
}

pub struct Session {
    client: Client,
    limited: HashMap<String, Instant>,
}

pub fn read(response: Response, limit: u64) -> Result<String> {
    let mut text = String::new();
    response
        .take(limit + 1)
        .read_to_string(&mut text)
        .context("Could not read the response.")?;
    ensure!(
        text.len() as u64 <= limit,
        "Response exceeded the size limit."
    );
    Ok(text)
}

fn retry(status: u16, attempt: u64, after: Option<u64>) -> Result<Duration> {
    match status {
        429 if attempt < 5 => Ok(Duration::from_secs(
            (3 * attempt).max(after.unwrap_or(0).min(30)),
        )),
        429 => bail!("Provider rate limit reached (HTTP 429). Wait a minute and try again."),
        502..=504 | 520..=524 if attempt < 3 => Ok(Duration::from_secs(2 * attempt)),
        _ => bail!("Provider request failed (HTTP {status})."),
    }
}

fn check_page(text: &str) -> Result<()> {
    let lower = text.to_ascii_lowercase();
    ensure!(
        ![
            "cf-chl-",
            "just a moment...",
            "verify you are human",
            "document.cookie=\"tgok=",
            "<title>searching...</title>"
        ]
        .iter()
        .any(|marker| lower.contains(marker)),
        "The provider requires browser verification. Try another provider or configure a working mirror."
    );
    Ok(())
}

impl Session {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .https_only(true)
            .cookie_store(true)
            .timeout(Duration::from_secs(20))
            .user_agent("BlackPearl-Sparrow/1.0")
            .build()
            .context("Could not initialize the provider client.")?;
        Ok(Self {
            client,
            limited: HashMap::new(),
        })
    }
}

impl Pages for Session {
    fn get(&mut self, url: &Url) -> Result<String> {
        ensure!(url.scheme() == "https", "Provider URLs must use HTTPS.");
        let host = url.host_str().context("Missing provider host.")?;
        let mut attempt = 0;
        loop {
            if let Some(next) = self.limited.get(host) {
                thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            attempt += 1;
            let response = self.client.get(url.clone()).send().context(
                "Provider request failed. Check the connection and provider availability.",
            )?;
            let status = response.status();
            if status.as_u16() == 429 || self.limited.contains_key(host) {
                self.limited
                    .insert(host.to_owned(), Instant::now() + Duration::from_secs(3));
            }
            if status.is_success() {
                let text = read(response, 16 << 20)?;
                check_page(&text)?;
                return Ok(text);
            }
            let after = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok()?.parse().ok());
            thread::sleep(retry(status.as_u16(), attempt, after)?);
        }
    }

    fn anilist(&self, title: &str) -> Result<Value> {
        let body = json!({"query":"query($s:String){Page(perPage:8){media(search:$s,type:ANIME){title{romaji english} seasonYear}}}","variables":{"s":title}});
        let response = self
            .client
            .post("https://graphql.anilist.co")
            .timeout(Duration::from_secs(15))
            .json(&body)
            .send()?
            .error_for_status()?;
        Ok(serde_json::from_str(&read(response, 1 << 20)?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backoff_is_bounded() {
        assert_eq!(retry(429, 1, None).unwrap().as_secs(), 3);
        assert_eq!(retry(429, 2, Some(100)).unwrap().as_secs(), 30);
        assert!(retry(429, 5, None).is_err());
        assert_eq!(retry(523, 2, None).unwrap().as_secs(), 4);
        assert!(retry(502, 3, None).is_err());
        assert!(retry(404, 1, None).is_err());
    }
    #[test]
    fn verification_is_not_an_empty_catalog() {
        for page in [
            "<title>Searching...</title>",
            "document.cookie=\"tgok=1\"",
            "Just a moment...",
            "verify you are human",
        ] {
            assert!(check_page(page).is_err());
        }
        assert!(check_page("<table></table>").is_ok());
    }
}
