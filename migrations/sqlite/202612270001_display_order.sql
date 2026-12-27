-- Display locally pending events (sequence zero) before accepted history.
-- The sort expression must match history_window and uses only existing IDs.
CREATE INDEX message_cache_display_order
    ON message_cache(server_id, route_id, (sequence=0), sequence, message_id);
