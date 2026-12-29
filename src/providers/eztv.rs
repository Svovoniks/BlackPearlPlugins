use super::*;

fn imdb_number(s: &str) -> Option<String> {
    re!(r"(?i)(?:^|\btt|/title/tt)([0-9]{5,})\b")
        .captures(s)
        .map(|c| c[1].to_owned())
}

impl<T: Pages> Source<'_, T> {
    pub(super) fn imdb_search(&mut self, query: &str) -> Result<Vec<Show>> {
        let url = https(&format!(
            "https://v3.sg.media-imdb.com/suggestion/x/{}.json",
            encode(query)
        ))?;
        let data: Value =
            serde_json::from_str(&self.session.get(&url)?).context("Invalid IMDb response.")?;
        let mut entries = Vec::new();
        for entry in data["d"].as_array().into_iter().flatten() {
            let id = string(&entry["id"]);
            if !re!(r"^tt[0-9]+$").is_match(&id)
                || !matches!(entry["qid"].as_str(), Some("tvSeries" | "tvMiniSeries"))
            {
                continue;
            }
            let name = string(&entry["l"]);
            if name.is_empty() {
                continue;
            }
            let year = string(&entry["y"]).parse().ok();
            let title = year.map_or_else(|| name.clone(), |y| format!("{name} ({y})"));
            entries.push(Show {
                id: format!("https://www.imdb.com/title/{id}/"),
                title,
                name,
                year,
                detail: "EZTV via IMDb",
                matches: true,
            });
        }
        Ok(entries)
    }

    fn imdb(&mut self) -> Result<String> {
        let known = self
            .request
            .provider_ids
            .as_ref()
            .and_then(|ids| ids.get("imdb"));
        for id in self.binding.url.iter().chain(known) {
            if let Some(n) = imdb_number(id) {
                return Ok(n);
            }
        }
        for query in std::iter::once(self.query).chain(self.request.original_title.as_deref()) {
            let needle = key(query);
            let mut found = self.imdb_search(query)?;
            found.retain(|s| key(&s.name) == needle);
            if self.request.year.is_some() && found.len() > 1 {
                found.retain(|s| s.year == self.request.year);
            }
            if found.len() == 1
                && let Some(id) = imdb_number(&found[0].id)
            {
                return Ok(id);
            }
        }
        bail!("Could not find a unique IMDb ID. Choose a title or set its IMDb URL in settings.")
    }

    pub(super) fn eztv(&mut self) -> Result<Vec<Release>> {
        let imdb = self.imdb()?;
        let mut rows = Vec::new();
        for page in 1..=20 {
            let url = self.base.join(&format!(
                "api/get-torrents?imdb_id={imdb}&limit=100&page={page}"
            ))?;
            let data: Value =
                serde_json::from_str(&self.session.get(&url)?).context("Invalid EZTV response.")?;
            ensure!(
                string(&data["imdb_id"]) == imdb,
                "EZTV did not return results for this show."
            );
            let Some(torrents) = data["torrents"].as_array() else {
                ensure!(
                    string(&data["torrents_count"]) == "0",
                    "EZTV returned an invalid release list."
                );
                break;
            };
            for torrent in torrents {
                if let (Some(title), Some(id)) =
                    (torrent["title"].as_str(), torrent["magnet_url"].as_str())
                {
                    rows.push(Release::new(
                        title.trim_end_matches(" EZTV").trim().to_owned(),
                        id.to_owned(),
                    ));
                }
            }
            if torrents.len() < 100 {
                break;
            }
        }
        Ok(rows)
    }
}
