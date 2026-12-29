use super::*;

impl<T: Pages> Source<'_, T> {
    pub(super) fn rarbg(&mut self) -> Result<Vec<Release>> {
        let search = match &self.binding.url {
            Some(s) => https(s)?,
            None => self.base.join(&format!(
                "get-posts/keywords:{}:category:Movies:category:TV/",
                encode(self.query)
            ))?,
        };
        let mut rows = vec![];
        let mut seen = HashSet::new();
        let links = selector("a[href]");
        for page in 1..=self.max_pages {
            let mut url = search.clone();
            if page > 1 {
                url.query_pairs_mut().append_pair("page", &page.to_string());
            }
            let text = self.session.get(&url)?;
            let html = Html::parse_document(&text);
            let before = rows.len();
            for row in html.select(&selector("tr.list-entry")) {
                for link in row.select(&links) {
                    let title = link.text().collect::<String>().trim().to_owned();
                    let href = link.attr("href").unwrap();
                    if title.is_empty() || href.is_empty() || href.starts_with("magnet:") {
                        continue;
                    }
                    let id = url.join(href)?;
                    if id.scheme() == "https" && seen.insert(id.clone()) {
                        rows.push(Release::new(title, id.into()));
                        if rows.len() >= self.limit {
                            return Ok(rows);
                        }
                    }
                    break;
                }
            }
            if rows.len() == before || !re!(r"(?:[?&]|&amp;)page=\d+").is_match(&text) {
                break;
            }
        }
        Ok(rows)
    }

    pub(super) fn detail(&mut self, id: &str) -> Result<String> {
        let text = self.session.get(&https(id)?)?;
        if let Some(magnet) = magnet_link(&Html::parse_document(&text)) {
            return Ok(magnet);
        }
        let captures = re!(r##"(?i)copy\(['"](magnet:[^'"]+)['"]\s*,\s*['"]#copy_magnet['"]\)"##)
            .captures(&text)
            .context("TheRARBG release page contains no magnet link.")?;
        Ok(html_escape::decode_html_entities(&captures[1]).into_owned())
    }
}
