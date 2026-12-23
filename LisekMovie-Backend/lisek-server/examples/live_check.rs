//! Faza 50: asks the real services what they answer (`tools/live_check.sh`).
//!
//! Run by hand with one's own keys; never by CI. A plugin without its
//! variable is skipped. Prints which fields came for one film and one
//! series and the poster of every season asked for. Keys come from the
//! environment only and are masked in everything printed.

use lisek_plugin_api::{MediaKind, MetadataProvider, ProviderMatch, extended, net};

struct Case {
    key: &'static str,
    /// The variable with the API key (or `1` for services without one).
    variable: &'static str,
    provider: fn(&str) -> Box<dyn MetadataProvider>,
    film: Option<&'static str>,
    series: Option<&'static str>,
    seasons: i32,
}

/// Breaking Bad for the general services, Attack on Titan for the anime
/// ones, The Matrix as the film.
const CASES: &[Case] = &[
    Case {
        key: "tmdb",
        variable: "LISEK_LIVE_TMDB_KEY",
        provider: |k| Box::new(lisek_plugin_tmdb::TmdbProvider::new(k)),
        film: Some("603"),
        series: Some("1396"),
        seasons: 3,
    },
    Case {
        key: "tvdb",
        variable: "LISEK_LIVE_TVDB_KEY",
        provider: |k| Box::new(lisek_plugin_thetvdb::TvdbProvider::new(k)),
        film: Some("169"),
        series: Some("81189"),
        seasons: 3,
    },
    Case {
        key: "omdb",
        variable: "LISEK_LIVE_OMDB_KEY",
        provider: |k| Box::new(lisek_plugin_omdb::OmdbProvider::new(k)),
        film: Some("tt0133093"),
        series: Some("tt0903747"),
        seasons: 1,
    },
    Case {
        key: "anilist",
        variable: "LISEK_LIVE_ANILIST",
        provider: |_| Box::new(lisek_plugin_anilist::AnilistProvider::new()),
        film: None,
        series: Some("16498"),
        seasons: 3,
    },
    Case {
        key: "anidb",
        variable: "LISEK_LIVE_ANIDB_CLIENT",
        provider: |k| Box::new(lisek_plugin_anidb::AnidbProvider::new(k)),
        film: None,
        series: Some("9541"),
        seasons: 2,
    },
    Case {
        key: "imvdb",
        variable: "LISEK_LIVE_IMVDB_KEY",
        provider: |k| Box::new(lisek_plugin_imvdb::ImvdbProvider::new(k)),
        film: Some("121779770452"),
        series: None,
        seasons: 0,
    },
    // Unofficial source: only when asked for by name.
    Case {
        key: "imdb",
        variable: "LISEK_LIVE_IMDB",
        provider: |_| Box::new(lisek_plugin_imdb::ImdbProvider::new()),
        film: Some("tt0133093"),
        series: Some("tt0903747"),
        seasons: 0,
    },
];

/// The names of the filled fields and of the extra data.
fn describe(found: &ProviderMatch) -> String {
    let mut fields = found.fields.clone();
    let extra: Vec<String> = extended::take(&mut fields)
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    let mut names: Vec<String> = fields
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, v)| {
            !v.is_null() && v.as_str() != Some("") && v.as_array().is_none_or(|a| !a.is_empty())
        })
        .map(|(k, _)| k.clone())
        .collect();
    let pictures = [
        ("poster", &found.poster_url),
        ("backdrop", &found.backdrop_url),
        ("logo", &found.logo_url),
    ];
    names.extend(
        pictures
            .iter()
            .filter(|(_, url)| url.is_some())
            .map(|(name, _)| (*name).to_owned()),
    );
    names.sort();
    format!(
        "fields: {}\n  extra data: {}",
        names.join(", "),
        if extra.is_empty() {
            "none".to_owned()
        } else {
            extra.join(", ")
        }
    )
}

async fn run(case: &Case, provider: &dyn MetadataProvider, out: &mut String) {
    let mut line = |text: String| {
        out.push_str(&text);
        out.push('\n');
    };
    line(format!("\n## {}", case.key));
    match provider.check().await {
        Ok(()) => line("connection: ok".into()),
        Err(err) => return line(format!("connection: FAILED ({err})")),
    }
    for (kind, id) in [
        (MediaKind::Movie, case.film),
        (MediaKind::Series, case.series),
    ] {
        let Some(id) = id else { continue };
        match provider.lookup(kind, id, "pl").await {
            Ok(Some(found)) => line(format!("{kind:?} {id}\n  {}", describe(&found))),
            Ok(None) => line(format!("{kind:?} {id}: nothing found")),
            Err(err) => line(format!("{kind:?} {id}: FAILED ({err})")),
        }
    }
    let Some(series) = case.series else { return };
    for season in 1..=case.seasons {
        match provider.season_details(series, season, "pl").await {
            Ok(found) => {
                let poster = found.season.as_ref().and_then(|s| s.poster_url.clone());
                let episodes = found.episodes.len();
                let stills = found
                    .episodes
                    .iter()
                    .filter(|e| e.still_url.is_some())
                    .count();
                line(format!(
                    "season {season}: poster {}; {episodes} episodes, {stills} stills",
                    poster.as_deref().unwrap_or("none")
                ));
            }
            Err(err) => line(format!("season {season}: FAILED ({err})")),
        }
    }
}

#[tokio::main]
async fn main() {
    let mut secrets = Vec::new();
    let mut asked = 0;
    for case in CASES {
        let Some(value) = std::env::var(case.variable)
            .ok()
            .filter(|v| !v.trim().is_empty())
        else {
            println!("\n## {}\nskipped: {} is not set", case.key, case.variable);
            continue;
        };
        asked += 1;
        // `key:PIN` and `client:version` are masked in parts too.
        secrets.extend(value.split(':').map(str::to_owned));
        secrets.push(value.clone());
        let provider = (case.provider)(&value);
        let mut out = String::new();
        run(case, provider.as_ref(), &mut out).await;
        for secret in &secrets {
            out = net::mask(&out, secret);
        }
        print!("{out}");
    }
    if asked == 0 {
        eprintln!("\nNo variable is set; nothing was asked. See tools/live_check.sh.");
        std::process::exit(2);
    }
}
