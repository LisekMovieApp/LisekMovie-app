#!/usr/bin/env bash
# Faza 50: checks the metadata plugins against the REAL services, by hand.
# CI never runs this. Set only the variables of the services to check:
#
#   LISEK_LIVE_TMDB_KEY       TMDB: v4 read token or v3 key
#   LISEK_LIVE_TVDB_KEY       TheTVDB: key, or key:PIN
#   LISEK_LIVE_OMDB_KEY       OMDb
#   LISEK_LIVE_ANIDB_CLIENT   aniDB: client or client:version
#   LISEK_LIVE_IMVDB_KEY      IMVDb
#   LISEK_LIVE_ANILIST=1      AniList needs no key
#   LISEK_LIVE_IMDB=1         IMDb: unofficial source, at your own decision
#
# To keep a key out of the shell history:
#   read -rs LISEK_LIVE_TMDB_KEY && export LISEK_LIVE_TMDB_KEY
#   tools/live_check.sh | tee live_check.txt
#
# The keys are read from the environment only and masked in the output.
set -euo pipefail
cd "$(dirname "$0")/../LisekMovie-Backend"
exec cargo run --quiet -p lisek-server --example live_check
