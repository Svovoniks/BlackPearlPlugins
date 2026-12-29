use super::*;

impl<T: Pages> Source<'_, T> {
    pub(super) fn subs_catalog(&mut self) -> Result<Vec<Show>> {
        let root = self.base.join("shows/")?;
        let page = Html::parse_document(&self.session.get(&root)?);
        let mut shows = Vec::new();
        for link in page.select(&selector(".all-shows-link a[title][href]")) {
            let name = link.attr("title").unwrap().trim().to_owned();
            let id = root.join(link.attr("href").unwrap())?;
            if !name.is_empty() && id.scheme() == "https" {
                shows.push(Show {
                    id: id.into(),
                    title: name.clone(),
                    name,
                    year: None,
                    detail: "SubsPlease",
                    matches: true,
                });
            }
        }
        ensure!(
            !shows.is_empty(),
            "Could not read the SubsPlease catalog. The provider page may have changed."
        );
        Ok(shows)
    }

    pub(super) fn subs_releases(&mut self) -> Result<Vec<Release>> {
        let url = if let Some(url) = &self.binding.url {
            https(url)?
        } else {
            let mut names = vec![key(self.query)];
            if let Some(name) = &self.request.original_title {
                names.push(key(name))
            }
            let ids: HashSet<_> = self
                .subs_catalog()?
                .into_iter()
                .filter(|s| names.contains(&key(&s.name)))
                .map(|s| s.id)
                .collect();
            ensure!(
                ids.len() == 1,
                "No unique exact title in the provider catalog. Choose a show or set a title binding."
            );
            https(ids.iter().next().unwrap())?
        };
        let page = self.session.get(&url)?;
        let sid = re!(r#"(?i)\bsid\s*=\s*['"]([0-9]+)['"]"#)
            .captures(&page)
            .context("SubsPlease show ID is missing. The provider page may have changed.")?;
        let api = self
            .base
            .join(&format!("api/?f=show&tz=UTC&sid={}", &sid[1]))?;
        let data: Value = serde_json::from_str(&self.session.get(&api)?)
            .context("Invalid SubsPlease response.")?;
        let mut rows = vec![];
        for (title, episode) in data["episode"]
            .as_object()
            .context("SubsPlease returned no episode data.")?
        {
            // Preserve fractional specials in the picker. Never round them into a normal episode.
            let number = re!(r"(?i)(?:^|\s+-\s+)([0-9]+)(?:v[0-9]+)?(?:\s*\([^)]*\))?$")
                .captures(title)
                .and_then(|c| c[1].parse().ok());
            let title = if re!(r"(?i)^[0-9]+(?:\.[0-9]+)?(?:v[0-9]+)?$").is_match(title) {
                format!("{} - {title}", self.query)
            } else {
                title.clone()
            };
            for d in episode["downloads"].as_array().into_iter().flatten() {
                let Some(id) = d["magnet"].as_str().filter(|s| !s.is_empty()) else {
                    continue;
                };
                let quality = string(&d["res"]).trim_end_matches(['p', 'P']).parse().ok();
                rows.push(Release {
                    title: title.clone(),
                    id: id.to_owned(),
                    episode: number,
                    quality,
                });
            }
        }
        Ok(rows)
    }
}
