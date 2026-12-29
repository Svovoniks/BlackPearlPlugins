# BlackPearlPlugins

Acquisition plugins for [BlackPearl](https://github.com/Svovoniks/BlackPearl). They
follow BlackPearl's [plugin protocol](https://github.com/Svovoniks/BlackPearl/blob/master/PLUGINS.md)
and use its interactive picker, so they need a BlackPearl release that includes
the acquisition picker.

## Sparrow acquisition providers

BlackPearl supports all four providers from [Sparrow](https://github.com/Svovoniks/sparrow).

| Plugin | Content | Source behavior |
| --- | --- | --- |
| SubsPlease | Anime | Show catalog, show ID, episode API and resolution selection |
| EZTV | Shows | JSON API by IMDb ID (from BlackPearl, or an IMDb title lookup) |
| TokyoToshokan | Anime | Anime RSS search for the title, its AniList romaji title and each missing episode |
| TheRARBG | Shows, movies | Encoded search, paginated releases and detail-page magnets |

All four plugins use the same native Rust executable on Linux x64 and Windows
x64. BlackPearl installs it with the first provider. No PowerShell or Rust
installation is needed. Existing provider IDs, saved choices, settings files
and the JSON request protocol are unchanged.

## Choose options in BlackPearl

**Acquire** now opens a native picker for these providers. It searches straight
away (or opens the provider page saved for the title), picks the provider title
that is this show or film, preferring one with its year, and ticks the best
release of each missing episode. Review the selections before choosing **Download**.
You can adjust the search and selections at any time.

1. Choose another provider, or edit the search title and choose **Search**.
2. For SubsPlease or EZTV, click a provider title to list its releases. When no
   title clearly matches, the picker leaves the titles for you to choose from.
   TokyoToshokan and TheRARBG show release results directly.
3. Use the options beside the list to choose a quality, set a provider page, build
   a filter from a selected release, or adjust anime numbering. The release list
   reloads on its own when an option changes.
4. Click releases to tick them, or use **Select best matches** to tick the best
   release of each requested episode. Those releases appear first. Any listed
   release can be ticked and downloaded, including several versions of an episode,
   another quality or an episode that wasn't requested. The picker warns about
   those ticks but doesn't stop them.
5. Choose **Download**. Browsing and option changes never download.

Release lists exclude unrelated titles and, for movies, different release years.
Matching releases appear first, ordered by how many distinct search words their
titles contain. For example, searching `Hazbin Hotel megusta` puts MeGusta releases
above other groups of the requested episodes and quality. Partial words also
help rank results. Capitalization and punctuation do not matter. Ranking does not
change which releases are eligible to download. Other qualities of the same title remain visible
so you can change the quality setting. Their rows explain the difference. If the
provider only returns other titles, the picker reports no releases found.

**Remember choices for this title** saves the selected provider, title, source URL,
quality, filter and numbering for that title and season in BlackPearl's profile.
It does not save a download selection: every run asks you to confirm releases.
BlackPearl already knows the missing episodes from your library, so you do not
need to tell it the last episode you have.

Use **Settings** in the picker or beside a plugin under **Settings > Plugins** to choose a downloader, default quality, Web UI credentials or mirror.
These settings update the plugin's local configuration while preserving existing
title bindings. Existing command-only plugins still work as before.

## Install

In **Settings > Plugins > Available**, choose one provider or **Install
all**. For an existing installation, use **Reload** and **Update** on the
Sparrow card. Updating keeps each provider's settings. Uninstalling a plugin
removes its settings. An old copy of `acquire.ps1` can remain after an update.
None of the four manifests invokes it.

To test a local build, set `BLACKPEARL_PLUGIN_CATALOG` to this checkout or
its catalog ZIP before launching BlackPearl. For manual installation, copy the
five folders under `plugins` into **Open plugins folder** and choose **Reload**.
Keep both binaries together, and preserve the execute bit on Linux. The optional
`install.ps1 -Destination <folder>` helper still works for existing scripts.

The four providers share `sparrow-runtime`, so updating any of them updates it for
all four. Each `plugin.json` says `"group": "Sparrow"`, and BlackPearl's
**Settings > Plugins** shows them together in one Sparrow card with a single
**Update**. A new plugin that uses `sparrow-runtime` must name the same group.

## Downloads

By default, the plugin sends magnet links to the registered client through
`xdg-open` on Linux or the Windows shell. Linux needs `xdg-utils` and a
registered magnet handler for this option. **Choose the library destination in that client's dialog.** Magnet URI
handlers do not provide a standard way to set the download folder.

For automatic destinations, enable qBittorrent's Web UI and set **Download with**
to **qbittorrent** in the provider's in-app Settings. You can also create
`settings.json` inside each provider's folder. The example below uses a local Web UI.

```json
{
  "downloader": "qbittorrent",
  "resolution": 1080,
  "qbittorrent": {
    "url": "http://localhost:8080",
    "username": "your-web-ui-user",
    "password": "your-web-ui-password"
  }
}
```

Keep these credentials local and out of version control. qBittorrent must
have access to the same destination paths as BlackPearl. Remote Web UIs require
HTTPS. The plugin sends each torrent's `savepath` and disables automatic torrent
management for it. Season requests use `seasonDirectory` when supplied, otherwise
`Season NN` (or `Specials`) beneath the requested show directory. Upcoming episodes
are skipped. Unmatched aired episodes are listed in the result. A season with
some matching episodes queues those releases and reports the remainder. Repeating
Acquire hands the same hashes to the client, which manages duplicate torrents.

## Title, quality and numbering settings

The default resolution is exactly 1080p. Set `resolution` to 720, 480, 2160 or
`0` to accept any resolution. If multiple releases qualify, the first by title
and URL is selected. A title binding can override the resolution and restrict a
release group with a Sparrow filter. No fuzzy title match or season pack is
downloaded automatically.

Catalog providers require one exact title after punctuation/case normalization,
using the BlackPearl title or original title. Set a provider-specific title or
show page URL when names differ or catalog matches are ambiguous. A binding can also override the default resolution.

```json
{
  "titles": {
    "The title in BlackPearl": {
      "title": "Provider title",
      "url": "https://subsplease.org/shows/provider-title/",
      "season": 2,
      "resolution": 720
    }
  }
}
```

`url` is optional and must be a show page for SubsPlease, an IMDb title page
(`https://www.imdb.com/title/tt…/`) for EZTV, an `rss.php` or search page for
TokyoToshokan, or a search page for TheRARBG. Omit `season` for ordinary season-and-episode releases.
Anime releases numbered without a season use the request's `absoluteEpisode`
when present, otherwise episode numbers for season 1 only. For a separate
season-2 listing numbered from 1, set `season: 2`. For a continuous listing with
season 2 episode 1 numbered 13, use `episodeOffset: 12` instead. A binding applies
to this BlackPearl title. Keep its URL/title and numbering consistent. Specials
without explicit season codes need an explicit numbering binding.

Releases of the title without an episode number, such as season packs, batches and
OVAs, are listed but never ticked or matched automatically. Tick any of them, alone
or together with episode releases, to download them to the request's folder. A shortened anime search can list longer titles.
A release filter can match one of those titles explicitly. EZTV also checks
the release name against the requested and selected titles because a provider
can return unrelated releases under the correct IMDb ID.

`filter` supports Sparrow's literal templates including `<<variable>>`, `<<fix:d:2>>`,
`<<max:s:8>>` and `<<max0:d:3>>`. Its `<<episode_number>>` placeholder works for
EZTV too. SubsPlease uses resolution and episode API fields instead of filenames,
so leave `filter` unset there. These plugins deliberately avoid Sparrow's closest
title guess and DHT filename lookup. Ambiguous or absent matches return a useful
failure. Movie matches require an exact title prefix and the requested year.

Optional `baseUrl` selects an HTTPS mirror. `limit` (default 200, maximum 1000)
and `maxPages` (default 10, maximum 20) bound TheRARBG searches. SubsPlease lists every available episode quality.
EZTV reads up to 2000 releases of the show. TokyoToshokan's feed returns about
150 per search, plus up to 12 per-episode searches. EZTV's show list and
TokyoToshokan's search page are blocked by Cloudflare, so those are not used. Each provider
request times out after 20 seconds and Cloudflare 52x and gateway errors are
retried twice. BlackPearl stops the overall run after five
minutes. Blocking, missing pages and changed site layouts report failure. The
plugins do not bypass challenges. Live source availability is independent of
the offline parser tests.

`plugins/sparrow-runtime/settings.example.json` shows available fields. Copy only the
fields you need into a provider's `settings.json`.

## Building and testing

Run the offline suite on Linux or Windows with stable Rust.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Tests use provider fixtures and a loopback qBittorrent stand-in. They also
launch each manifest command and the source build with UTF-8 JSON. No torrent
client or provider account is needed.

BlackPearl fetches the repository's source ZIP directly, so the two
executables under `plugins/sparrow-runtime` are catalog assets. The extensionless
command selects `sparrow` on Linux. Rust's Windows process launcher checks
`sparrow.exe` first. Keep the Linux file in the Windows installation too, so
BlackPearl resolves the absolute path before launching the command.

To refresh both files after runtime changes, use an x64 Linux build host
compatible with Ubuntu 24.04, with MinGW-w64 available as
`x86_64-w64-mingw32-gcc`. Run these commands at the repository root.

```sh
rustup target add x86_64-pc-windows-gnu
./scripts/build-catalog.sh
cargo test --locked
sha256sum -c catalog.sha256
```

Include both rebuilt executables and the updated checksum file with the source
changes. The catalog checks cover the shipped commands on both operating systems.
