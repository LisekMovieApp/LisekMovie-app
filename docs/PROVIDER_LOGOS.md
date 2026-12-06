# Provider logos

The logos of the metadata providers shown in **Admin → Wtyczki** and on the
**About** page (`/about`). They live in
`LisekMovie-Frontend/src/lib/assets/providers/` and are bundled with the web
app (no hotlinking). Each one is emitted by Vite as its own hashed file under
`/_app/immutable/assets/`, served with `Cache-Control: public,max-age=31536000,immutable`
and the matching `Content-Type` (`image/svg+xml` / `image/png`), plus
pre-compressed `.br`/`.gz` copies of the SVGs.

## Trademarks

All logos and names below are trademarks of their respective owners. LisekMovie
uses them only to identify where metadata comes from. LisekMovie is not
affiliated with, endorsed or certified by any of these services. The logos are
not recoloured, stretched, rotated or otherwise modified beyond the technical
clean-up described below. They are not covered by this project's licence.

| Provider key | File | Owner / service | Service site | Tile |
|---|---|---|---|---|
| `tmdb` | `tmdb.svg` | The Movie Database (TMDB) | https://www.themoviedb.org | dark |
| `tvdb` | `thetvdb.png` | TheTVDB | https://thetvdb.com | dark |
| `imdb` | `imdb.svg` | IMDb.com, Inc. | https://www.imdb.com | dark |
| `omdb` | (none, initials tile) | OMDb API | https://www.omdbapi.com | dark |
| `anilist` | `anilist.svg` | AniList | https://anilist.co | own card |
| `anidb` | `anidb.svg` | AniDB | https://anidb.net | own card |
| `anisearch` | `anisearch.svg` | aniSearch | https://www.anisearch.com | own card |
| `imvdb` | `imvdb.png` | IMVDb | https://imvdb.com | dark |
| `vgmdb` | `vgmdb.png` | VGMdb | https://vgmdb.net | light |
| `audiodb` | `theaudiodb.svg` | TheAudioDB | https://www.theaudiodb.com | dark |

The files were supplied by the project owner (downloaded by hand); the exact
source page of each file was not recorded here. Before a public release, re-check each owner's brand/API terms
(see "Attribution" below).

## Clean-up done on the files

SVG (`tmdb`, `imdb`, `anilist`, `anidb`, `anisearch`, `theaudiodb`):

- removed the XML declaration, `DOCTYPE`, comments, `<title>`, `<desc>`,
  `<metadata>`, editor namespaces and attributes (`data-name`, `sodipodi:*`, …);
- removed the root `width`/`height` (the size comes from CSS); every file keeps
  its `viewBox`;
- checked: no `<script>`, no `on*` handlers, no `<foreignObject>`, no
  external `href`/`url()` references (only `#fragment` links inside the file).
  `src/lib/providers.spec.ts` enforces this on every test run.

PNG:

| File | Before | After | What changed |
|---|---|---|---|
| `thetvdb.png` | 12 904 B, 400×216 | 3 735 B, 400×216 | 256-colour palette (no dithering; average difference ≈0.02/255) |
| `imvdb.png` | 25 416 B, 300×99 | 14 395 B, 300×99 | 256-colour palette (no dithering) |
| `vgmdb.png` | 152 480 B, 1000×323 | 41 527 B, 320×103 | scaled to 320 px (2.8× the widest tile), lossless PNG |

PNG was kept (not WebP): the gain from WebP was small at these sizes, PNG
works everywhere, and the VGMdb gradient showed visible halos when reduced to
a 256-colour palette, so it stays lossless.

## Attribution

Shown on the About page (`/about`, user menu → "O aplikacji"), with a short
credit line and a link there at the bottom of Admin → Wtyczki:

- **TMDB** — the required sentence *"This product uses the TMDB API but is not
  endorsed or certified by TMDB."* next to an approved TMDB logo, which is
  smaller than the LisekMovie logo on that page; links go to
  https://www.themoviedb.org. Source: https://developer.themoviedb.org/docs/faq.
- **TheTVDB** — *"Metadata provided by TheTVDB. Please consider adding missing
  information or subscribing."* with a direct link to https://thetvdb.com and
  to https://thetvdb.com/subscribe. Source: https://thetvdb.com/api-information.
- All other providers: logo + name linking to the service, plus the trademark
  note above.

To verify before a release: TMDB's full API terms of use
(https://www.themoviedb.org/api-terms-of-use), whether TheTVDB wants the
credit also on the pages showing its metadata (not only on About), and the
terms of the other providers (IMDb, OMDb, AniList, AniDB, aniSearch, IMVDb,
VGMdb, TheAudioDB).
