-- Faza 49 (SEC-005): pictures, channel lists and guides from a link may
-- lead into the local network only when an administrator allows it.
ALTER TABLE server_settings ADD COLUMN allow_local_downloads BOOLEAN NOT NULL DEFAULT false;
-- Servers that already use a channel list from their own network keep working.
UPDATE server_settings SET allow_local_downloads = true
WHERE EXISTS (
    SELECT 1 FROM live_tv_sources
    WHERE lower(concat_ws(' ', m3u_url, xmltv_url)) ~
        'https?://(localhost|127\.|10\.|192\.168\.|172\.(1[6-9]|2[0-9]|3[01])\.|100\.(6[4-9]|[7-9][0-9]|1[01][0-9]|12[0-7])\.|\[(::1|f[cd])|[^./ ]+([:/]|$| )|[^/ ]*\.(lan|local|home|internal|home\.arpa)([:/]|$| ))'
);
