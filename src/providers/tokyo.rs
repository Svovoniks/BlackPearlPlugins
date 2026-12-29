use super::*;

impl<T: Pages> Source<'_, T> {
    fn romaji(&self) -> Option<String> {
        let data = self.session.anilist(&self.request.title).ok()?;
        let names: Vec<_> = std::iter::once(&self.request.title)
            .chain(&self.request.original_title)
            .map(|s| key(s))
            .collect();
        let mut found: Vec<_> = data["data"]["Page"]["media"]
            .as_array()?
            .iter()
            .filter(|m| {
                ["romaji", "english"].iter().any(|name| {
                    m["title"][name]
                        .as_str()
                        .is_some_and(|s| names.contains(&key(s)))
                })
            })
            .collect();
        if found.len() > 1
            && let Some(year) = self.request.year
        {
            found.retain(|m| m["seasonYear"] == year);
        }
        if found.len() != 1 {
            return None;
        }
        let alt = found[0]["title"]["romaji"].as_str()?;
        (!alt.is_empty() && !names.contains(&key(alt))).then(|| alt.to_owned())
    }
    fn feeds(&mut self) -> Result<Vec<Url>> {
        let mut query = self.query.to_owned();
        if let Some(url) = &self.binding.url {
            let url = https(url)?;
            if url.path().ends_with("/rss.php") {
                return Ok(vec![url]);
            }
            query = url
                .query_pairs()
                .find(|(k, _)| k == "terms")
                .context("TokyoToshokan needs a search or RSS address.")?
                .1
                .into_owned();
        }
        self.alternative = self.romaji();
        let mut names = vec![query];
        if let Some(name) = &self.alternative {
            let term = re!(r"[^\p{L}\p{N}]+")
                .replace_all(name, " ")
                .trim()
                .to_owned();
            if !term.is_empty() && !names.contains(&term) {
                names.push(term)
            }
        }
        let mut terms = names.clone();
        let max = terms.len() + 12;
        for episode in self.request.aired() {
            for name in &names {
                if let Some(n) = episode.absolute(self.binding) {
                    terms.push(format!("{name} {n:02}"))
                }
                if episode.season > 1 {
                    terms.push(format!("{name} {}", episode.label()))
                }
            }
            if terms.len() >= max {
                break;
            }
        }
        terms
            .into_iter()
            .take(max)
            .map(|q| {
                Ok(self
                    .base
                    .join(&format!("rss.php?filter=1&terms={}", encode(&q)))?)
            })
            .collect()
    }

    pub(super) fn tokyo(&mut self) -> Result<Vec<Release>> {
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        for url in self.feeds()? {
            let text = self.session.get(&url)?;
            // An empty TokyoToshokan feed sometimes contains only the closing tags.
            if text.split_whitespace().collect::<String>() == "</channel></rss>" {
                continue;
            }
            let xml = roxmltree::Document::parse(&text).context("Invalid TokyoToshokan feed.")?;
            ensure!(
                xml.root_element().has_tag_name("rss"),
                "TokyoToshokan did not return RSS."
            );
            for item in xml.descendants().filter(|node| node.has_tag_name("item")) {
                let field = |tag: &str| {
                    item.children()
                        .find(|n| n.has_tag_name(tag))
                        .and_then(|n| n.text())
                };
                let (Some(title), Some(desc)) = (field("title"), field("description")) else {
                    continue;
                };
                if let Some(magnet) = magnet_link(&Html::parse_fragment(desc))
                    && seen.insert(magnet.clone())
                {
                    rows.push(Release::new(title.trim().to_owned(), magnet));
                }
            }
        }
        Ok(rows)
    }
}
