-- Faza 41: the database tells the server when something open notification
-- sockets care about happens, instead of every socket asking every 3 s.
--   lisek_sessions: a session was deleted (logout, a disabled account, a
--     password change, a revoked device, expiry); payload: the account.
--   lisek_items: new items were announced (one notice per statement).
-- The server listens on both (`live_events.rs`) and turns them into
-- events for the sockets; a slow fallback tick stays for safety.

CREATE FUNCTION lisek_notify_session_gone() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('lisek_sessions', OLD.user_id::text);
    RETURN NULL;
END;
$$;
CREATE TRIGGER sessions_gone AFTER DELETE ON sessions
    FOR EACH ROW EXECUTE FUNCTION lisek_notify_session_gone();

CREATE FUNCTION lisek_notify_items() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('lisek_items', '');
    RETURN NULL;
END;
$$;
CREATE TRIGGER browser_notification_events_added AFTER INSERT ON browser_notification_events
    FOR EACH STATEMENT EXECUTE FUNCTION lisek_notify_items();
